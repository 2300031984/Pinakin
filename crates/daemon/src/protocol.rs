//! IPC messages between clients and the daemon.
//!
//! One request per connection: the client writes one JSON object and a
//! newline, the daemon answers with one JSON object and a newline, then
//! closes the connection.
//!
//! A request may say who sends it with a `client` field next to `cmd`
//! ([`Envelope`]); without one it counts as the user.

use std::path::PathBuf;

use pinakin_core::captures::{CaptureInfo, CaptureKind};
use pinakin_core::{Area, Capture, Display, ImageFormat, Rect};
use serde::{Deserialize, Serialize};

/// Largest request the daemon reads, in bytes.
pub const MAX_REQUEST_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Screenshot(ScreenshotArgs),
    Status,
    RecordStart(RecordArgs),
    RecordStop(StopArgs),
    ListDisplays,
    ListCaptures(ListArgs),
    ExtractFrames(FramesArgs),
    SetPrivateMode(PrivateArgs),
    /// Drag-to-select (D98): the whole desktop, frozen for the overlay.
    SelectFreeze,
    /// Saves an area of the frozen frame as a screenshot, and drops the frame.
    SelectSave(SelectSaveArgs),
    /// Drops the frozen frame without saving anything.
    SelectDiscard(SelectDiscardArgs),
}

impl Request {
    /// The `cmd` name, as on the wire.
    pub fn cmd(&self) -> &'static str {
        match self {
            Request::Screenshot(_) => "screenshot",
            Request::Status => "status",
            Request::RecordStart(_) => "record_start",
            Request::RecordStop(_) => "record_stop",
            Request::ListDisplays => "list_displays",
            Request::ListCaptures(_) => "list_captures",
            Request::ExtractFrames(_) => "extract_frames",
            Request::SetPrivateMode(_) => "set_private_mode",
            Request::SelectFreeze => "select_freeze",
            Request::SelectSave(_) => "select_save",
            Request::SelectDiscard(_) => "select_discard",
        }
    }

    /// This request, sent by `client`.
    pub fn by(self, client: Client) -> Envelope {
        Envelope { client, request: self }
    }
}

/// Who sends a request (5.4). Self-declared: the socket is user-only, so
/// every client is one of the user's own programs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Client {
    pub kind: ClientKind,
    /// `cli`, `app`, or an agent's MCP client name such as `claude-code`.
    pub name: String,
    /// The MCP tool behind the request, for the audit log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
}

impl Client {
    pub fn user(name: impl Into<String>) -> Self {
        Client { kind: ClientKind::User, name: name.into(), tool: None }
    }

    pub fn agent(name: impl Into<String>, tool: impl Into<String>) -> Self {
        Client { kind: ClientKind::Agent, name: name.into(), tool: Some(tool.into()) }
    }

    pub fn is_agent(&self) -> bool {
        self.kind == ClientKind::Agent
    }
}

impl Default for Client {
    /// A request without a `client` field.
    fn default() -> Self {
        Client::user("unknown")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    /// The person at the computer: the CLI, keybinds, the app.
    User,
    /// An AI agent, through `pinakin mcp`.
    Agent,
}

/// A request and its sender: `{"client": {...}, "cmd": ..., ...}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    #[serde(default)]
    pub client: Client,
    #[serde(flatten)]
    pub request: Request,
}

/// Arguments for switching private mode.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrivateArgs {
    /// The new state; `None` toggles.
    pub on: Option<bool>,
}

/// Default and largest `limit` for `list_captures`.
pub const DEFAULT_LIST_LIMIT: usize = 20;
pub const MAX_LIST_LIMIT: usize = 200;
/// Most timestamps in one `extract_frames` request.
pub const MAX_FRAMES: usize = 20;
/// Default longer edge of extracted frames, in pixels.
pub const DEFAULT_FRAME_EDGE: u32 = 1920;

/// Arguments for listing saved captures.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ListArgs {
    /// 1 to 200; default 20.
    pub limit: Option<usize>,
    pub kind: Option<CaptureKind>,
}

/// Arguments for extracting frames from a recording.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FramesArgs {
    /// A recording inside the configured video folder.
    pub path: PathBuf,
    /// Seconds from the start, 1 to 20 of them.
    pub timestamps: Vec<f64>,
    /// Longest edge of each frame in pixels; default 1920.
    #[serde(default)]
    pub max_edge: Option<u32>,
}

/// Arguments for a screenshot. Unset fields use the config file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScreenshotArgs {
    /// One monitor, by connector name. Not combinable with `region`.
    pub display: Option<String>,
    /// A rectangle in logical coordinates. Not combinable with `display`.
    pub region: Option<Rect>,
    pub format: Option<ImageFormat>,
    /// Output folder, as an absolute path.
    pub dir: Option<PathBuf>,
}

/// Arguments for saving a selection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectSaveArgs {
    /// The frozen frame, from `select_freeze`.
    pub id: String,
    /// The display the area was drawn on, by connector name.
    pub display: String,
    /// The area, in logical pixels from that display's top-left corner.
    pub area: Area,
}

/// Arguments for dropping a selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectDiscardArgs {
    pub id: String,
}

/// A frozen frame for the selection overlay. The file is the daemon's: it
/// is removed on save, on discard, when private mode comes on, after
/// [`FROZEN_TTL_SECS`], and when the daemon starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frozen {
    pub id: String,
    /// A PNG of the whole desktop, readable only by the user.
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    /// The layout when the frame was taken.
    pub displays: Vec<Display>,
}

/// How long a frozen frame lives if nobody saves or discards it.
pub const FROZEN_TTL_SECS: u64 = 300;

/// Arguments for starting a recording. Unset fields use the config file.
/// With neither `display` nor `region`, the user picks the monitor in the
/// portal dialog.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RecordArgs {
    /// One monitor, by connector name. Not combinable with `region`.
    pub display: Option<String>,
    /// A rectangle in logical coordinates, inside one monitor. Not
    /// combinable with `display`.
    pub region: Option<Rect>,
    /// Frames per second, 1 to 120.
    pub fps: Option<u32>,
    /// Output folder, as an absolute path.
    pub dir: Option<PathBuf>,
}

/// Arguments for stopping a recording.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StopArgs {
    /// The recording to stop. `None` stops the active one.
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Response {
    Ok(Reply),
    Error(ErrorReply),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reply {
    Screenshot(Capture),
    Status(Status),
    RecordingStarted(ActiveRecording),
    RecordingSaved(SavedRecording),
    Displays(DisplayList),
    Captures(CaptureList),
    Frames(FrameList),
    PrivateMode(PrivateState),
    Frozen(Frozen),
    /// `removed` is false if the frame was already gone.
    Discarded {
        removed: bool,
    },
}

/// Private mode after a `set_private_mode`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrivateState {
    pub on: bool,
    /// The recording that switching it on stopped, if one was running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<SavedRecording>,
}

/// Something capturing the screen right now: the indicator (5.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub kind: ActivityKind,
    pub client: Client,
    /// What is captured, in words: "display eDP-1", "region 0,0 800x600"...
    pub target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Screenshot,
    Recording,
}

/// Describes a capture target for people: the indicator and approval prompts.
pub fn describe_target(display: Option<&str>, region: Option<&Rect>, recording: bool) -> String {
    match (display, region) {
        (Some(name), _) => format!("display {name}"),
        (None, Some(r)) => format!("region {},{} {}x{}", r.x, r.y, r.width, r.height),
        (None, None) if recording => "a display chosen in the dialog".to_owned(),
        (None, None) => "all displays".to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayList {
    pub displays: Vec<Display>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureList {
    pub captures: Vec<CaptureInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameList {
    pub frames: Vec<FrameData>,
}

/// One frame from `extract_frames`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameData {
    pub timestamp_secs: f64,
    pub width: u32,
    pub height: u32,
    /// The PNG file, base64-encoded.
    pub png_base64: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    pub pid: u32,
    pub uptime_secs: u64,
    /// Screenshot requests running or waiting for their turn.
    pub captures_pending: usize,
    /// Recordings in progress (at most one).
    #[serde(default)]
    pub recordings: Vec<ActiveRecording>,
    #[serde(default)]
    pub private_mode: bool,
    /// Captures running now, and who asked for them.
    #[serde(default)]
    pub active: Vec<Activity>,
}

/// A recording in progress.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveRecording {
    /// Stable id: the file name without its extension.
    pub id: String,
    pub path: PathBuf,
    pub fps: u32,
    /// Seconds since the recording started.
    pub elapsed_secs: f64,
}

/// A finished recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedRecording {
    pub id: String,
    pub path: PathBuf,
    pub duration_secs: f64,
    pub size_bytes: u64,
}

/// A structured error: `code` is stable and machine-readable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorReply {
    pub code: String,
    pub message: String,
}

impl ErrorReply {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        ErrorReply { code: code.into(), message: message.into() }
    }
}

impl From<pinakin_core::Error> for ErrorReply {
    fn from(e: pinakin_core::Error) -> Self {
        ErrorReply::new(e.code(), e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn requests_have_a_stable_wire_format() {
        let req = Request::Screenshot(ScreenshotArgs {
            region: Some(Rect { x: 1, y: 2, width: 3, height: 4 }),
            format: Some(ImageFormat::Jpeg),
            ..Default::default()
        });
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "cmd": "screenshot",
                "display": null,
                "region": {"x": 1, "y": 2, "width": 3, "height": 4},
                "format": "jpeg",
                "dir": null
            })
        );
        assert_eq!(serde_json::to_value(Request::Status).unwrap(), json!({"cmd": "status"}));
        assert_eq!(
            serde_json::to_value(Request::RecordStart(RecordArgs { fps: Some(60), ..Default::default() }))
                .unwrap(),
            json!({"cmd": "record_start", "display": null, "region": null, "fps": 60, "dir": null})
        );
        assert_eq!(
            serde_json::to_value(Request::RecordStop(StopArgs { id: Some("r".into()) })).unwrap(),
            json!({"cmd": "record_stop", "id": "r"})
        );
    }

    #[test]
    fn listing_and_frames_have_a_stable_wire_format() {
        assert_eq!(serde_json::to_value(Request::ListDisplays).unwrap(), json!({"cmd": "list_displays"}));
        let req: Request =
            serde_json::from_str(r#"{"cmd":"list_captures","kind":"recording","limit":3}"#).unwrap();
        assert_eq!(
            req,
            Request::ListCaptures(ListArgs { limit: Some(3), kind: Some(CaptureKind::Recording) })
        );
        let req: Request =
            serde_json::from_str(r#"{"cmd":"extract_frames","path":"/v/a.mp4","timestamps":[0,1.5]}"#)
                .unwrap();
        assert_eq!(
            req,
            Request::ExtractFrames(FramesArgs {
                path: "/v/a.mp4".into(),
                timestamps: vec![0.0, 1.5],
                max_edge: None
            })
        );
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"extract_frames","path":"/a"}"#).is_err());
    }

    #[test]
    fn record_fields_are_optional() {
        let req: Request = serde_json::from_str(r#"{"cmd":"record_start"}"#).unwrap();
        assert_eq!(req, Request::RecordStart(RecordArgs::default()));
        let req: Request = serde_json::from_str(r#"{"cmd":"record_stop"}"#).unwrap();
        assert_eq!(req, Request::RecordStop(StopArgs::default()));
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"record_start","audio":true}"#).is_err());
    }

    #[test]
    fn screenshot_fields_are_optional() {
        let req: Request = serde_json::from_str(r#"{"cmd":"screenshot"}"#).unwrap();
        assert_eq!(req, Request::Screenshot(ScreenshotArgs::default()));
    }

    #[test]
    fn unknown_fields_and_commands_are_rejected() {
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"screenshot","window":1}"#).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"format_disk"}"#).is_err());
    }

    #[test]
    fn a_request_may_name_its_client() {
        let env = Request::ListDisplays.by(Client::agent("claude-code", "list_displays"));
        let wire = json!({
            "client": {"kind": "agent", "name": "claude-code", "tool": "list_displays"},
            "cmd": "list_displays"
        });
        assert_eq!(serde_json::to_value(&env).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Envelope>(wire).unwrap(), env);

        let env: Envelope =
            serde_json::from_str(r#"{"client":{"kind":"user","name":"cli"},"cmd":"record_start","fps":60}"#)
                .unwrap();
        assert_eq!(env.client, Client::user("cli"));
        assert_eq!(env.request, Request::RecordStart(RecordArgs { fps: Some(60), ..Default::default() }));

        // Without a client, a request counts as the user's.
        let env: Envelope = serde_json::from_str(r#"{"cmd":"set_private_mode","on":true}"#).unwrap();
        assert_eq!(env.client, Client::user("unknown"));
        assert_eq!(env.request, Request::SetPrivateMode(PrivateArgs { on: Some(true) }));
        assert_eq!(env.request.cmd(), "set_private_mode");

        // Fields stay strict inside the envelope.
        for bad in [
            r#"{"cmd":"record_start","audio":true}"#,
            r#"{"client":{"kind":"robot","name":"x"},"cmd":"status"}"#,
            r#"{"client":{"kind":"user","name":"x","pid":1},"cmd":"status"}"#,
            r#"{"cmd":"extract_frames","path":"/a"}"#,
        ] {
            assert!(serde_json::from_str::<Envelope>(bad).is_err(), "{bad}");
        }
        let frames: Envelope =
            serde_json::from_str(r#"{"cmd":"extract_frames","path":"/v/a.mp4","timestamps":[0,1.5]}"#)
                .unwrap();
        assert!(matches!(frames.request, Request::ExtractFrames(f) if f.timestamps == [0.0, 1.5]));
    }

    #[test]
    fn targets_are_described_for_people() {
        let r = Rect { x: 1, y: 2, width: 3, height: 4 };
        assert_eq!(describe_target(Some("eDP-1"), None, false), "display eDP-1");
        assert_eq!(describe_target(None, Some(&r), true), "region 1,2 3x4");
        assert_eq!(describe_target(None, None, false), "all displays");
        assert_eq!(describe_target(None, None, true), "a display chosen in the dialog");
    }

    #[test]
    fn responses_round_trip() {
        let ok = Response::Ok(Reply::Status(Status {
            version: "0.1.0".into(),
            pid: 7,
            uptime_secs: 3,
            captures_pending: 0,
            recordings: vec![ActiveRecording {
                id: "pinakin-x".into(),
                path: "/v/pinakin-x.mp4".into(),
                fps: 30,
                elapsed_secs: 1.5,
            }],
            private_mode: true,
            active: vec![Activity {
                kind: ActivityKind::Recording,
                client: Client::agent("claude-code", "record_start"),
                target: "display A".into(),
            }],
        }));
        let private = Response::Ok(Reply::PrivateMode(PrivateState { on: true, stopped: None }));
        let err = Response::Error(ErrorReply::new("portal_timeout", "slow"));
        for r in [ok, private, err] {
            let text = serde_json::to_string(&r).unwrap();
            assert_eq!(serde_json::from_str::<Response>(&text).unwrap(), r);
        }
        assert_eq!(
            serde_json::to_value(Response::Error(ErrorReply::new("a", "b"))).unwrap(),
            json!({"error": {"code": "a", "message": "b"}})
        );
    }

    #[test]
    fn core_errors_keep_their_code() {
        let reply = ErrorReply::from(pinakin_core::Error::PortalTimeout(30));
        assert_eq!(reply.code, "portal_timeout");
        assert!(reply.message.contains("30"));
    }
}
