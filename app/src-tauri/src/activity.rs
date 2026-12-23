//! The audit log, shaped for the Agent activity page: one row per call,
//! newest first, with arguments and results in words.

use std::path::Path;

use chrono::DateTime;
use pinakin_daemon::audit::{Entry, Outcome};
use pinakin_daemon::protocol::ClientKind;
use serde::Serialize;
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    /// RFC 3339, as logged.
    pub time: String,
    /// `14:02:11`.
    pub clock: String,
    /// `2026-12-21`.
    pub day: String,
    pub agent: bool,
    pub client: String,
    pub tool: String,
    pub args: String,
    pub ok: bool,
    /// The error code, for refused or failed calls.
    pub code: Option<String>,
    /// What the call produced, or why it failed.
    pub detail: String,
}

/// The newest `limit` entries as rows, newest first.
pub fn rows(entries: &[Entry], limit: usize) -> Vec<Row> {
    entries.iter().rev().take(limit).map(row).collect()
}

fn row(e: &Entry) -> Row {
    let parsed = DateTime::parse_from_rfc3339(&e.time).ok();
    let (ok, code, detail) = match &e.result {
        Outcome::Ok(v) => (true, None, describe_result(v)),
        Outcome::Error(err) => (false, Some(err.code.clone()), err.message.clone()),
    };
    Row {
        time: e.time.clone(),
        clock: parsed.map_or_else(String::new, |t| t.format("%H:%M:%S").to_string()),
        day: parsed.map_or_else(String::new, |t| t.format("%Y-%m-%d").to_string()),
        agent: e.kind == ClientKind::Agent,
        client: e.client.clone(),
        tool: e.tool.clone(),
        args: describe_args(&e.tool, &e.args),
        ok,
        code,
        detail,
    }
}

fn file_name(v: &Value) -> Option<String> {
    let path = v.as_str()?;
    Some(Path::new(path).file_name().map_or(path.into(), |n| n.to_string_lossy().into_owned()))
}

fn number(v: &Value) -> String {
    match v.as_f64() {
        Some(n) if n.fract() == 0.0 => format!("{n:.0}"),
        Some(n) => format!("{n}"),
        None => v.to_string(),
    }
}

/// A call's arguments in words: `display eDP-1, 30 fps`.
pub fn describe_args(tool: &str, args: &Value) -> String {
    let empty = Map::new();
    let map = args.as_object().unwrap_or(&empty);
    let mut parts = Vec::new();
    for (key, v) in map {
        let part = match key.as_str() {
            "display" => format!("display {}", v.as_str().unwrap_or_default()),
            "region" => {
                let n = |k: &str| v.get(k).map_or_else(|| "?".into(), number);
                format!("region {},{} {}×{}", n("x"), n("y"), n("width"), n("height"))
            }
            "fps" => format!("{} fps", number(v)),
            "format" => v.as_str().unwrap_or_default().to_uppercase(),
            "dir" => format!("to {}", v.as_str().unwrap_or_default()),
            "id" => format!("recording {}", v.as_str().unwrap_or_default()),
            "path" => file_name(v).unwrap_or_default(),
            "timestamps" => {
                let times: Vec<String> = v.as_array().into_iter().flatten().map(number).collect();
                format!("at {} s", times.join(", "))
            }
            "max_edge" => format!("at most {} px", number(v)),
            "limit" => format!("last {}", number(v)),
            "kind" => format!("{}s only", v.as_str().unwrap_or_default()),
            "on" => if v.as_bool() == Some(true) { "on" } else { "off" }.to_owned(),
            other => format!("{other} {v}"),
        };
        parts.push(part);
    }
    if parts.is_empty() {
        return match tool {
            "set_private_mode" => "toggle".into(),
            "screenshot" => "all displays".into(),
            _ => "—".into(),
        };
    }
    parts.join(", ")
}

/// What a successful call produced, in words.
pub fn describe_result(v: &Value) -> String {
    if let Some(name) = v.get("path").and_then(file_name) {
        if let (Some(w), Some(h)) = (v.get("width"), v.get("height")) {
            return format!("{name} ({}×{})", number(w), number(h));
        }
        if let Some(secs) = v.get("duration_secs").and_then(Value::as_f64) {
            return format!("{name} ({secs:.0} s)");
        }
        return name;
    }
    if let Some(n) = v.get("frames") {
        return format!("{} frames", number(n));
    }
    if let Some(list) = v.get("displays").and_then(Value::as_array) {
        let names: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
        return names.join(", ");
    }
    if let Some(list) = v.get("paths").and_then(Value::as_array) {
        return format!("{} captures", list.len());
    }
    if let Some(on) = v.get("on").and_then(Value::as_bool) {
        return format!("private mode {}", if on { "on" } else { "off" });
    }
    if let Some(list) = v.get("recordings").and_then(Value::as_array) {
        return format!("{} recording{}", list.len(), if list.len() == 1 { "" } else { "s" });
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use pinakin_daemon::protocol::ErrorReply;
    use serde_json::json;

    use super::*;

    fn entry(tool: &str, agent: bool, args: Value, result: Outcome) -> Entry {
        Entry {
            time: "2026-12-21T14:02:11.250+05:30".into(),
            kind: if agent { ClientKind::Agent } else { ClientKind::User },
            client: if agent { "claude-code" } else { "cli" }.into(),
            tool: tool.into(),
            args,
            result,
        }
    }

    #[test]
    fn rows_are_newest_first_and_in_words() {
        let entries = vec![
            entry(
                "screenshot",
                true,
                json!({"region": {"x": 0, "y": 0, "width": 1280, "height": 720}}),
                Outcome::Ok(json!({"path": "/p/pinakin-1.png", "width": 2560, "height": 1440})),
            ),
            entry(
                "screenshot",
                true,
                json!({}),
                Outcome::Error(ErrorReply::new("scope_denied", "pass a display or region")),
            ),
        ];
        let rows = rows(&entries, 10);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].ok, rows[0].code.as_deref()), (false, Some("scope_denied")));
        assert_eq!(rows[0].args, "all displays");
        assert_eq!(rows[1].args, "region 0,0 1280×720");
        assert_eq!(rows[1].detail, "pinakin-1.png (2560×1440)");
        assert_eq!((rows[1].clock.as_str(), rows[1].day.as_str()), ("14:02:11", "2026-12-21"));
        assert!(rows[1].agent);
        assert_eq!(super::rows(&entries, 1).len(), 1);
    }

    #[test]
    fn arguments_read_like_sentences() {
        assert_eq!(
            describe_args("record_start", &json!({"display": "eDP-1", "fps": 30})),
            "display eDP-1, 30 fps"
        );
        assert_eq!(
            describe_args("extract_frames", &json!({"path": "/v/pinakin-2.mp4", "timestamps": [2, 10.5]})),
            "pinakin-2.mp4, at 2, 10.5 s"
        );
        assert_eq!(describe_args("set_private_mode", &json!({})), "toggle");
        assert_eq!(describe_args("set_private_mode", &json!({"on": true})), "on");
        assert_eq!(describe_args("list_displays", &json!({})), "—");
    }

    #[test]
    fn results_read_like_sentences() {
        assert_eq!(describe_result(&json!({"frames": 3})), "3 frames");
        assert_eq!(describe_result(&json!({"displays": ["eDP-1", "HDMI-A-1"]})), "eDP-1, HDMI-A-1");
        assert_eq!(
            describe_result(
                &json!({"id": "x", "path": "/v/pinakin-2.mp4", "duration_secs": 41.6, "size_bytes": 1})
            ),
            "pinakin-2.mp4 (42 s)"
        );
        assert_eq!(describe_result(&json!({"on": false, "stopped": null})), "private mode off");
    }
}
