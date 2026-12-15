//! Full-screen screenshot through the Screenshot portal.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use chrono::Local;

use crate::error::{Error, Result};
use crate::{paths, portal};

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// Options for [`take_screenshot`].
#[derive(Debug, Clone, Default)]
pub struct ShotOptions {
    /// Output folder. `None` means [`paths::default_screenshot_dir`].
    pub dir: Option<PathBuf>,
}

/// Takes a full-screen screenshot and saves it as a timestamped PNG in the
/// output folder. Returns the saved file's path.
pub async fn take_screenshot(opts: &ShotOptions) -> Result<PathBuf> {
    let dir = match &opts.dir {
        Some(dir) => dir.clone(),
        None => paths::default_screenshot_dir()?,
    };
    let conn = portal::session_bus().await?;
    let uri = portal::screenshot_uri(&conn).await?;
    tracing::debug!(%uri, "portal wrote screenshot");
    let source = file_uri_to_path(&uri)?;
    save_into(&source, &dir)
}

/// Converts a `file://` URI (possibly percent-encoded) to a local path.
pub fn file_uri_to_path(uri: &str) -> Result<PathBuf> {
    let parsed = url::Url::parse(uri).map_err(|_| Error::UnsupportedUri(uri.to_owned()))?;
    if parsed.scheme() != "file" {
        return Err(Error::UnsupportedUri(uri.to_owned()));
    }
    parsed
        .to_file_path()
        .map_err(|()| Error::UnsupportedUri(uri.to_owned()))
}

/// Moves the portal's PNG at `source` into `dir` under a timestamped name.
///
/// The destination is created exclusively, so an existing file is never
/// overwritten. The portal's temporary copy is removed afterwards.
pub fn save_into(source: &Path, dir: &Path) -> Result<PathBuf> {
    let mut src = File::open(source)
        .map_err(|e| Error::io(format!("opening {}", source.display()), e))?;
    if !has_png_magic(&mut src)? {
        return Err(Error::UnexpectedFormat(source.to_owned()));
    }
    // Rewind after reading the header.
    let mut src = File::open(source)
        .map_err(|e| Error::io(format!("opening {}", source.display()), e))?;

    let (dest, mut out) = paths::create_unique_file(dir, &Local::now(), "png")?;
    if let Err(e) = io::copy(&mut src, &mut out).and_then(|_| out.sync_all()) {
        let _ = fs::remove_file(&dest);
        return Err(Error::io(format!("writing {}", dest.display()), e));
    }

    if let Err(e) = fs::remove_file(source) {
        tracing::warn!(path = %source.display(), error = %e, "could not remove portal's copy");
    }
    Ok(dest)
}

fn has_png_magic(file: &mut File) -> Result<bool> {
    let mut header = [0u8; 8];
    match file.read_exact(&mut header) {
        Ok(()) => Ok(&header == PNG_MAGIC),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(Error::io("reading portal image", e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINY_PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest-of-file";

    #[test]
    fn file_uri_is_percent_decoded() {
        assert_eq!(
            file_uri_to_path("file:///home/u/Pictures/Screen%20Shot.png").unwrap(),
            PathBuf::from("/home/u/Pictures/Screen Shot.png")
        );
    }

    #[test]
    fn non_file_uri_is_rejected() {
        let err = file_uri_to_path("https://example.com/a.png").unwrap_err();
        assert_eq!(err.code(), "unsupported_uri");
        let err = file_uri_to_path("not a uri").unwrap_err();
        assert_eq!(err.code(), "unsupported_uri");
    }

    #[test]
    fn save_into_moves_png_to_timestamped_file() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("portal.png");
        fs::write(&source, TINY_PNG).unwrap();
        let out = tmp.path().join("out");

        let dest = save_into(&source, &out).unwrap();

        assert_eq!(dest.parent().unwrap(), out);
        let name = dest.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("pinakin-") && name.ends_with(".png"), "{name}");
        assert_eq!(fs::read(&dest).unwrap(), TINY_PNG);
        assert!(!source.exists(), "portal copy should be removed");
    }

    #[test]
    fn save_into_rejects_non_png_and_leaves_no_output() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("portal.jpg");
        fs::write(&source, b"\xff\xd8\xff\xe0 jpeg").unwrap();
        let out = tmp.path().join("out");

        let err = save_into(&source, &out).unwrap_err();

        assert_eq!(err.code(), "unexpected_format");
        assert!(source.exists());
        assert!(!out.exists());
    }

    #[test]
    fn save_into_reports_missing_source() {
        let tmp = tempfile::tempdir().unwrap();
        let err = save_into(&tmp.path().join("missing.png"), tmp.path()).unwrap_err();
        assert_eq!(err.code(), "io");
    }
}
