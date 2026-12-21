//! Listing saved captures: Pinakin's screenshots and recordings in the output
//! folders, newest first.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// What a capture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureKind {
    Screenshot,
    Recording,
}

/// A saved capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureInfo {
    /// The file name without its extension.
    pub id: String,
    pub kind: CaptureKind,
    pub path: PathBuf,
    pub size_bytes: u64,
    /// Last modified, RFC 3339 in local time.
    pub modified: String,
    /// Image size, for screenshots.
    pub width: Option<u32>,
    pub height: Option<u32>,
}

const PREFIX: &str = "pinakin-";

/// The kind of a Pinakin capture file, from its name.
pub fn kind_of(path: &Path) -> Option<CaptureKind> {
    let name = path.file_name()?.to_str()?;
    if !name.starts_with(PREFIX) {
        return None;
    }
    match path.extension()?.to_str()? {
        "png" | "jpg" => Some(CaptureKind::Screenshot),
        "mp4" => Some(CaptureKind::Recording),
        _ => None,
    }
}

struct Found {
    path: PathBuf,
    kind: CaptureKind,
    size: u64,
    modified: SystemTime,
}

fn scan(dir: &Path, want: Option<CaptureKind>, out: &mut Vec<Found>) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Error::io(format!("reading {}", dir.display()), e)),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(kind) = kind_of(&path) else { continue };
        if want.is_some_and(|w| w != kind) || out.iter().any(|f| f.path == path) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        out.push(Found {
            path,
            kind,
            size: meta.len(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        });
    }
    Ok(())
}

/// Up to `limit` captures from `dirs`, newest first, optionally of one kind.
/// Missing folders are skipped. A file in two of the folders is listed once.
pub fn list(dirs: &[&Path], kind: Option<CaptureKind>, limit: usize) -> Result<Vec<CaptureInfo>> {
    let mut found = Vec::new();
    for dir in dirs {
        scan(dir, kind, &mut found)?;
    }
    // Names sort by time (D6); the name breaks ties within a second.
    found.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.path.cmp(&a.path)));
    found.truncate(limit);

    Ok(found
        .into_iter()
        .map(|f| {
            let (width, height) = match f.kind {
                CaptureKind::Screenshot => match image::image_dimensions(&f.path) {
                    Ok((w, h)) => (Some(w), Some(h)),
                    Err(_) => (None, None),
                },
                CaptureKind::Recording => (None, None),
            };
            CaptureInfo {
                id: f.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
                kind: f.kind,
                modified: DateTime::<Local>::from(f.modified).to_rfc3339(),
                path: f.path,
                size_bytes: f.size,
                width,
                height,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn touch(path: &Path, age_secs: u64) {
        fs::write(path, b"x").unwrap();
        let time = SystemTime::now() - Duration::from_secs(age_secs);
        fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    }

    #[test]
    fn kinds_come_from_prefix_and_extension() {
        assert_eq!(kind_of(Path::new("/a/pinakin-x.png")), Some(CaptureKind::Screenshot));
        assert_eq!(kind_of(Path::new("/a/pinakin-x.jpg")), Some(CaptureKind::Screenshot));
        assert_eq!(kind_of(Path::new("/a/pinakin-x.mp4")), Some(CaptureKind::Recording));
        assert_eq!(kind_of(Path::new("/a/other.png")), None);
        assert_eq!(kind_of(Path::new("/a/pinakin-x.txt")), None);
    }

    #[test]
    fn lists_newest_first_with_limit_and_kind() {
        let tmp = tempfile::tempdir().unwrap();
        let shots = tmp.path().join("shots");
        let videos = tmp.path().join("videos");
        fs::create_dir_all(&shots).unwrap();
        fs::create_dir_all(&videos).unwrap();
        image::RgbImage::new(4, 3).save(shots.join("pinakin-b.png")).unwrap();
        fs::File::options()
            .write(true)
            .open(shots.join("pinakin-b.png"))
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(20))
            .unwrap();
        touch(&shots.join("pinakin-a.jpg"), 30);
        touch(&videos.join("pinakin-c.mp4"), 10);
        touch(&videos.join("notes.txt"), 0);

        let all = list(&[&shots, &videos], None, 10).unwrap();
        let ids: Vec<_> = all.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["pinakin-c", "pinakin-b", "pinakin-a"]);
        assert_eq!(all[0].kind, CaptureKind::Recording);
        assert_eq!((all[1].width, all[1].height), (Some(4), Some(3)));
        assert_eq!(all[0].width, None);

        let shots_only = list(&[&shots, &videos], Some(CaptureKind::Screenshot), 1).unwrap();
        assert_eq!(shots_only.len(), 1);
        assert_eq!(shots_only[0].id, "pinakin-b");
    }

    #[test]
    fn missing_and_shared_folders() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("pinakin-a.png"), 0);
        let missing = tmp.path().join("nope");
        let listed = list(&[tmp.path(), tmp.path(), &missing], None, 10).unwrap();
        assert_eq!(listed.len(), 1, "a folder given twice is listed once");
    }
}
