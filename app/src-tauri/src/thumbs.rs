//! Gallery thumbnails, cached as JPEG files in
//! `$XDG_CACHE_HOME/pinakin/thumbs`. A cached file is named after the
//! capture's path, size and modification time, so a changed capture gets a
//! new thumbnail.

use std::fs::{self, DirBuilder, File};
use std::io::BufWriter;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use image::DynamicImage;
use image::codecs::jpeg::JpegEncoder;
use pinakin_core::captures::{self, CaptureKind};

use crate::error::{Result, UiError};

/// Longest edge of a thumbnail, in pixels.
pub const EDGE: u32 = 480;
const QUALITY: u8 = 80;
/// Where in a recording its thumbnail comes from, in seconds.
const RECORDING_AT: [f64; 2] = [0.5, 0.0];

pub fn default_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("pinakin/thumbs"))
}

/// 64-bit FNV-1a: stable across builds, unlike `DefaultHasher`.
fn fnv(parts: &[&[u8]]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in *part {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
    }
    hash
}

/// Where the thumbnail of `file` is cached.
pub fn cache_path(dir: &Path, file: &Path) -> Result<PathBuf> {
    let meta = fs::metadata(file).map_err(|e| UiError::io(file.display(), e))?;
    let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
    let key = fnv(&[
        file.as_os_str().as_bytes(),
        &meta.len().to_le_bytes(),
        &modified.as_nanos().to_le_bytes(),
    ]);
    Ok(dir.join(format!("{key:016x}.jpg")))
}

fn picture(file: &Path) -> Result<DynamicImage> {
    let fail = |e: String| UiError::new("thumbnail_failed", format!("{}: {e}", file.display()));
    match captures::kind_of(file) {
        Some(CaptureKind::Screenshot) => image::open(file).map_err(|e| fail(e.to_string())),
        Some(CaptureKind::Recording) => {
            let mut last = String::new();
            for at in RECORDING_AT {
                match pinakin_core::frames::extract(file, &[at], EDGE) {
                    Ok(frames) if !frames.is_empty() => {
                        return image::load_from_memory(&frames[0].png).map_err(|e| fail(e.to_string()));
                    }
                    Ok(_) => last = "no frame".into(),
                    Err(e) => last = e.to_string(),
                }
            }
            Err(fail(last))
        }
        None => Err(fail("not a Pinakin capture".into())),
    }
}

/// The thumbnail of `file`, made if it isn't cached yet.
pub fn thumbnail(dir: &Path, file: &Path) -> Result<PathBuf> {
    let path = cache_path(dir, file)?;
    if path.is_file() {
        return Ok(path);
    }
    let full = picture(file)?;
    // `thumbnail` would also enlarge small images.
    let small = if full.width() > EDGE || full.height() > EDGE { full.thumbnail(EDGE, EDGE) } else { full };
    let small = small.to_rgb8();
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| UiError::io(format!("creating {}", dir.display()), e))?;
    let tmp = path.with_extension("tmp");
    let out = File::create(&tmp).map_err(|e| UiError::io(tmp.display(), e))?;
    JpegEncoder::new_with_quality(BufWriter::new(out), QUALITY)
        .encode_image(&small)
        .map_err(|e| UiError::new("thumbnail_failed", e.to_string()))?;
    fs::rename(&tmp, &path).map_err(|e| UiError::io(path.display(), e))?;
    Ok(path)
}

/// Drops the cached thumbnail of `file`, before `file` is deleted.
pub fn forget(dir: &Path, file: &Path) {
    if let Ok(path) = cache_path(dir, file) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_are_small_cached_and_renewed() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join("cache");
        let shot = tmp.path().join("pinakin-2026-12-21_14-00-00.png");
        image::RgbaImage::from_pixel(1920, 1080, image::Rgba([40, 80, 160, 255])).save(&shot).unwrap();

        let thumb = thumbnail(&cache, &shot).unwrap();
        let img = image::open(&thumb).unwrap();
        assert_eq!((img.width(), img.height()), (480, 270));
        assert_eq!(thumbnail(&cache, &shot).unwrap(), thumb, "the second call uses the cache");

        std::thread::sleep(std::time::Duration::from_millis(10));
        image::RgbaImage::new(100, 100).save(&shot).unwrap();
        let renewed = thumbnail(&cache, &shot).unwrap();
        assert_ne!(renewed, thumb, "a changed capture gets a new thumbnail");
        assert_eq!(image::open(&renewed).unwrap().width(), 100, "small images are not enlarged");

        forget(&cache, &shot);
        assert!(!renewed.exists());
    }

    #[test]
    fn other_files_get_no_thumbnail() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("holiday.png");
        image::RgbaImage::new(10, 10).save(&file).unwrap();
        assert_eq!(thumbnail(tmp.path(), &file).unwrap_err().code, "thumbnail_failed");
    }
}
