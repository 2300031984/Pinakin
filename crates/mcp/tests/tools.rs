//! MCP tool calls end to end (section 8): an MCP client, the Pinakin MCP
//! server, and a daemon in this process with a mock portal on a private bus.

// The mock portal runs on a private D-Bus: Linux only (D113).
#![cfg(target_os = "linux")]

#[path = "../../daemon/tests/support/mod.rs"]
mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use pinakin_core::{Display, Rect};
use pinakin_daemon::recording::VideoSource;
use pinakin_daemon::server::{self, Options, Started};
use pinakin_mcp::{Launcher, Pinakin};
use rmcp::model::{CallToolRequestParams, CallToolResult, ContentBlock};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use support::{Answer, Cast, MockNotifications, MockPortal, PrivateBus, Reply as Portal};
use tokio::sync::oneshot;

struct Harness {
    client: RunningService<RoleClient, ()>,
    shots: PathBuf,
    videos: PathBuf,
    audit: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    daemon: Option<tokio::task::JoinHandle<()>>,
    _portal: MockPortal,
    bus: PrivateBus,
    _tmp: tempfile::TempDir,
}

/// No approval prompts and no scope rule, for testing the tools themselves.
const OPEN: &str = "agent_approval = \"never\"\nagent_full_display = true";

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect { x, y, width, height }
}

/// Two 100x100 logical monitors side by side, at scale 2.
fn two_displays() -> Vec<Display> {
    vec![
        Display { name: "A".into(), logical: rect(0, 0, 100, 100), scale: 2.0 },
        Display { name: "B".into(), logical: rect(100, 0, 100, 100), scale: 2.0 },
    ]
}

fn no_launch() -> Launcher {
    Arc::new(|| Err(std::io::Error::other("tests never start a daemon")))
}

async fn connect(server: Pinakin) -> RunningService<RoleClient, ()> {
    let (server_io, client_io) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        let running = server.serve(server_io).await.expect("server starts");
        let _ = running.waiting().await;
    });
    ().serve(client_io).await.expect("client connects")
}

impl Harness {
    async fn start() -> Harness {
        Self::start_with(OPEN).await
    }

    /// A harness whose config has `privacy` as its `[privacy]` section.
    async fn start_with(privacy: &str) -> Harness {
        let bus = PrivateBus::start();
        let tmp = tempfile::tempdir().unwrap();
        // A 2x shot of the 200x100 logical desktop; the cast shares monitor A.
        let portal = MockPortal::start_full(
            &bus,
            Portal::Success { width: 400, height: 200 },
            Cast::monitor(0, 0, 100, 100),
            tmp.path(),
            Duration::from_millis(20),
        )
        .await;
        let shots = tmp.path().join("shots");
        let videos = tmp.path().join("videos");
        let config_path = tmp.path().join("config.toml");
        std::fs::write(
            &config_path,
            format!(
                "[output]\nscreenshot_dir = \"{}\"\nvideo_dir = \"{}\"\n[privacy]\n{privacy}\n",
                shots.display(),
                videos.display()
            ),
        )
        .unwrap();
        let audit = tmp.path().join("audit.jsonl");
        let opts = Options {
            runtime_dir: tmp.path().join("run/pinakin"),
            config_path,
            bus_address: Some(bus.address.clone()),
            portal_timeout: Duration::from_secs(30),
            picker_timeout: Duration::from_secs(30),
            displays: Arc::new(two_displays()),
            video_source: VideoSource::TestPattern { num_buffers: None },
            restore_tokens: None,
            audit_log: Some(audit.clone()),
            approvals: None,
            approval_timeout: Duration::from_secs(30),
            frozen_ttl: std::time::Duration::from_secs(300),
        };
        let Started::Ready(daemon) = server::bind(opts).unwrap() else { panic!("fresh dir") };
        let socket = daemon.socket_path().to_owned();
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(daemon.run(async {
            let _ = stopped.await;
        }));
        let client = connect(Pinakin::new(socket, no_launch())).await;
        Harness {
            client,
            shots,
            videos,
            audit,
            stop: Some(stop),
            daemon: Some(task),
            _portal: portal,
            bus,
            _tmp: tmp,
        }
    }

    async fn call(&self, tool: &str, args: Value) -> CallToolResult {
        let Value::Object(args) = args else { panic!("arguments must be an object") };
        self.client
            .call_tool(CallToolRequestParams::new(tool.to_owned()).with_arguments(args))
            .await
            .unwrap_or_else(|e| panic!("{tool} failed at the protocol level: {e}"))
    }

    async fn stop(mut self) {
        let _ = self.client.cancel().await;
        self.stop.take().unwrap().send(()).unwrap();
        self.daemon.take().unwrap().await.unwrap();
    }
}

fn is_error(r: &CallToolResult) -> bool {
    r.is_error == Some(true)
}

fn texts(r: &CallToolResult) -> Vec<Value> {
    r.content
        .iter()
        .filter_map(ContentBlock::as_text)
        .map(|t| serde_json::from_str(&t.text).expect("text content is JSON"))
        .collect()
}

/// (mime, width, height) of each image.
fn images(r: &CallToolResult) -> Vec<(String, u32, u32)> {
    r.content
        .iter()
        .filter_map(ContentBlock::as_image)
        .map(|i| {
            let bytes = base64::engine::general_purpose::STANDARD.decode(&i.data).unwrap();
            let img = image::load_from_memory(&bytes).unwrap();
            (i.mime_type.clone(), img.width(), img.height())
        })
        .collect()
}

fn error_code(r: &CallToolResult) -> String {
    assert!(is_error(r), "expected an error, got {r:?}");
    texts(r)[0]["error"]["code"].as_str().unwrap().to_owned()
}

fn count(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn all_tools_from_the_plan_are_offered() {
    let h = Harness::start().await;
    let mut names: Vec<String> =
        h.client.list_all_tools().await.unwrap().into_iter().map(|t| t.name.into_owned()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "extract_frames",
            "latest_screenshots",
            "list_captures",
            "list_displays",
            "record_start",
            "record_status",
            "record_stop",
            "screenshot",
        ]
    );
    let info = h.client.peer_info().unwrap();
    assert_eq!(info.server_info.as_ref().unwrap().name, "pinakin");
    assert!(info.instructions.as_deref().unwrap_or_default().contains("list_displays"));
    h.stop().await;
}

/// M4: the agent captures a screenshot and gets the image.
#[tokio::test(flavor = "multi_thread")]
async fn screenshot_returns_the_image_and_its_path() {
    let h = Harness::start().await;

    let r = h.call("screenshot", json!({})).await;

    assert!(!is_error(&r), "{r:?}");
    assert_eq!(images(&r), [("image/png".to_owned(), 400, 200)]);
    let info = &texts(&r)[0];
    let path = PathBuf::from(info["path"].as_str().unwrap());
    assert_eq!(path.parent().unwrap(), h.shots);
    assert_eq!(info["id"], path.file_stem().unwrap().to_str().unwrap());
    assert_eq!((info["width"].as_u64(), info["height"].as_u64()), (Some(400), Some(200)));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn display_and_region_screenshots_are_cropped() {
    let h = Harness::start().await;

    let r = h.call("screenshot", json!({"display": "B"})).await;
    assert_eq!(images(&r), [("image/png".to_owned(), 200, 200)]);

    let r = h.call("screenshot", json!({"region": {"x": 10, "y": 10, "width": 50, "height": 40}})).await;
    assert_eq!(images(&r), [("image/png".to_owned(), 100, 80)]);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn errors_are_structured_with_codes() {
    let h = Harness::start().await;
    let cases = [
        ("screenshot", json!({"display": "HDMI-9"}), "no_display"),
        (
            "screenshot",
            json!({"display": "A", "region": {"x": 0, "y": 0, "width": 5, "height": 5}}),
            "invalid_request",
        ),
        ("screenshot", json!({"region": {"x": 150, "y": 0, "width": 100, "height": 10}}), "invalid_region"),
        ("record_stop", json!({"id": "nope"}), "not_recording"),
        ("record_start", json!({"fps": 500}), "invalid_request"),
        ("latest_screenshots", json!({"n": 0}), "invalid_request"),
        ("list_captures", json!({"limit": 1000}), "invalid_request"),
        ("extract_frames", json!({"path": "/etc/passwd", "timestamps": [0]}), "path_not_allowed"),
    ];
    for (tool, args, code) in cases {
        let r = h.call(tool, args.clone()).await;
        assert_eq!(error_code(&r), code, "{tool} {args}");
        let message = texts(&r)[0]["error"]["message"].as_str().unwrap().to_owned();
        assert!(!message.is_empty());
    }
    assert_eq!(count(&h.shots), 0);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn record_then_look_at_frames() {
    let h = Harness::start().await;

    let started = h.call("record_start", json!({"fps": 30})).await;
    assert!(!is_error(&started), "{started:?}");
    let id = texts(&started)[0]["id"].as_str().unwrap().to_owned();

    tokio::time::sleep(Duration::from_millis(500)).await;
    let status = texts(&h.call("record_status", json!({})).await)[0].clone();
    assert_eq!(status["recordings"][0]["id"], id.as_str());

    tokio::time::sleep(Duration::from_millis(1500)).await;
    let saved = h.call("record_stop", json!({"id": id})).await;
    assert!(!is_error(&saved), "{saved:?}");
    let saved = texts(&saved)[0].clone();
    let path = saved["path"].as_str().unwrap().to_owned();
    assert!(Path::new(&path).starts_with(&h.videos));
    assert!(saved["duration_secs"].as_f64().unwrap() > 1.5, "{saved}");
    assert!(saved["size_bytes"].as_u64().unwrap() > 0);

    let frames = h.call("extract_frames", json!({"path": path, "timestamps": [0, 1.0, 1.9]})).await;
    assert!(!is_error(&frames), "{frames:?}");
    // The mock shares a 100x100 monitor; the test pattern is that size.
    assert_eq!(images(&frames), vec![("image/png".to_owned(), 100, 100); 3]);
    let stamps: Vec<_> = texts(&frames).iter().map(|t| t["timestamp_secs"].as_f64().unwrap()).collect();
    assert_eq!(stamps, [0.0, 1.0, 1.9]);

    let r = h.call("extract_frames", json!({"path": path, "timestamps": [60]})).await;
    assert_eq!(error_code(&r), "invalid_timestamp");

    let listed = texts(&h.call("list_captures", json!({"kind": "recording"})).await)[0].clone();
    assert_eq!(listed["captures"][0]["id"], id.as_str());
    assert_eq!(listed["captures"][0]["kind"], "recording");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn latest_screenshots_are_newest_first() {
    let h = Harness::start().await;
    let mut ids = Vec::new();
    for region in [
        json!({"x": 0, "y": 0, "width": 10, "height": 10}),
        json!({"x": 0, "y": 0, "width": 20, "height": 10}),
    ] {
        let r = h.call("screenshot", json!({"region": region})).await;
        ids.push(texts(&r)[0]["id"].as_str().unwrap().to_owned());
        // Distinct modification times.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let r = h.call("latest_screenshots", json!({"n": 5})).await;
    assert!(!is_error(&r), "{r:?}");
    let listed: Vec<_> = texts(&r).iter().map(|t| t["id"].as_str().unwrap().to_owned()).collect();
    assert_eq!(listed, [ids[1].clone(), ids[0].clone()]);
    assert_eq!(images(&r), [("image/png".to_owned(), 40, 20), ("image/png".to_owned(), 20, 20)]);

    let one = h.call("latest_screenshots", json!({"n": 1})).await;
    assert_eq!(images(&one).len(), 1);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn list_displays_is_flat() {
    let h = Harness::start().await;
    let r = texts(&h.call("list_displays", json!({})).await)[0].clone();
    assert_eq!(
        r,
        json!({"displays": [
            {"name": "A", "x": 0, "y": 0, "width": 100, "height": 100, "scale": 2.0},
            {"name": "B", "x": 100, "y": 0, "width": 100, "height": 100, "scale": 2.0},
        ]})
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unreachable_daemon_is_a_structured_error() {
    let tmp = tempfile::tempdir().unwrap();
    let client = connect(Pinakin::new(tmp.path().join("missing.sock"), no_launch())).await;
    let r = client.call_tool(CallToolRequestParams::new("list_displays")).await.unwrap();
    assert_eq!(error_code(&r), "daemon_unavailable");
    let _ = client.cancel().await;
}

/// The name the test client gives in the MCP handshake.
fn client_name() -> String {
    rmcp::model::ClientConfig::default().client_info.name
}

/// R4: agents must pass a display or region by default.
#[tokio::test(flavor = "multi_thread")]
async fn bare_captures_are_refused_by_default() {
    let h = Harness::start_with("agent_approval = \"never\"").await;

    for tool in ["screenshot", "record_start"] {
        let r = h.call(tool, json!({})).await;
        assert_eq!(error_code(&r), "scope_denied", "{tool}");
        assert!(texts(&r)[0]["error"]["message"].as_str().unwrap().contains("list_displays"));
    }
    let r = h.call("screenshot", json!({"display": "B"})).await;
    assert_eq!(images(&r), [("image/png".to_owned(), 200, 200)]);
    h.stop().await;
}

/// 5.3: in private mode every tool returns a clear error, not an empty result.
#[tokio::test(flavor = "multi_thread")]
async fn private_mode_is_a_clear_error_for_every_tool() {
    let h = Harness::start_with("private_mode = true\nagent_approval = \"never\"").await;
    let calls = [
        ("screenshot", json!({"display": "A"})),
        ("record_start", json!({"display": "A"})),
        ("record_status", json!({})),
        ("latest_screenshots", json!({})),
        ("list_displays", json!({})),
        ("list_captures", json!({})),
    ];
    for (tool, args) in calls {
        let r = h.call(tool, args).await;
        assert_eq!(error_code(&r), "private_mode", "{tool}");
    }
    assert_eq!(count(&h.shots), 0);
    h.stop().await;
}

/// The approval prompt and the audit log name the agent by its MCP client name.
#[tokio::test(flavor = "multi_thread")]
async fn the_agent_is_named_in_prompts_and_the_audit_log() {
    let h = Harness::start_with("agent_approval = \"ask-once\"").await;
    let notes = MockNotifications::start(&h.bus, Answer::Allow).await;

    let r = h.call("screenshot", json!({"display": "A"})).await;
    assert!(!is_error(&r), "{r:?}");
    let r = h.call("list_displays", json!({})).await;
    assert!(!is_error(&r), "{r:?}");

    let name = client_name();
    let shown = notes.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].0, format!("Allow {name} to see your screen?"));

    let log = pinakin_daemon::audit::read(&h.audit).unwrap();
    let rows: Vec<_> = log.iter().map(|e| (e.client.clone(), e.tool.clone())).collect();
    assert_eq!(rows, [(name.clone(), "screenshot".to_owned()), (name, "list_displays".to_owned())]);
    assert!(log.iter().all(|e| e.kind == pinakin_daemon::protocol::ClientKind::Agent));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_approval_reaches_the_agent() {
    let h = Harness::start_with("agent_approval = \"always\"").await;
    let _notes = MockNotifications::start(&h.bus, Answer::Deny).await;

    let r = h.call("screenshot", json!({"display": "A"})).await;

    assert_eq!(error_code(&r), "consent_denied");
    assert_eq!(count(&h.shots), 0);
    h.stop().await;
}
