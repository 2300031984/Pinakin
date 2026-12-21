//! Recording a PipeWire stream to MP4 (H.264) with GStreamer (5.2, R5).
//!
//! Pipeline:
//!
//! ```text
//! source ! queue ! videoconvert ! videocrop ! videorate ! video/x-raw,framerate=F/1
//!        ! videoconvert ! <encoder> ! h264parse ! mp4mux ! filesink
//! ```
//!
//! The crop is set when the stream's caps arrive, from its real pixel size,
//! and is always trimmed to even dimensions, which H.264 4:2:0 needs.
//! `videorate` turns the compositor's damage-driven frames into a constant
//! frame rate, so the file plays back at the right speed.
//!
//! To finish, EOS is sent into the queue's sink pad. That works whether the
//! source is running, has stopped, or has failed (for example when the
//! compositor exits), and lets `mp4mux` write its index so the file plays.

use std::future::Future;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use gstreamer as gst;
use gstreamer::prelude::*;

use crate::error::{Error, Result};
use crate::geometry::{self, Crop};

/// Encoders in order of preference: VA-API hardware first, x264 as the
/// fallback (5.2).
pub const ENCODERS: [&str; 3] = ["vah264enc", "vah264lpenc", "x264enc"];

/// How long the pipeline gets to write the end of the file after EOS.
pub const FINALIZE_TIMEOUT: Duration = Duration::from_secs(10);

/// MP4 fragment length. A recording cut off without a clean finish (the
/// daemon killed, a power cut) still plays up to its last full fragment.
const FRAGMENT_MS: u32 = 1000;

/// Bitrate at 30 fps, in kbit/s; scaled linearly with the frame rate.
const BITRATE_AT_30_FPS: u32 = 8000;

/// Where the frames come from.
pub enum Source {
    /// A ScreenCast portal stream.
    PipeWire { fd: OwnedFd, node_id: u32 },
    /// A moving test pattern, for tests. With `num_buffers`, the source ends
    /// by itself after that many frames, like a stream that goes away.
    TestPattern { width: u32, height: u32, num_buffers: Option<u32> },
}

pub struct RecordOptions {
    /// The output file. It is overwritten.
    pub path: PathBuf,
    pub fps: u32,
    /// `target` within `bounds`, both in logical coordinates of the shared
    /// monitor. `None` keeps the whole stream.
    pub crop: Option<Crop>,
    pub source: Source,
}

/// A finished recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    pub path: PathBuf,
    /// From the first frame to the stop.
    pub duration_secs: f64,
    pub size_bytes: u64,
}

/// Why recording stopped, besides the caller asking.
enum Phase1 {
    /// The caller asked to stop.
    Stop,
    /// The source failed or vanished; finish what was recorded.
    SourceFailed(String),
    /// EOS already reached the sink: the source ended by itself.
    Ended,
}

/// A running recording.
pub struct Recorder {
    pipeline: gst::Pipeline,
    source: gst::Element,
    /// The queue's sink pad, where EOS is injected.
    entry: gst::Pad,
    first_frame: Arc<Mutex<Option<Instant>>>,
    path: PathBuf,
    encoder: &'static str,
    _fd: Option<OwnedFd>,
}

pub(crate) fn init() -> Result<()> {
    static INIT: OnceLock<std::result::Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| gst::init().map_err(|e| e.to_string()))
        .clone()
        .map_err(|e| Error::RecordingFailed(format!("GStreamer did not initialize: {e}")))
}

/// The first encoder in [`ENCODERS`] that is installed and can encode a few
/// frames. Cached for the life of the process. Blocking.
pub fn select_encoder() -> Result<&'static str> {
    init()?;
    static CHOSEN: OnceLock<Option<&'static str>> = OnceLock::new();
    let chosen = CHOSEN.get_or_init(|| {
        let found = ENCODERS.into_iter().find(|name| probe_encoder(name));
        match found {
            Some(name) => tracing::info!(encoder = name, "selected H.264 encoder"),
            None => tracing::warn!("no working H.264 encoder found"),
        }
        found
    });
    chosen.ok_or_else(|| {
        Error::EncoderUnavailable(format!(
            "none of {} works; install the GStreamer VA plugin or x264enc",
            ENCODERS.join(", ")
        ))
    })
}

fn probe_encoder(name: &str) -> bool {
    if gst::ElementFactory::find(name).is_none() {
        tracing::debug!(encoder = name, "not installed");
        return false;
    }
    let desc = format!(
        "videotestsrc num-buffers=3 ! video/x-raw,width=320,height=240,framerate=30/1 \
         ! videoconvert ! {name} ! fakesink"
    );
    let Ok(pipeline) = gst::parse::launch(&desc) else { return false };
    let ok = pipeline.set_state(gst::State::Playing).is_ok()
        && pipeline.bus().is_some_and(|bus| {
            bus.timed_pop_filtered(
                gst::ClockTime::from_seconds(5),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            )
            .is_some_and(|m| m.type_() == gst::MessageType::Eos)
        });
    let _ = pipeline.set_state(gst::State::Null);
    tracing::debug!(encoder = name, ok, "encoder probe");
    ok
}

/// Pixels to remove from each edge of a `width`x`height` frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Margins {
    pub left: u32,
    pub right: u32,
    pub top: u32,
    pub bottom: u32,
}

/// The margins that crop a frame to `crop`, trimmed to even dimensions.
pub fn crop_margins(crop: Option<&Crop>, width: u32, height: u32) -> Margins {
    let full = geometry::PixelRect { x: 0, y: 0, width, height };
    let px = match crop {
        Some(c) => geometry::to_pixels(c, width, height).unwrap_or(full),
        None => full,
    };
    let even = |v: u32| if v >= 2 { v & !1 } else { v };
    let (w, h) = (even(px.width), even(px.height));
    Margins {
        left: px.x,
        top: px.y,
        right: width.saturating_sub(px.x + w),
        bottom: height.saturating_sub(px.y + h),
    }
}

fn make(factory: &str) -> Result<gst::Element> {
    gst::ElementFactory::make(factory).build().map_err(|_| {
        Error::RecordingFailed(format!("GStreamer element {factory} is not installed"))
    })
}

fn bitrate_kbps(fps: u32) -> u32 {
    (BITRATE_AT_30_FPS.saturating_mul(fps) / 30).clamp(2000, 50_000)
}

fn make_encoder(name: &'static str, fps: u32) -> Result<gst::Element> {
    let enc = make(name)?;
    enc.set_property("bitrate", bitrate_kbps(fps));
    enc.set_property("key-int-max", fps.saturating_mul(2));
    if name == "x264enc" {
        enc.set_property_from_str("speed-preset", "veryfast");
        enc.set_property_from_str("tune", "zerolatency");
    }
    Ok(enc)
}

fn make_source(source: &Source) -> Result<gst::Element> {
    match source {
        Source::PipeWire { fd, node_id } => {
            let src = make("pipewiresrc")?;
            src.set_property("fd", fd.as_raw_fd());
            src.set_property("path", node_id.to_string());
            src.set_property("do-timestamp", true);
            // Resend the last frame each second while the screen is still,
            // so videorate can fill the gap with the right timestamps.
            src.set_property("keepalive-time", 1000i32);
            Ok(src)
        }
        Source::TestPattern { width, height, num_buffers } => {
            let test = make("videotestsrc")?;
            test.set_property("is-live", true);
            test.set_property_from_str("pattern", "ball");
            if let Some(n) = num_buffers {
                test.set_property("num-buffers", *n as i32);
            }
            let caps = make("capsfilter")?;
            caps.set_property(
                "caps",
                gst::Caps::builder("video/x-raw")
                    .field("width", *width as i32)
                    .field("height", *height as i32)
                    .field("framerate", gst::Fraction::new(60, 1))
                    .build(),
            );
            let bin = gst::Bin::with_name("test-source");
            let failed = || Error::RecordingFailed("building the test source".into());
            bin.add_many([&test, &caps]).map_err(|_| failed())?;
            test.link(&caps).map_err(|_| failed())?;
            let pad = caps.static_pad("src").ok_or_else(failed)?;
            let ghost = gst::GhostPad::with_target(&pad).map_err(|_| failed())?;
            bin.add_pad(&ghost).map_err(|_| failed())?;
            Ok(bin.upcast())
        }
    }
}

impl Recorder {
    /// Builds the pipeline and starts it. Blocking.
    pub fn start(opts: RecordOptions) -> Result<Recorder> {
        init()?;
        let encoder = select_encoder()?;
        let RecordOptions { path, fps, crop, source } = opts;

        let src = make_source(&source)?;
        let queue = make("queue")?;
        queue.set_property("max-size-buffers", 8u32);
        queue.set_property("max-size-bytes", 0u32);
        queue.set_property("max-size-time", 0u64);
        queue.set_property_from_str("leaky", "downstream");
        let convert = make("videoconvert")?;
        let videocrop = make("videocrop")?;
        let rate = make("videorate")?;
        let rate_caps = make("capsfilter")?;
        rate_caps.set_property(
            "caps",
            gst::Caps::builder("video/x-raw")
                .field("framerate", gst::Fraction::new(fps as i32, 1))
                .build(),
        );
        let convert2 = make("videoconvert")?;
        let enc = make_encoder(encoder, fps)?;
        let parse = make("h264parse")?;
        let mux = make("mp4mux")?;
        mux.set_property("fragment-duration", FRAGMENT_MS);
        let sink = make("filesink")?;
        sink.set_property("location", path.to_string_lossy().as_ref());

        let pipeline = gst::Pipeline::with_name("pinakin-recorder");
        let chain = [
            &src, &queue, &convert, &videocrop, &rate, &rate_caps, &convert2, &enc, &parse, &mux,
            &sink,
        ];
        let failed = |what: &str| Error::RecordingFailed(format!("building the pipeline: {what}"));
        pipeline.add_many(chain).map_err(|_| failed("adding elements"))?;
        gst::Element::link_many(chain).map_err(|_| failed("linking elements"))?;

        let crop_sink = videocrop.static_pad("sink").ok_or_else(|| failed("videocrop pad"))?;
        let cropper = videocrop.clone();
        crop_sink.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            if let Some(gst::PadProbeData::Event(ev)) = &info.data
                && let gst::EventView::Caps(c) = ev.view()
                && let Some(s) = c.caps().structure(0)
                && let (Ok(w), Ok(h)) = (s.get::<i32>("width"), s.get::<i32>("height"))
            {
                let m = crop_margins(crop.as_ref(), w.max(0) as u32, h.max(0) as u32);
                tracing::debug!(width = w, height = h, ?m, "stream caps; setting crop");
                cropper.set_property("left", m.left as i32);
                cropper.set_property("right", m.right as i32);
                cropper.set_property("top", m.top as i32);
                cropper.set_property("bottom", m.bottom as i32);
            }
            gst::PadProbeReturn::Ok
        });

        let entry = queue.static_pad("sink").ok_or_else(|| failed("queue pad"))?;
        let first_frame = Arc::new(Mutex::new(None));
        let seen = first_frame.clone();
        entry.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            let mut first = seen.lock().unwrap();
            if first.is_none() {
                *first = Some(Instant::now());
            }
            gst::PadProbeReturn::Ok
        });

        let fd = match source {
            Source::PipeWire { fd, .. } => Some(fd),
            Source::TestPattern { .. } => None,
        };
        let recorder = Recorder {
            pipeline,
            source: src,
            entry,
            first_frame,
            path,
            encoder,
            _fd: fd,
        };
        if let Err(e) = recorder.pipeline.set_state(gst::State::Playing) {
            let _ = recorder.pipeline.set_state(gst::State::Null);
            return Err(Error::RecordingFailed(format!("the pipeline did not start: {e}")));
        }
        tracing::info!(path = %recorder.path.display(), encoder, fps, "recording started");
        Ok(recorder)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn encoder(&self) -> &'static str {
        self.encoder
    }

    fn is_from_source(&self, msg: &gst::Message) -> bool {
        let Some(origin) = msg.src() else { return false };
        origin == self.source.upcast_ref::<gst::Object>() || origin.has_as_ancestor(&self.source)
    }

    fn send_eos(&self) {
        if !self.entry.send_event(gst::event::Eos::new()) {
            tracing::debug!("EOS was not accepted (the stream may already be over)");
        }
    }

    /// Records until `stop` resolves, the source ends, or a fatal error, then
    /// finishes the file. On failure the file is removed.
    pub async fn run(self, stop: impl Future<Output = ()>) -> Result<Finished> {
        let result = self.record(stop).await;
        let _ = self.pipeline.set_state(gst::State::Null);
        let first = *self.first_frame.lock().unwrap();
        let result = result.and_then(|ended| match first {
            Some(first) => Ok(ended.saturating_duration_since(first)),
            None => Err(Error::RecordingFailed("no frames were received".into())),
        });
        match result {
            Ok(duration) => {
                let size_bytes = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
                tracing::info!(path = %self.path.display(), secs = duration.as_secs_f64(), size_bytes, "recording saved");
                Ok(Finished { path: self.path.clone(), duration_secs: duration.as_secs_f64(), size_bytes })
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %self.path.display(), "recording failed; removing file");
                let _ = std::fs::remove_file(&self.path);
                Err(e)
            }
        }
    }

    /// Returns when the recording ended.
    async fn record(&self, stop: impl Future<Output = ()>) -> Result<Instant> {
        let bus = self.pipeline.bus().expect("pipelines have a bus");
        let mut messages = bus.stream();
        tokio::pin!(stop);

        let phase1 = loop {
            tokio::select! {
                () = &mut stop => break Phase1::Stop,
                msg = messages.next() => {
                    let Some(msg) = msg else {
                        return Err(Error::RecordingFailed("the pipeline bus closed".into()));
                    };
                    match msg.view() {
                        gst::MessageView::Eos(_) => break Phase1::Ended,
                        gst::MessageView::Error(err) if self.is_from_source(&msg) => {
                            break Phase1::SourceFailed(err.error().to_string());
                        }
                        gst::MessageView::Error(err) => return Err(fatal(err)),
                        _ => {}
                    }
                }
            }
        };
        let ended = Instant::now();
        match phase1 {
            Phase1::Ended => {
                tracing::info!("the stream ended; recording finished");
                return Ok(ended);
            }
            Phase1::Stop => tracing::debug!("stop requested; finishing the file"),
            Phase1::SourceFailed(why) => {
                tracing::warn!(%why, "the stream stopped; finishing the file");
            }
        }

        self.send_eos();
        let finish = async {
            while let Some(msg) = messages.next().await {
                match msg.view() {
                    gst::MessageView::Eos(_) => return Ok(()),
                    gst::MessageView::Error(_) if self.is_from_source(&msg) => {}
                    gst::MessageView::Error(err) => return Err(fatal(err)),
                    _ => {}
                }
            }
            Err(Error::RecordingFailed("the pipeline bus closed".into()))
        };
        match tokio::time::timeout(FINALIZE_TIMEOUT, finish).await {
            Ok(Ok(())) => Ok(ended),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(Error::RecordingFailed(format!(
                "the file was not finished within {} s",
                FINALIZE_TIMEOUT.as_secs()
            ))),
        }
    }
}

fn fatal(err: &gst::message::Error) -> Error {
    let origin = err.src().map(|s| s.path_string().to_string()).unwrap_or_default();
    Error::RecordingFailed(format!("{origin}: {}", err.error()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn no_crop_keeps_even_frames_whole() {
        assert_eq!(
            crop_margins(None, 1920, 1080),
            Margins { left: 0, right: 0, top: 0, bottom: 0 }
        );
    }

    #[test]
    fn odd_frames_lose_one_pixel() {
        assert_eq!(
            crop_margins(None, 1921, 1081),
            Margins { left: 0, right: 1, top: 0, bottom: 1 }
        );
    }

    #[test]
    fn region_maps_through_the_stream_scale() {
        // A 2x stream of a 1280x720 logical monitor at (1920, 0).
        let crop = Crop { target: rect(2020, 100, 400, 300), bounds: rect(1920, 0, 1280, 720) };
        assert_eq!(
            crop_margins(Some(&crop), 2560, 1440),
            Margins { left: 200, right: 2560 - 200 - 800, top: 200, bottom: 1440 - 200 - 600 }
        );
    }

    #[test]
    fn odd_region_is_trimmed_to_even() {
        let crop = Crop { target: rect(1, 1, 101, 51), bounds: rect(0, 0, 200, 100) };
        let m = crop_margins(Some(&crop), 200, 100);
        assert_eq!((m.left, m.top), (1, 1));
        assert_eq!(200 - m.left - m.right, 100);
        assert_eq!(100 - m.top - m.bottom, 50);
    }

/// O9: a recording that is never finished (the daemon killed) still
    /// plays up to its last fragment. Needs `ffprobe` (R15).
    #[tokio::test(flavor = "multi_thread")]
    async fn unfinished_recording_still_plays() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("cut.mp4");
        let opts = RecordOptions {
            path: path.clone(),
            fps: 30,
            crop: None,
            source: Source::TestPattern { width: 320, height: 200, num_buffers: None },
        };
        let recorder = tokio::task::spawn_blocking(move || Recorder::start(opts))
            .await
            .unwrap()
            .unwrap();
        tokio::time::sleep(Duration::from_millis(2600)).await;
        // No EOS: the muxer never writes its end, as with SIGKILL.
        let _ = recorder.pipeline.set_state(gst::State::Null);

        let out = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
            .arg(&path)
            .output()
            .expect("ffprobe must be installed to run recording tests (R15)");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let secs: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
        assert!((1.5..=2.7).contains(&secs), "kept {secs} s of a 2.6 s recording");
    }

    #[test]
    fn bitrate_scales_with_fps_within_bounds() {
        assert_eq!(bitrate_kbps(30), 8000);
        assert_eq!(bitrate_kbps(60), 16000);
        assert_eq!(bitrate_kbps(1), 2000);
        assert_eq!(bitrate_kbps(1000), 50_000);
    }
}
