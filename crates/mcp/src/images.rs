//! Turning capture files into MCP image content of a size agents accept.
//!
//! The file on disk is never changed. What is sent is the file itself when it
//! is small enough, otherwise a copy scaled to [`MAX_EDGE`] and, if that PNG
//! is still too large, a JPEG, shrunk further until it fits. The images of one
//! tool result share [`MAX_RESULT_BYTES`].

use std::io::Cursor;

use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, ImageReader};

/// Longest edge of an image sent to an agent, in pixels.
pub const MAX_EDGE: u32 = 1920;
/// Largest image sent, in bytes before base64 (about 4.8 MB after).
pub const MAX_BYTES: usize = 3_600_000;
/// Largest total of the images in one tool result, in bytes before base64.
pub const MAX_RESULT_BYTES: usize = 2 * MAX_BYTES;
const JPEG_QUALITY: u8 = 85;
/// The JPEG fallback stops shrinking at this longest edge.
const MIN_EDGE: u32 = 256;

/// Byte budget for each image when one result carries `count` of them.
pub fn budget(count: usize) -> usize {
    (MAX_RESULT_BYTES / count.max(1)).min(MAX_BYTES)
}

/// An image ready to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub base64: String,
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
}

fn mime_of(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Png => Some("image/png"),
        ImageFormat::Jpeg => Some("image/jpeg"),
        _ => None,
    }
}

/// Prepares the image in `bytes` (PNG or JPEG) for an agent, in at most
/// `budget` bytes (unless that is impossible even at [`MIN_EDGE`]).
pub fn prepare(bytes: Vec<u8>, budget: usize) -> Result<Prepared, String> {
    let encode = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let format = reader.format().ok_or("not an image")?;
    let (width, height) = reader.into_dimensions().map_err(|e| e.to_string())?;
    if let Some(mime) = mime_of(format)
        && width.max(height) <= MAX_EDGE
        && bytes.len() <= budget
    {
        return Ok(Prepared { base64: encode(&bytes), mime, width, height });
    }

    let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?.to_rgb8();
    let img = pinakin_core::frames::fit(img, MAX_EDGE);
    let (width, height) = img.dimensions();
    let mut png = Vec::new();
    img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).map_err(|e| e.to_string())?;
    if png.len() <= budget {
        return Ok(Prepared { base64: encode(&png), mime: "image/png", width, height });
    }
    let mut img = img;
    loop {
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
            .encode_image(&img)
            .map_err(|e| e.to_string())?;
        let (width, height) = img.dimensions();
        let long = width.max(height);
        if jpeg.len() <= budget || long <= MIN_EDGE {
            return Ok(Prepared { base64: encode(&jpeg), mime: "image/jpeg", width, height });
        }
        // JPEG size grows about with the pixel count; aim a little under.
        let factor = (budget as f64 / jpeg.len() as f64).sqrt() * 0.9;
        img = pinakin_core::frames::fit(img, ((f64::from(long) * factor) as u32).max(MIN_EDGE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn png(w: u32, h: u32, noisy: bool) -> Vec<u8> {
        let img = RgbImage::from_fn(w, h, |x, y| {
            if noisy {
                let v = (x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)).wrapping_mul(2_654_435_761);
                Rgb([v as u8, (v >> 8) as u8, (v >> 16) as u8])
            } else {
                Rgb([10, 20, 30])
            }
        });
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        out
    }

    fn decode(p: &Prepared) -> Vec<u8> {
        base64::engine::general_purpose::STANDARD.decode(&p.base64).unwrap()
    }

    #[test]
    fn small_png_is_sent_unchanged() {
        let bytes = png(64, 32, false);
        let p = prepare(bytes.clone(), MAX_BYTES).unwrap();
        assert_eq!((p.mime, p.width, p.height), ("image/png", 64, 32));
        assert_eq!(decode(&p), bytes);
    }

    #[test]
    fn large_image_is_scaled_to_max_edge() {
        let p = prepare(png(3840, 1080, false), MAX_BYTES).unwrap();
        assert_eq!((p.mime, p.width, p.height), ("image/png", 1920, 540));
        assert_eq!(image::load_from_memory(&decode(&p)).unwrap().width(), 1920);
    }

    #[test]
    fn huge_png_falls_back_to_jpeg() {
        // Noise does not compress: a 1920x1080 noisy PNG is about 6 MB.
        let p = prepare(png(1920, 1080, true), MAX_BYTES).unwrap();
        assert_eq!(p.mime, "image/jpeg");
        assert!(decode(&p).len() <= MAX_BYTES);
    }

    #[test]
    fn a_small_budget_shrinks_the_jpeg_until_it_fits() {
        let budget = budget(20);
        assert_eq!(budget, 360_000);
        let p = prepare(png(1920, 1080, true), budget).unwrap();
        assert_eq!(p.mime, "image/jpeg");
        assert!(decode(&p).len() <= budget, "{} bytes", decode(&p).len());
        assert!(p.width < 1920 && p.width >= MIN_EDGE, "{}x{}", p.width, p.height);
        assert_eq!(p.width * 1080 / 1920, p.height, "aspect ratio is kept");
    }

    #[test]
    fn results_share_the_byte_budget() {
        assert_eq!(budget(0), MAX_BYTES);
        assert_eq!(budget(1), MAX_BYTES);
        assert_eq!(budget(2), MAX_BYTES);
        assert_eq!(budget(5), MAX_RESULT_BYTES / 5);
        assert!(budget(20) * 20 <= MAX_RESULT_BYTES);
    }

    #[test]
    fn garbage_is_an_error() {
        assert!(prepare(b"not an image".to_vec(), MAX_BYTES).is_err());
    }
}
