//! The gallery (5.6): Pinakin's screenshots and recordings in the output
//! folders, newest first, each with who made it.
//!
//! Who made a capture comes from the audit log, which records every
//! capture with its client. A capture whose entry was pruned has no known
//! source.

use std::collections::HashMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use pinakin_core::Config;
use pinakin_core::captures::{self, CaptureInfo, CaptureKind};
use pinakin_daemon::audit::{Entry, Outcome};
use pinakin_daemon::protocol::{ClientKind, MAX_LIST_LIMIT};
use serde::Serialize;

use crate::error::{Result, UiError};

/// Who made a capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Source {
    pub agent: bool,
    /// The client's name: an agent such as `claude-code`, or `cli` or `app`
    /// for the user.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    #[serde(flatten)]
    pub info: CaptureInfo,
    pub name: String,
    pub source: Option<Source>,
}

/// Capture paths to the client that made them. The first entry naming a
/// path wins: a recording belongs to whoever started it, not to whoever
/// stopped it.
pub fn sources(entries: &[Entry]) -> HashMap<PathBuf, Source> {
    let mut map = HashMap::new();
    for e in entries {
        let Outcome::Ok(result) = &e.result else { continue };
        let Some(path) = result.get("path").and_then(|p| p.as_str()) else { continue };
        map.entry(PathBuf::from(path))
            .or_insert_with(|| Source { agent: e.kind == ClientKind::Agent, name: e.client.clone() });
    }
    map
}

fn dirs(config: &Config) -> [&Path; 2] {
    [config.output.screenshot_dir.as_path(), config.output.video_dir.as_path()]
}

/// The newest captures, as many as `list_captures` returns at most.
/// Files in `recording` are still being written, so they are left out.
pub fn items(config: &Config, entries: &[Entry], recording: &[PathBuf]) -> Result<Vec<Item>> {
    let sources = sources(entries);
    let found = captures::list(&dirs(config), None, MAX_LIST_LIMIT)?;
    Ok(found
        .into_iter()
        .filter(|info| !recording.contains(&info.path))
        .map(|info| Item {
            name: info.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            source: sources.get(&info.path).cloned(),
            info,
        })
        .collect())
}

/// Changes whenever a capture is added, removed or rewritten, so the UI
/// can refresh the gallery without a restart.
/// A file in `recording` grows all the time, so it is left out until done.
pub fn fingerprint(config: &Config, recording: &[PathBuf]) -> u64 {
    let mut seen: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    for dir in dirs(config) {
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if captures::kind_of(&path).is_none() || recording.contains(&path) {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                seen.push((path, meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
            }
        }
    }
    seen.sort();
    let mut hasher = DefaultHasher::new();
    seen.hash(&mut hasher);
    hasher.finish()
}

/// `path`, if it is one of Pinakin's captures in the output folders. The
/// UI acts only on those: open, copy, delete.
pub fn owned(path: &Path, config: &Config) -> Result<PathBuf> {
    let refuse = || UiError::new("path_not_allowed", format!("{} is not a Pinakin capture", path.display()));
    let real = path.canonicalize().map_err(|e| UiError::io(path.display(), e))?;
    if captures::kind_of(&real).is_none() || !real.is_file() {
        return Err(refuse());
    }
    let inside =
        dirs(config).iter().filter_map(|d| d.canonicalize().ok()).any(|d| real.parent() == Some(d.as_path()));
    if inside { Ok(real) } else { Err(refuse()) }
}

/// What a capture is, for paths that [`owned`] accepted.
pub fn kind(path: &Path) -> Option<CaptureKind> {
    captures::kind_of(path)
}

/// Deletes a capture after [`owned`] checks it.
pub fn delete(path: &Path, config: &Config) -> Result<()> {
    let real = owned(path, config)?;
    fs::remove_file(&real).map_err(|e| UiError::io(format!("deleting {}", real.display()), e))
}

#[cfg(test)]
mod tests {
    use pinakin_core::config::Output;
    use serde_json::json;

    use super::*;

    fn entry(kind: ClientKind, client: &str, tool: &str, result: Outcome) -> Entry {
        Entry {
            time: "2026-12-21T14:00:00+00:00".into(),
            kind,
            client: client.into(),
            tool: tool.into(),
            args: json!({}),
            result,
        }
    }

    fn config(shots: &Path, videos: &Path) -> Config {
        Config {
            output: Output {
                screenshot_dir: shots.to_owned(),
                video_dir: videos.to_owned(),
                ..Output::default()
            },
            ..Config::default()
        }
    }

    fn png(path: &Path) {
        image::RgbaImage::new(4, 3).save(path).unwrap();
    }

    #[test]
    fn a_recording_belongs_to_whoever_started_it() {
        let rec = "/v/pinakin-2026-12-21_14-10-03.mp4";
        let entries = [
            entry(
                ClientKind::Agent,
                "claude-code",
                "record_start",
                Outcome::Ok(json!({"id": "x", "path": rec})),
            ),
            entry(ClientKind::User, "cli", "stop", Outcome::Ok(json!({"path": rec, "duration_secs": 4.0}))),
            entry(
                ClientKind::Agent,
                "codex",
                "screenshot",
                Outcome::Error(pinakin_daemon::protocol::ErrorReply::new("scope_denied", "no")),
            ),
            entry(ClientKind::User, "app", "screenshot", Outcome::Ok(json!({"path": "/p/pinakin-1.png"}))),
        ];
        let map = sources(&entries);
        assert_eq!(map.len(), 2);
        assert_eq!(map[Path::new(rec)], Source { agent: true, name: "claude-code".into() });
        assert_eq!(map[Path::new("/p/pinakin-1.png")], Source { agent: false, name: "app".into() });
    }

    #[test]
    fn items_carry_their_source_and_new_files_change_the_fingerprint() {
        let tmp = tempfile::tempdir().unwrap();
        let (shots, videos) = (tmp.path().join("shots"), tmp.path().join("videos"));
        fs::create_dir_all(&shots).unwrap();
        fs::create_dir_all(&videos).unwrap();
        let config = config(&shots, &videos);
        let empty = fingerprint(&config, &[]);

        let mine = shots.join("pinakin-2026-12-21_14-00-00.png");
        let theirs = shots.join("pinakin-2026-12-21_14-00-01.png");
        png(&mine);
        png(&theirs);
        fs::write(shots.join("notes.txt"), "not a capture").unwrap();
        let entries = [entry(
            ClientKind::Agent,
            "claude-code",
            "screenshot",
            Outcome::Ok(json!({"path": theirs, "width": 4, "height": 3})),
        )];

        let items = items(&config, &entries, &[]).unwrap();
        assert_eq!(items.len(), 2);
        let by_name = |p: &Path| items.iter().find(|i| i.info.path == p).unwrap();
        assert_eq!(by_name(&theirs).source.as_ref().unwrap().name, "claude-code");
        assert_eq!(by_name(&mine).source, None, "no audit entry, no known source");
        assert_eq!(by_name(&mine).name, "pinakin-2026-12-21_14-00-00.png");

        let two = fingerprint(&config, &[]);
        assert_ne!(two, empty);
        assert_eq!(fingerprint(&config, &[]), two, "nothing changed");
        delete(&mine, &config).unwrap();
        assert!(!mine.exists());
        assert_ne!(fingerprint(&config, &[]), two);
    }

    #[test]
    fn a_recording_in_progress_is_left_out_until_it_ends() {
        let tmp = tempfile::tempdir().unwrap();
        let (shots, videos) = (tmp.path().join("shots"), tmp.path().join("videos"));
        fs::create_dir_all(&shots).unwrap();
        fs::create_dir_all(&videos).unwrap();
        let config = config(&shots, &videos);
        let growing = videos.join("pinakin-2026-12-22_23-00-00.mp4");
        fs::write(&growing, [0u8; 10]).unwrap();
        let recording = [growing.clone()];
        let before = fingerprint(&config, &recording);
        fs::write(&growing, [0u8; 5000]).unwrap();
        assert_eq!(fingerprint(&config, &recording), before, "its growth isn't a change");
        assert!(items(&config, &[], &recording).unwrap().is_empty());
        assert_ne!(fingerprint(&config, &[]), before, "it shows once it's done");
    }

    #[test]
    fn only_captures_in_the_output_folders_are_owned() {
        let tmp = tempfile::tempdir().unwrap();
        let (shots, videos) = (tmp.path().join("shots"), tmp.path().join("videos"));
        fs::create_dir_all(shots.join("sub")).unwrap();
        fs::create_dir_all(&videos).unwrap();
        let config = config(&shots, &videos);

        let good = shots.join("pinakin-1.png");
        png(&good);
        assert_eq!(owned(&good, &config).unwrap(), good.canonicalize().unwrap());

        let elsewhere = tmp.path().join("pinakin-2.png");
        png(&elsewhere);
        let nested = shots.join("sub/pinakin-3.png");
        png(&nested);
        let renamed = shots.join("holiday.png");
        png(&renamed);
        let link = shots.join("pinakin-4.png");
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        for bad in [&elsewhere, &nested, &renamed, &link, &shots.join("pinakin-missing.png")] {
            assert!(owned(bad, &config).is_err(), "{}", bad.display());
            assert!(delete(bad, &config).is_err());
        }
        assert!(elsewhere.exists() && nested.exists() && renamed.exists());
    }
}
