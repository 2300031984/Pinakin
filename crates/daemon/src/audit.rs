//! The audit log (5.4): one JSON line per request, with time, client, tool,
//! arguments and result. Never image data.
//!
//! The file is `$XDG_STATE_HOME/pinakin/audit.jsonl`, readable only by the
//! user. Entries older than `audit_log_days` are dropped at most once a day.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, FixedOffset, Local};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::protocol::{Client, ClientKind, ErrorReply, Reply, Request};

/// How often old entries are dropped.
const PRUNE_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// One line of the audit log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// RFC 3339, local time with offset.
    pub time: String,
    pub kind: ClientKind,
    pub client: String,
    /// The MCP tool for agents, otherwise the IPC command.
    pub tool: String,
    pub args: Value,
    pub result: Outcome,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Ok(Value),
    Error(ErrorReply),
}

impl Entry {
    pub fn new(
        time: DateTime<Local>,
        client: &Client,
        request: &Request,
        result: &Result<Reply, ErrorReply>,
    ) -> Entry {
        Entry {
            time: time.to_rfc3339(),
            kind: client.kind,
            client: client.name.clone(),
            tool: client.tool.clone().unwrap_or_else(|| request.cmd().to_owned()),
            args: args_of(request),
            result: match result {
                Ok(reply) => Outcome::Ok(summary(reply)),
                Err(e) => Outcome::Error(e.clone()),
            },
        }
    }
}

/// The request's fields, without `cmd` and unset values.
fn args_of(request: &Request) -> Value {
    let mut args = match serde_json::to_value(request) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    };
    args.remove("cmd");
    args.retain(|_, v| !v.is_null());
    Value::Object(args)
}

/// What a reply produced, without pixels.
fn summary(reply: &Reply) -> Value {
    match reply {
        Reply::Screenshot(c) => json!({"path": c.path, "width": c.width, "height": c.height}),
        Reply::Status(s) => {
            json!({"recordings": s.recordings.iter().map(|r| &r.id).collect::<Vec<_>>()})
        }
        Reply::RecordingStarted(r) => json!({"id": r.id, "path": r.path, "fps": r.fps}),
        Reply::RecordingSaved(r) => serde_json::to_value(r).unwrap_or(Value::Null),
        Reply::Displays(d) => {
            json!({"displays": d.displays.iter().map(|d| &d.name).collect::<Vec<_>>()})
        }
        Reply::Captures(c) => json!({"paths": c.captures.iter().map(|c| &c.path).collect::<Vec<_>>()}),
        Reply::Frames(f) => json!({"frames": f.frames.len()}),
        Reply::PrivateMode(p) => {
            json!({"on": p.on, "stopped": p.stopped.as_ref().map(|s| &s.path)})
        }
        // A frozen frame is not a saved capture: no path (D98).
        Reply::Frozen(f) => json!({"frozen": true, "width": f.width, "height": f.height}),
        Reply::Discarded { removed } => json!({"saved": false, "removed": removed}),
    }
}

/// Whether a request is logged: everything except the user's `status`, which
/// the app polls.
pub(crate) fn is_audited(client: &Client, request: &Request) -> bool {
    client.is_agent() || !matches!(request, Request::Status)
}

/// The log file. `None` keeps no log (tests that don't look at it).
pub(crate) struct AuditLog {
    path: Option<PathBuf>,
    /// Serializes writers, and remembers when entries were last pruned.
    last_prune: tokio::sync::Mutex<Option<Instant>>,
}

impl AuditLog {
    pub(crate) fn new(path: Option<PathBuf>) -> Self {
        AuditLog { path, last_prune: tokio::sync::Mutex::new(None) }
    }

    /// `$XDG_STATE_HOME/pinakin/audit.jsonl`.
    pub fn default_path() -> Option<PathBuf> {
        default_path()
    }

    /// Appends `entry`, first dropping entries older than `keep_days` if a
    /// day has passed since the last time. A failure is logged, not returned:
    /// the request has already run.
    pub(crate) async fn record(&self, entry: Entry, keep_days: u32) {
        let Some(path) = self.path.clone() else { return };
        let mut last_prune = self.last_prune.lock().await;
        let prune = last_prune.is_none_or(|t| t.elapsed() >= PRUNE_EVERY);
        let result = tokio::task::spawn_blocking(move || {
            if prune && keep_days > 0 {
                let cutoff = Local::now() - chrono::Duration::days(i64::from(keep_days));
                match prune_before(&path, cutoff.fixed_offset()) {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(dropped = n, "pruned the audit log"),
                    Err(e) => tracing::warn!(error = %e, "pruning the audit log failed"),
                }
            }
            append(&path, &entry)
        })
        .await;
        match result {
            Ok(Ok(())) => {
                if prune {
                    *last_prune = Some(Instant::now());
                }
            }
            Ok(Err(e)) => tracing::warn!(error = %e, "writing the audit log failed"),
            Err(e) => tracing::warn!(error = %e, "writing the audit log failed"),
        }
    }
}

fn ensure_parent(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(dir) => pinakin_core::private::create_dir_all(dir),
        None => Ok(()),
    }
}

/// Appends one entry as a JSON line; the file is created as 0600.
pub fn append(path: &Path, entry: &Entry) -> io::Result<()> {
    ensure_parent(path)?;
    let mut line = serde_json::to_vec(entry).map_err(io::Error::other)?;
    line.push(b'\n');
    pinakin_core::private::file_options().create(true).append(true).open(path)?.write_all(&line)
}

/// Rewrites the log without entries older than `cutoff`; returns how many
/// were dropped. Lines whose time can't be read are kept.
pub fn prune_before(path: &Path, cutoff: DateTime<FixedOffset>) -> io::Result<usize> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut kept = Vec::new();
    let mut dropped = 0;
    for line in BufReader::new(file).lines() {
        let line = line?;
        if is_older(&line, cutoff) {
            dropped += 1;
        } else {
            kept.extend_from_slice(line.as_bytes());
            kept.push(b'\n');
        }
    }
    if dropped == 0 {
        return Ok(0);
    }
    let tmp = path.with_extension("jsonl.tmp");
    pinakin_core::private::file_options()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)?
        .write_all(&kept)?;
    fs::rename(&tmp, path)?;
    Ok(dropped)
}

fn is_older(line: &str, cutoff: DateTime<FixedOffset>) -> bool {
    #[derive(Deserialize)]
    struct Time {
        time: String,
    }
    serde_json::from_str::<Time>(line)
        .ok()
        .and_then(|t| DateTime::parse_from_rfc3339(&t.time).ok())
        .is_some_and(|t| t < cutoff)
}

/// `audit.jsonl` in the state folder: `$XDG_STATE_HOME/pinakin` on Linux
/// (see [`pinakin_core::paths::state_dir`]).
pub fn default_path() -> Option<PathBuf> {
    pinakin_core::paths::state_dir().map(|d| d.join("audit.jsonl"))
}

/// Reads entries, oldest first, skipping lines that don't parse.
pub fn read(path: &Path) -> io::Result<Vec<Entry>> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut entries = Vec::new();
    for line in BufReader::new(file).lines() {
        if let Ok(entry) = serde_json::from_str(&line?) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use pinakin_core::Capture;

    use super::*;
    use crate::protocol::{FrameData, FrameList, ScreenshotArgs};

    fn at(day: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, day, 10, 0, 0).unwrap()
    }

    fn shot_entry(day: u32) -> Entry {
        let request =
            Request::Screenshot(ScreenshotArgs { display: Some("eDP-1".into()), ..Default::default() });
        let result = Ok(Reply::Screenshot(Capture {
            path: "/p/pinakin-1.png".into(),
            width: 10,
            height: 20,
            format: pinakin_core::ImageFormat::Png,
        }));
        Entry::new(at(day), &Client::agent("claude-code", "screenshot"), &request, &result)
    }

    #[test]
    fn entries_have_a_stable_format() {
        let entry = shot_entry(21);
        let mut value = serde_json::to_value(&entry).unwrap();
        assert!(value["time"].as_str().unwrap().starts_with("2026-12-21T10:00:00"));
        value["time"] = json!("t");
        assert_eq!(
            value,
            json!({
                "time": "t",
                "kind": "agent",
                "client": "claude-code",
                "tool": "screenshot",
                "args": {"display": "eDP-1"},
                "result": {"ok": {"path": "/p/pinakin-1.png", "width": 10, "height": 20}}
            })
        );

        let failed = Entry::new(
            at(21),
            &Client::user("cli"),
            &Request::Status,
            &Err(ErrorReply::new("private_mode", "private mode is on")),
        );
        let value = serde_json::to_value(&failed).unwrap();
        assert_eq!(value["kind"], "user");
        assert_eq!(value["tool"], "status", "users are logged by command");
        assert_eq!(value["args"], json!({}));
        assert_eq!(
            value["result"],
            json!({"error": {"code": "private_mode", "message": "private mode is on"}})
        );
    }

    #[test]
    fn pixels_are_never_logged() {
        let result = Ok(Reply::Frames(FrameList {
            frames: vec![FrameData {
                timestamp_secs: 1.0,
                width: 2,
                height: 2,
                png_base64: "iVBORw0KGgo-secret-pixels".into(),
            }],
        }));
        let request = Request::Status;
        let entry = Entry::new(at(21), &Client::agent("a", "extract_frames"), &request, &result);
        let text = serde_json::to_string(&entry).unwrap();
        assert!(!text.contains("secret-pixels"), "{text}");
        assert_eq!(entry.result, Outcome::Ok(json!({"frames": 1})));
    }

    #[test]
    fn the_users_status_polling_is_not_logged() {
        assert!(!is_audited(&Client::user("app"), &Request::Status));
        assert!(is_audited(&Client::agent("a", "record_status"), &Request::Status));
        assert!(is_audited(&Client::user("cli"), &Request::ListDisplays));
    }

    #[test]
    fn append_creates_a_private_file_and_read_returns_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("state/pinakin/audit.jsonl");
        append(&path, &shot_entry(20)).unwrap();
        append(&path, &shot_entry(21)).unwrap();
        std::fs::write(&path, std::fs::read_to_string(&path).unwrap() + "not json\n").unwrap();

        let entries = read(&path).unwrap();
        assert_eq!(entries, [shot_entry(20), shot_entry(21)]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let dir_mode = std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode();
            assert_eq!(dir_mode & 0o777, 0o700);
        }
    }

    #[test]
    fn pruning_drops_only_old_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("audit.jsonl");
        for day in [1, 10, 20, 21] {
            append(&path, &shot_entry(day)).unwrap();
        }
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"time\":\"garbage\"}\n");
        std::fs::write(&path, text).unwrap();

        let dropped = prune_before(&path, at(15).fixed_offset()).unwrap();

        assert_eq!(dropped, 2);
        let days: Vec<_> = read(&path).unwrap().iter().map(|e| e.time[8..10].to_owned()).collect();
        assert_eq!(days, ["20", "21"]);
        assert!(std::fs::read_to_string(&path).unwrap().contains("garbage"), "unreadable lines kept");
        assert_eq!(prune_before(&path, at(15).fixed_offset()).unwrap(), 0);
        assert_eq!(prune_before(&tmp.path().join("none"), at(15).fixed_offset()).unwrap(), 0);
    }
}
