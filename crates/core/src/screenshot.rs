//! Screenshots through the Screenshot portal, cropped and encoded as asked.
//! The portal is Linux-only; the image work after it is not (D113).

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Local;
use image::DynamicImage;
use image::codecs::jpeg::JpegEncoder;
use serde::{Deserialize, Serialize};

use crate::config::ImageFormat;
use crate::desktop::Desktop;
use crate::error::{Error, Result};
use crate::geometry::{self, Crop, PixelRect};
use crate::paths;

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const JPEG_QUALITY: u8 = 90;

/// Portal timeout used by the daemon (R8).
pub const PORTAL_TIMEOUT: Duration = Duration::from_secs(30);

/// Options for [`take_screenshot`].
#[derive(Debug, Clone)]
pub struct ShotOptions {
    pub dir: PathBuf,
    pub format: ImageFormat,
    /// `None` keeps the whole desktop.
    pub crop: Option<Crop>,
    pub timeout: Duration,
}

/// A saved screenshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub format: ImageFormat,
}

/// Asks the desktop for a screenshot and returns the file it wrote: on
/// Linux, the Screenshot portal on the session bus.
async fn grab(desktop: &Desktop, timeout: Duration) -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let uri = crate::portal::screenshot_uri(desktop.bus(), timeout).await?;
        tracing::debug!(%uri, "portal wrote screenshot");
        file_uri_to_path(&uri)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (desktop, timeout);
        Err(Error::Unsupported("taking screenshots"))
    }
}

/// Takes a screenshot of the desktop, then crops and saves it.
pub async fn take_screenshot(desktop: &Desktop, opts: &ShotOptions) -> Result<Capture> {
    let source = grab(desktop, opts.timeout).await?;
    let (dir, format, crop) = (opts.dir.clone(), opts.format, opts.crop);
    tokio::task::spawn_blocking(move || finish(&source, &dir, format, crop.as_ref()))
        .await
        .map_err(|e| Error::Image(format!("image task failed: {e}")))?
}

/// Takes the frozen screenshot a selection is drawn on (D98): the whole
/// desktop, as a PNG in `dir`. Unlike [`take_screenshot`], the portal's own
/// file is removed even when this fails: a frozen frame is never worth
/// keeping, so no full-screen image is left behind.
pub async fn freeze(desktop: &Desktop, dir: &Path, timeout: Duration) -> Result<Capture> {
    let source = grab(desktop, timeout).await?;
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || adopt(&source, &dir))
        .await
        .map_err(|e| Error::Image(format!("image task failed: {e}")))?
}

/// Moves the portal's image at `source` into `dir` as a PNG, and removes
/// `source` whether or not that worked.
pub fn adopt(source: &Path, dir: &Path) -> Result<Capture> {
    let result = finish(source, dir, ImageFormat::Png, None);
    if result.is_err() {
        match fs::remove_file(source) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!(path = %source.display(), error = %e, "could not remove portal's copy"),
        }
    }
    result
}

/// Saves the pixels `px` of the image at `source` into `dir`, encoded as
/// `format`. `source` is left alone. On error nothing is left in `dir`.
pub fn save_area(source: &Path, dir: &Path, format: ImageFormat, px: PixelRect) -> Result<Capture> {
    reencode_with(source, dir, format, |w, h| {
        if px.x.saturating_add(px.width) > w
            || px.y.saturating_add(px.height) > h
            || px.width == 0
            || px.height == 0
        {
            return Err(Error::InvalidRegion(format!("{px:?} is outside the {w}x{h} image")));
        }
        Ok(Some(px))
    })
}

/// Converts a `file://` URI (possibly percent-encoded) to a local path.
pub fn file_uri_to_path(uri: &str) -> Result<PathBuf> {
    let parsed = url::Url::parse(uri).map_err(|_| Error::UnsupportedUri(uri.to_owned()))?;
    if parsed.scheme() != "file" {
        return Err(Error::UnsupportedUri(uri.to_owned()));
    }
    parsed.to_file_path().map_err(|()| Error::UnsupportedUri(uri.to_owned()))
}

/// Saves the portal's image at `source` into `dir` under a timestamped name,
/// cropped to `crop` and encoded as `format`, then removes `source`.
///
/// An uncropped PNG is copied byte for byte; anything else is re-encoded.
/// The destination is created exclusively, so no file is ever overwritten.
/// On error nothing is left in `dir` and `source` is kept.
pub fn finish(source: &Path, dir: &Path, format: ImageFormat, crop: Option<&Crop>) -> Result<Capture> {
    let passthrough = crop.is_none() && format == ImageFormat::Png && is_png(source)?;
    let capture = if passthrough { copy_png(source, dir)? } else { reencode(source, dir, format, crop)? };
    if let Err(e) = fs::remove_file(source) {
        tracing::warn!(path = %source.display(), error = %e, "could not remove portal's copy");
    }
    Ok(capture)
}

fn copy_png(source: &Path, dir: &Path) -> Result<Capture> {
    let (width, height) = image::image_dimensions(source)
        .map_err(|e| Error::Image(format!("reading {}: {e}", source.display())))?;
    let mut src = File::open(source).map_err(|e| Error::io(format!("opening {}", source.display()), e))?;
    write_new(dir, ImageFormat::Png, |out| {
        io::copy(&mut src, out).map(|_| ()).map_err(|e| Error::io("copying screenshot", e))
    })?
    .with(width, height, ImageFormat::Png)
}

fn reencode(source: &Path, dir: &Path, format: ImageFormat, crop: Option<&Crop>) -> Result<Capture> {
    reencode_with(source, dir, format, |w, h| crop.map(|c| geometry::to_pixels(c, w, h)).transpose())
}

/// Decodes `source`, crops it to the pixels `cut` picks for its size, and
/// writes it to `dir` as `format`.
fn reencode_with(
    source: &Path,
    dir: &Path,
    format: ImageFormat,
    cut: impl FnOnce(u32, u32) -> Result<Option<PixelRect>>,
) -> Result<Capture> {
    let img = image::ImageReader::open(source)
        .map_err(|e| Error::io(format!("opening {}", source.display()), e))?
        .with_guessed_format()
        .map_err(|e| Error::io(format!("reading {}", source.display()), e))?
        .decode()
        .map_err(|e| Error::Image(format!("decoding {}: {e}", source.display())))?;

    let img = match cut(img.width(), img.height())? {
        Some(px) => img.crop_imm(px.x, px.y, px.width, px.height),
        None => img,
    };
    let (width, height) = (img.width(), img.height());
    write_new(dir, format, |out| encode(&img, format, out))?.with(width, height, format)
}

fn encode(img: &DynamicImage, format: ImageFormat, out: &mut BufWriter<File>) -> Result<()> {
    let result = match format {
        ImageFormat::Png => img.write_to(out, image::ImageFormat::Png),
        ImageFormat::Jpeg => {
            let rgb = img.to_rgb8();
            JpegEncoder::new_with_quality(out, JPEG_QUALITY).encode_image(&rgb)
        }
    };
    result.map_err(|e| Error::Image(format!("encoding {format:?}: {e}")))
}

struct Written(PathBuf);

impl Written {
    fn with(self, width: u32, height: u32, format: ImageFormat) -> Result<Capture> {
        Ok(Capture { path: self.0, width, height, format })
    }
}

/// Creates a new timestamped file in `dir` and fills it with `write`. On
/// failure the partial file is removed.
fn write_new(
    dir: &Path,
    format: ImageFormat,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<Written> {
    let (dest, file) = paths::create_unique_file(dir, &Local::now(), format.extension())?;
    let mut out = BufWriter::new(file);
    let result = write(&mut out).and_then(|()| {
        out.flush()
            .and_then(|()| out.get_ref().sync_all())
            .map_err(|e| Error::io(format!("writing {}", dest.display()), e))
    });
    match result {
        Ok(()) => Ok(Written(dest)),
        Err(e) => {
            let _ = fs::remove_file(&dest);
            Err(e)
        }
    }
}

fn is_png(path: &Path) -> Result<bool> {
    let mut file = File::open(path).map_err(|e| Error::io(format!("opening {}", path.display()), e))?;
    let mut header = [0u8; 8];
    match file.read_exact(&mut header) {
        Ok(()) => Ok(&header == PNG_MAGIC),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(Error::io(format!("reading {}", path.display()), e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;
    use image::{GenericImageView, Rgb, RgbImage};

    /// A `w`x`h` PNG whose pixel at (x, y) encodes x and y, so crops are checkable.
    fn write_png(path: &Path, w: u32, h: u32) {
        let img = RgbImage::from_fn(w, h, |x, y| Rgb([x as u8, y as u8, 0]));
        img.save_with_format(path, image::ImageFormat::Png).unwrap();
    }

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn adopt_moves_the_portal_image_and_removes_it_on_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("frozen");
        let source = tmp.path().join("portal.png");
        write_png(&source, 40, 20);
        let cap = adopt(&source, &out).unwrap();
        assert!(!source.exists(), "the portal's copy is removed");
        assert_eq!((cap.width, cap.height), (40, 20));

        // Not an image: the portal's copy goes too, and nothing is written.
        let broken = tmp.path().join("broken.png");
        fs::write(&broken, b"not an image").unwrap();
        assert!(adopt(&broken, &out).is_err());
        assert!(!broken.exists(), "a failed freeze leaves no portal copy");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
    }

    #[test]
    fn save_area_cuts_exact_pixels_and_keeps_the_source() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("frozen.png");
        write_png(&source, 64, 32);
        let out = tmp.path().join("out");
        let px = PixelRect { x: 5, y: 7, width: 9, height: 3 };
        let cap = save_area(&source, &out, ImageFormat::Png, px).unwrap();
        assert!(source.exists());
        let img = image::open(&cap.path).unwrap();
        assert_eq!(img.dimensions(), (9, 3));
        assert_eq!(img.get_pixel(0, 0).0[..2], [5, 7]);
        assert_eq!(img.get_pixel(8, 2).0[..2], [13, 9]);

        let outside = PixelRect { x: 60, y: 0, width: 9, height: 3 };
        let err = save_area(&source, &out, ImageFormat::Png, outside).unwrap_err();
        assert_eq!(err.code(), "invalid_region");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1, "a failed save writes nothing");
    }

    #[test]
    fn file_uri_is_percent_decoded() {
        #[cfg(not(windows))]
        let (uri, path) = ("file:///home/u/Pictures/Screen%20Shot.png", "/home/u/Pictures/Screen Shot.png");
        #[cfg(windows)]
        let (uri, path) =
            ("file:///C:/Users/u/Pictures/Screen%20Shot.png", r"C:\Users\u\Pictures\Screen Shot.png");
        assert_eq!(file_uri_to_path(uri).unwrap(), PathBuf::from(path));
    }

    #[test]
    fn non_file_uri_is_rejected() {
        let err = file_uri_to_path("https://example.com/a.png").unwrap_err();
        assert_eq!(err.code(), "unsupported_uri");
        let err = file_uri_to_path("not a uri").unwrap_err();
        assert_eq!(err.code(), "unsupported_uri");
    }

    #[test]
    fn uncropped_png_is_copied_unchanged() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("portal.png");
        write_png(&source, 64, 32);
        let original = fs::read(&source).unwrap();
        let out = tmp.path().join("out");

        let cap = finish(&source, &out, ImageFormat::Png, None).unwrap();

        assert_eq!(cap.path.parent().unwrap(), out);
        let name = cap.path.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("pinakin-") && name.ends_with(".png"), "{name}");
        assert_eq!((cap.width, cap.height, cap.format), (64, 32, ImageFormat::Png));
        assert_eq!(fs::read(&cap.path).unwrap(), original);
        assert!(!source.exists(), "portal copy should be removed");
    }

    #[test]
    fn crop_selects_the_right_pixels() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("portal.png");
        write_png(&source, 100, 50);
        let crop = Crop { target: rect(10, 5, 20, 15), bounds: rect(0, 0, 100, 50) };

        let cap = finish(&source, tmp.path(), ImageFormat::Png, Some(&crop)).unwrap();

        assert_eq!((cap.width, cap.height), (20, 15));
        let img = image::open(&cap.path).unwrap();
        assert_eq!(img.dimensions(), (20, 15));
        assert_eq!(img.to_rgb8().get_pixel(0, 0), &Rgb([10, 5, 0]));
        assert_eq!(img.to_rgb8().get_pixel(19, 14), &Rgb([29, 19, 0]));
    }

    #[test]
    fn jpeg_output_is_a_jpeg_with_jpg_extension() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("portal.png");
        write_png(&source, 40, 30);

        let cap = finish(&source, tmp.path(), ImageFormat::Jpeg, None).unwrap();

        assert_eq!(cap.path.extension().unwrap(), "jpg");
        assert_eq!(cap.format, ImageFormat::Jpeg);
        let bytes = fs::read(&cap.path).unwrap();
        assert_eq!(&bytes[..3], b"\xff\xd8\xff");
        assert_eq!(image::image_dimensions(&cap.path).unwrap(), (40, 30));
    }

    #[test]
    fn undecodable_image_leaves_no_output_and_keeps_source() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("portal.png");
        fs::write(&source, b"definitely not an image").unwrap();
        let out = tmp.path().join("out");

        let err = finish(&source, &out, ImageFormat::Png, None).unwrap_err();

        assert_eq!(err.code(), "image_error");
        assert!(source.exists());
        assert_eq!(fs::read_dir(&out).map(|d| d.count()).unwrap_or(0), 0);
    }

    #[test]
    fn missing_source_is_io_error() {
        let tmp = tempfile::tempdir().unwrap();
        let err = finish(&tmp.path().join("missing.png"), tmp.path(), ImageFormat::Png, None).unwrap_err();
        assert_eq!(err.code(), "io");
    }
}
