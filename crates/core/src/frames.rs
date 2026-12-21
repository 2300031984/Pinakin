//! Frames from a recording at given times, with GStreamer (R5: no ffmpeg).
//!
//! `filesrc ! decodebin ! videoconvert ! video/x-raw,format=RGB ! appsink`,
//! paused; each timestamp is an accurate seek, and the frame is the appsink's
//! preroll sample.

use std::io::Cursor;
use std::path::Path;

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use image::{ImageFormat, RgbImage};

use crate::error::{Error, Result};

/// How long to wait for the decoder after opening or seeking.
const WAIT: gst::ClockTime = gst::ClockTime::from_seconds(10);

/// One extracted frame, PNG-encoded.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// The time asked for.
    pub timestamp_secs: f64,
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

fn media(e: impl std::fmt::Display) -> Error {
    Error::Media(e.to_string())
}

/// Scales `img` down so its longer edge is at most `max_edge`.
pub fn fit(img: RgbImage, max_edge: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    let long = w.max(h);
    if long <= max_edge || max_edge == 0 {
        return img;
    }
    let scale = f64::from(max_edge) / f64::from(long);
    let nw = ((f64::from(w) * scale).round() as u32).max(1);
    let nh = ((f64::from(h) * scale).round() as u32).max(1);
    image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle)
}

/// Waits for a pending state change, turning a failure into the bus's error.
fn settle(pipeline: &gst::Pipeline) -> Result<()> {
    let (result, _, _) = pipeline.state(WAIT);
    if result.is_ok() {
        return Ok(());
    }
    let detail = pipeline
        .bus()
        .and_then(|bus| bus.pop_filtered(&[gst::MessageType::Error]))
        .and_then(|msg| match msg.view() {
            gst::MessageView::Error(err) => Some(err.error().to_string()),
            _ => None,
        })
        .unwrap_or_else(|| "the file could not be decoded".into());
    Err(Error::Media(detail))
}

fn sample_to_image(sample: &gst::Sample) -> Result<RgbImage> {
    let caps = sample.caps().ok_or_else(|| media("frame has no caps"))?;
    let info = gst_video::VideoInfo::from_caps(caps).map_err(media)?;
    let buffer = sample.buffer().ok_or_else(|| media("frame has no data"))?;
    let map = buffer.map_readable().map_err(media)?;
    let (w, h) = (info.width(), info.height());
    let stride = info.stride()[0] as usize;
    let row = w as usize * 3;
    let mut pixels = Vec::with_capacity(row * h as usize);
    for y in 0..h as usize {
        let start = y * stride;
        let line = map.get(start..start + row).ok_or_else(|| media("frame is too short"))?;
        pixels.extend_from_slice(line);
    }
    RgbImage::from_raw(w, h, pixels).ok_or_else(|| media("bad frame size"))
}

/// Extracts the frames of the video at `path` shown at each of `timestamps`
/// (seconds), scaled so the longer edge is at most `max_edge`. Blocking.
pub fn extract(path: &Path, timestamps: &[f64], max_edge: u32) -> Result<Vec<Frame>> {
    crate::recorder::init()?;
    let make = |name: &str| {
        gst::ElementFactory::make(name)
            .build()
            .map_err(|_| Error::Media(format!("GStreamer element {name} is not installed")))
    };
    let src = make("filesrc")?;
    src.set_property("location", path.to_string_lossy().as_ref());
    let decode = make("decodebin")?;
    let convert = make("videoconvert")?;
    let sink = gst_app::AppSink::builder()
        .caps(&gst::Caps::builder("video/x-raw").field("format", "RGB").build())
        .sync(false)
        .build();

    let pipeline = gst::Pipeline::with_name("pinakin-frames");
    pipeline
        .add_many([&src, &decode, &convert, sink.upcast_ref()])
        .map_err(media)?;
    src.link(&decode).map_err(media)?;
    convert.link(&sink).map_err(media)?;
    let convert_sink = convert.static_pad("sink").ok_or_else(|| media("no videoconvert pad"))?;
    decode.connect_pad_added(move |_, pad| {
        let is_video = pad
            .current_caps()
            .and_then(|c| c.structure(0).map(|s| s.name().starts_with("video/")))
            .unwrap_or(false);
        if is_video && !convert_sink.is_linked() {
            let _ = pad.link(&convert_sink);
        }
    });

    let result = (|| {
        pipeline.set_state(gst::State::Paused).map_err(|_| {
            Error::Media(format!("{} could not be opened as a video", path.display()))
        })?;
        settle(&pipeline)?;
        let duration = pipeline
            .query_duration::<gst::ClockTime>()
            .ok_or_else(|| media("the video's length is unknown"))?;
        let duration_secs = duration.nseconds() as f64 / 1e9;

        let mut frames = Vec::with_capacity(timestamps.len());
        for &ts in timestamps {
            if !ts.is_finite() || ts < 0.0 || ts > duration_secs {
                return Err(Error::InvalidTimestamp(format!(
                    "{ts} s is outside the video (0 to {duration_secs:.3} s)"
                )));
            }
            // The very end has no frame of its own: use the last one.
            let target = (ts * 1e9) as u64;
            let target = target.min(duration.nseconds().saturating_sub(1_000_000));
            pipeline
                .seek_simple(
                    gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                    gst::ClockTime::from_nseconds(target),
                )
                .map_err(|e| Error::Media(format!("seeking to {ts} s failed: {e}")))?;
            settle(&pipeline)?;
            let sample = sink
                .pull_preroll()
                .map_err(|_| Error::Media(format!("no frame at {ts} s")))?;
            let img = fit(sample_to_image(&sample)?, max_edge);
            let (width, height) = img.dimensions();
            let mut png = Vec::new();
            img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
                .map_err(|e| Error::Image(e.to_string()))?;
            frames.push(Frame { timestamp_secs: ts, width, height, png });
        }
        Ok(frames)
    })();
    let _ = pipeline.set_state(gst::State::Null);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_small_images_and_scales_large_ones() {
        let small = RgbImage::new(100, 50);
        assert_eq!(fit(small, 1920).dimensions(), (100, 50));
        let wide = RgbImage::new(3840, 2160);
        assert_eq!(fit(wide, 1920).dimensions(), (1920, 1080));
        let tall = RgbImage::new(1000, 4000);
        assert_eq!(fit(tall, 1000).dimensions(), (250, 1000));
    }

    #[test]
    fn missing_file_is_a_media_error() {
        let err = extract(Path::new("/nonexistent/pinakin-x.mp4"), &[0.0], 100).unwrap_err();
        assert_eq!(err.code(), "media_error");
    }
}
