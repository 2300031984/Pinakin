//! Output folders and timestamped file names.

use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

use crate::error::{Error, Result};

const FILE_PREFIX: &str = "pinakin";
const APP_DIR: &str = "Pinakin";

/// Highest collision suffix tried before giving up.
const MAX_SUFFIX: u32 = 9999;

/// Default folder for screenshots: `$XDG_PICTURES_DIR/Pinakin`, falling back
/// to `~/Pictures/Pinakin`.
pub fn default_screenshot_dir() -> Result<PathBuf> {
    if let Some(pictures) = dirs::picture_dir() {
        return Ok(pictures.join(APP_DIR));
    }
    dirs::home_dir().map(|home| home.join("Pictures").join(APP_DIR)).ok_or(Error::NoOutputDir)
}

/// Default folder for recordings: `$XDG_VIDEOS_DIR/Pinakin`, falling back to
/// `~/Videos/Pinakin`.
pub fn default_video_dir() -> Result<PathBuf> {
    if let Some(videos) = dirs::video_dir() {
        return Ok(videos.join(APP_DIR));
    }
    dirs::home_dir().map(|home| home.join("Videos").join(APP_DIR)).ok_or(Error::NoOutputDir)
}

/// Pinakin's state folder, for the audit log, approvals and restore tokens:
/// `$XDG_STATE_HOME/pinakin` on Linux; on Windows and macOS, `pinakin` in
/// the local data folder (`%LOCALAPPDATA%`, `~/Library/Application Support`),
/// as they have no state folder of their own (D113).
pub fn state_dir() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    let base = dirs::state_dir();
    #[cfg(not(target_os = "linux"))]
    let base = dirs::data_local_dir();
    base.map(|d| d.join("pinakin"))
}

/// Expands a leading `~` or `~/` to the home directory.
pub fn expand_tilde(raw: &str) -> Result<PathBuf> {
    let rest = match raw.strip_prefix('~') {
        None => return Ok(PathBuf::from(raw)),
        Some("") => "",
        Some(rest) => match rest.strip_prefix('/') {
            Some(rest) => rest,
            // `~user/...` is not supported.
            None => return Ok(PathBuf::from(raw)),
        },
    };
    let home = dirs::home_dir().ok_or(Error::NoOutputDir)?;
    Ok(if rest.is_empty() { home } else { home.join(rest) })
}

/// File name for a capture taken at `ts`, e.g. `pinakin-2026-12-15_15-45-03.png`.
///
/// `n` is the collision counter: 0 gives the plain name, 2 and up append `-n`.
pub fn timestamped_name(ts: &DateTime<Local>, ext: &str, n: u32) -> String {
    let stamp = ts.format("%Y-%m-%d_%H-%M-%S");
    if n == 0 { format!("{FILE_PREFIX}-{stamp}.{ext}") } else { format!("{FILE_PREFIX}-{stamp}-{n}.{ext}") }
}

/// Creates `dir` if needed, then atomically creates a new, empty file in it
/// with a timestamped name that does not collide with an existing file.
pub fn create_unique_file(dir: &Path, ts: &DateTime<Local>, ext: &str) -> Result<(PathBuf, File)> {
    fs::create_dir_all(dir).map_err(|e| Error::io(format!("creating {}", dir.display()), e))?;

    for n in std::iter::once(0).chain(2..=MAX_SUFFIX) {
        let path = dir.join(timestamped_name(ts, ext, n));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::io(format!("creating {}", path.display()), e)),
        }
    }
    Err(Error::io(format!("no free file name in {}", dir.display()), ErrorKind::AlreadyExists.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn ts() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 5, 9, 4, 3).unwrap()
    }

    #[test]
    fn name_is_zero_padded_and_sortable() {
        assert_eq!(timestamped_name(&ts(), "png", 0), "pinakin-2026-12-05_09-04-03.png");
    }

    #[test]
    fn name_with_collision_suffix() {
        assert_eq!(timestamped_name(&ts(), "jpg", 3), "pinakin-2026-12-05_09-04-03-3.jpg");
    }

    #[test]
    fn create_unique_file_creates_missing_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("a/b");
        let (path, _) = create_unique_file(&dir, &ts(), "png").unwrap();
        assert_eq!(path, dir.join("pinakin-2026-12-05_09-04-03.png"));
        assert!(path.is_file());
    }

    #[test]
    fn create_unique_file_never_overwrites() {
        let tmp = tempfile::tempdir().unwrap();
        let first = tmp.path().join("pinakin-2026-12-05_09-04-03.png");
        fs::write(&first, b"keep").unwrap();

        let (second, _) = create_unique_file(tmp.path(), &ts(), "png").unwrap();
        let (third, _) = create_unique_file(tmp.path(), &ts(), "png").unwrap();

        assert_eq!(second, tmp.path().join("pinakin-2026-12-05_09-04-03-2.png"));
        assert_eq!(third, tmp.path().join("pinakin-2026-12-05_09-04-03-3.png"));
        assert_eq!(fs::read(&first).unwrap(), b"keep");
    }

    #[test]
    fn tilde_expands_to_home() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand_tilde("~").unwrap(), home);
        assert_eq!(expand_tilde("~/Pictures/Pinakin").unwrap(), home.join("Pictures/Pinakin"));
        assert_eq!(expand_tilde("/abs/~/x").unwrap(), PathBuf::from("/abs/~/x"));
        assert_eq!(expand_tilde("~other/x").unwrap(), PathBuf::from("~other/x"));
    }

    #[test]
    fn default_dir_ends_with_app_dir() {
        // Depends on the environment, but must always end in our folder when it resolves.
        if let Ok(dir) = default_screenshot_dir() {
            assert!(dir.ends_with(APP_DIR));
        }
    }
}
