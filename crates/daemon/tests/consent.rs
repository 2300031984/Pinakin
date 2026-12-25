//! M5: private mode, agent scope, agent approval, the indicator and the
//! audit log, against a daemon with a mock portal and a mock notification
//! server on a private bus.

// The mock portal runs on a private D-Bus: Linux only (D113).
#![cfg(target_os = "linux")]

mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pinakin_core::{Display, Rect};
use pinakin_daemon::audit::{self, Outcome};
use pinakin_daemon::client;
use pinakin_daemon::protocol::{
    ActivityKind, Client, ClientKind, FramesArgs, ListArgs, PrivateArgs, PrivateState, RecordArgs, Reply,
    Request, Response, ScreenshotArgs, Status, StopArgs,
};
use pinakin_daemon::recording::VideoSource;
use pinakin_daemon::server::{self, Options, Started};
use support::{Answer, Cast, MockNotifications, MockPortal, PrivateBus, Reply as Portal};
use tokio::sync::oneshot;

const FULL: Portal = Portal::Success { width: 400, height: 200 };

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect { x, y, width, height }
}

/// A daemon whose config has `privacy` as its `[privacy]` section.
struct Env {
    socket: PathBuf,
    shots: PathBuf,
    videos: PathBuf,
    audit: PathBuf,
    approvals: PathBuf,
    portal: MockPortal,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
    bus: PrivateBus,
    _tmp: tempfile::TempDir,
}

impl Env {
    async fn start(privacy: &str) -> Env {
        Self::start_full(privacy, Duration::from_millis(20), Duration::from_secs(30)).await
    }

    async fn start_full(privacy: &str, portal_delay: Duration, approval_timeout: Duration) -> Env {
        let bus = PrivateBus::start();
        let tmp = tempfile::tempdir().unwrap();
        let portal =
            MockPortal::start_full(&bus, FULL, Cast::monitor(0, 0, 100, 100), tmp.path(), portal_delay).await;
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
        let audit = tmp.path().join("state/audit.jsonl");
        let approvals = tmp.path().join("state/approvals.json");
        let opts = Options {
            runtime_dir: tmp.path().join("run/pinakin"),
            config_path,
            bus_address: Some(bus.address.clone()),
            portal_timeout: Duration::from_secs(30),
            picker_timeout: Duration::from_secs(30),
            displays: Arc::new(vec![
                Display { name: "A".into(), logical: rect(0, 0, 100, 100), scale: 2.0 },
                Display { name: "B".into(), logical: rect(100, 0, 100, 100), scale: 2.0 },
            ]),
            video_source: VideoSource::TestPattern { num_buffers: None },
            restore_tokens: None,
            audit_log: Some(audit.clone()),
            approvals: Some(approvals.clone()),
            approval_timeout,
            frozen_ttl: std::time::Duration::from_secs(300),
        };
        let Started::Ready(daemon) = server::bind(opts).unwrap() else { panic!("fresh dir") };
        let socket = daemon.socket_path().to_owned();
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(daemon.run(async {
            let _ = stopped.await;
        }));
        Env {
            socket,
            shots,
            videos,
            audit,
            approvals,
            portal,
            stop: Some(stop),
            task: Some(task),
            bus,
            _tmp: tmp,
        }
    }

    async fn send(&self, client: Client, request: Request) -> Result<Reply, String> {
        match client::call(&self.socket, &request.by(client)).await.unwrap() {
            Response::Ok(reply) => Ok(reply),
            Response::Error(e) => Err(e.code),
        }
    }

    async fn user(&self, request: Request) -> Result<Reply, String> {
        self.send(Client::user("cli"), request).await
    }

    async fn agent(&self, name: &str, request: Request) -> Result<Reply, String> {
        let tool = match &request {
            Request::ListCaptures(_) => "latest_screenshots".to_owned(),
            Request::Status => "record_status".to_owned(),
            other => other.cmd().to_owned(),
        };
        self.send(Client::agent(name, tool), request).await
    }

    async fn set_private(&self, on: Option<bool>) -> PrivateState {
        match self.user(Request::SetPrivateMode(PrivateArgs { on })).await {
            Ok(Reply::PrivateMode(p)) => p,
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn status(&self) -> Status {
        match self.user(Request::Status).await {
            Ok(Reply::Status(s)) => s,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn audit_log(&self) -> Vec<audit::Entry> {
        audit::read(&self.audit).unwrap()
    }

    async fn stop(mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        self.task.take().unwrap().await.unwrap();
    }
}

fn shot_of(display: &str) -> Request {
    Request::Screenshot(ScreenshotArgs { display: Some(display.into()), ..Default::default() })
}

fn record_of(display: &str) -> Request {
    Request::RecordStart(RecordArgs { display: Some(display.into()), ..Default::default() })
}

fn files_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
}

/// M5 exit criterion: with private mode on, no client can capture.
#[tokio::test(flavor = "multi_thread")]
async fn private_mode_blocks_every_client() {
    let env = Env::start("agent_approval = \"never\"").await;
    assert!(!env.status().await.private_mode);

    assert!(env.set_private(Some(true)).await.on);
    assert!(env.status().await.private_mode);

    let user = Client::user("cli");
    let keybind = Client::user("unknown");
    for client in [user.clone(), keybind] {
        let shot = env.send(client.clone(), Request::Screenshot(Default::default())).await;
        assert_eq!(shot.unwrap_err(), "private_mode");
        let rec = env.send(client, record_of("A")).await;
        assert_eq!(rec.unwrap_err(), "private_mode");
    }
    // Agents get the error for every tool, not an empty result (5.3).
    for request in [
        shot_of("A"),
        record_of("A"),
        Request::ListDisplays,
        Request::ListCaptures(ListArgs::default()),
        Request::Status,
    ] {
        assert_eq!(env.agent("claude-code", request).await.unwrap_err(), "private_mode");
    }
    // The user can still look around.
    assert!(matches!(env.user(Request::ListDisplays).await, Ok(Reply::Displays(_))));
    assert!(env.portal.calls().is_empty(), "the portal was never asked");
    assert!(env.portal.cast_calls().is_empty());
    assert_eq!(files_in(&env.shots) + files_in(&env.videos), 0);

    // Toggling turns it off again.
    assert!(!env.set_private(None).await.on);
    assert!(env.user(shot_of("A")).await.is_ok());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn private_mode_stops_a_running_recording() {
    let env = Env::start("").await;
    let Ok(Reply::RecordingStarted(started)) = env.user(record_of("A")).await else { panic!() };
    tokio::time::sleep(Duration::from_millis(600)).await;

    let state = env.set_private(Some(true)).await;

    let saved = state.stopped.expect("the recording was stopped");
    assert_eq!(saved.id, started.id);
    assert!(saved.path.exists() && saved.size_bytes > 0);
    assert!(env.status().await.recordings.is_empty());
    assert_eq!(env.set_private(Some(true)).await.stopped, None, "nothing left to stop");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn private_mode_that_starts_mid_capture_discards_it() {
    // The portal takes 400 ms; private mode comes on meanwhile.
    let env = Env::start_full("", Duration::from_millis(400), Duration::from_secs(30)).await;
    let shot = env.user(shot_of("A"));
    let switch = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        env.set_private(Some(true)).await
    };
    let (shot, _) = tokio::join!(shot, switch);

    assert_eq!(shot.unwrap_err(), "private_mode");
    assert_eq!(files_in(&env.shots), 0, "the capture was deleted");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn private_mode_default_comes_from_the_config() {
    let env = Env::start("private_mode = true").await;
    assert!(env.status().await.private_mode);
    assert_eq!(env.user(shot_of("A")).await.unwrap_err(), "private_mode");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_cannot_switch_private_mode() {
    let env = Env::start("").await;
    for on in [Some(true), Some(false), None] {
        let r = env.agent("claude-code", Request::SetPrivateMode(PrivateArgs { on })).await;
        assert_eq!(r.unwrap_err(), "agent_not_allowed");
    }
    assert!(!env.status().await.private_mode);
    env.stop().await;
}

/// R4: agents must pass a display or region unless the user allows more.
#[tokio::test(flavor = "multi_thread")]
async fn agents_must_pass_a_display_or_region() {
    let env = Env::start("agent_approval = \"never\"").await;
    let bare_shot = Request::Screenshot(Default::default());
    let bare_record = Request::RecordStart(Default::default());

    assert_eq!(env.agent("claude-code", bare_shot.clone()).await.unwrap_err(), "scope_denied");
    assert_eq!(env.agent("claude-code", bare_record).await.unwrap_err(), "scope_denied");
    assert!(env.portal.calls().is_empty());

    assert!(env.agent("claude-code", shot_of("B")).await.is_ok());
    let region =
        Request::Screenshot(ScreenshotArgs { region: Some(rect(10, 10, 20, 20)), ..Default::default() });
    assert!(env.agent("claude-code", region).await.is_ok());
    // The user's own captures have no scope rule.
    assert!(env.user(bare_shot.clone()).await.is_ok());
    env.stop().await;

    let env = Env::start("agent_approval = \"never\"\nagent_full_display = true").await;
    let Ok(Reply::Screenshot(c)) = env.agent("claude-code", bare_shot).await else { panic!() };
    assert_eq!((c.width, c.height), (400, 200));
    env.stop().await;
}

/// R3: ask once per client, on its first capture.
#[tokio::test(flavor = "multi_thread")]
async fn ask_once_asks_each_client_once() {
    let env = Env::start("agent_approval = \"ask-once\"").await;
    let notes = MockNotifications::start(&env.bus, Answer::Allow).await;

    assert!(env.agent("claude-code", shot_of("A")).await.is_ok());
    assert!(env.agent("claude-code", shot_of("B")).await.is_ok());
    assert!(env.agent("claude-code", Request::ListCaptures(ListArgs::default())).await.is_ok());

    let shown = notes.shown();
    assert_eq!(shown.len(), 1, "{shown:?}");
    let (summary, body, actions) = &shown[0];
    assert_eq!(summary, "Allow claude-code to see your screen?");
    assert!(body.contains("take a screenshot of display A"), "{body}");
    assert_eq!(actions, &["allow", "Allow", "deny", "Deny"]);
    assert!(std::fs::read_to_string(&env.approvals).unwrap().contains("claude-code"));

    // Another agent is asked for itself; tools without pixels never ask.
    assert!(env.agent("codex", Request::ListDisplays).await.is_ok());
    assert_eq!(notes.shown().len(), 1);
    assert!(env.agent("codex", shot_of("A")).await.is_ok());
    assert_eq!(notes.shown().len(), 2);
    // The user is never asked about their own captures.
    assert!(env.user(shot_of("A")).await.is_ok());
    assert_eq!(notes.shown().len(), 2);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_requests_from_a_new_agent_ask_once() {
    let env = Env::start("").await;
    let notes = MockNotifications::start(&env.bus, Answer::Allow).await;

    let (a, b, c) = tokio::join!(
        env.agent("claude-code", shot_of("A")),
        env.agent("claude-code", shot_of("B")),
        env.agent("claude-code", Request::ListCaptures(ListArgs::default())),
    );

    for r in [&a, &b, &c] {
        assert!(r.is_ok(), "{r:?}");
    }
    assert_eq!(notes.shown().len(), 1);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn denied_or_dismissed_prompts_refuse_and_ask_again() {
    let env = Env::start("").await;
    let notes = MockNotifications::start(&env.bus, Answer::Deny).await;

    assert_eq!(env.agent("claude-code", shot_of("A")).await.unwrap_err(), "consent_denied");
    notes.set_answer(Answer::Dismiss);
    assert_eq!(env.agent("claude-code", shot_of("A")).await.unwrap_err(), "consent_denied");
    let frames = Request::ExtractFrames(FramesArgs {
        path: env.videos.join("x.mp4"),
        timestamps: vec![0.0],
        max_edge: None,
    });
    assert_eq!(env.agent("claude-code", frames).await.unwrap_err(), "consent_denied");

    assert_eq!(notes.shown().len(), 3, "a refusal is not remembered");
    assert!(env.portal.calls().is_empty());
    assert_eq!(files_in(&env.shots), 0);
    assert!(!env.approvals.exists());

    notes.set_answer(Answer::Allow);
    assert!(env.agent("claude-code", shot_of("A")).await.is_ok());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn allow_counts_even_if_the_server_closes_first() {
    let env = Env::start("agent_approval = \"always\"").await;
    let _notes = MockNotifications::start(&env.bus, Answer::AllowClosingFirst).await;
    for _ in 0..3 {
        assert!(env.agent("claude-code", shot_of("A")).await.is_ok());
    }
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn always_asks_every_time_and_never_does_not_ask() {
    let env = Env::start("agent_approval = \"always\"").await;
    let notes = MockNotifications::start(&env.bus, Answer::Allow).await;
    for _ in 0..3 {
        assert!(env.agent("claude-code", shot_of("A")).await.is_ok());
    }
    assert_eq!(notes.shown().len(), 3);
    assert!(notes.shown()[0].1.ends_with("wants to take a screenshot of display A."));
    env.stop().await;

    let env = Env::start("agent_approval = \"never\"").await;
    let notes = MockNotifications::start(&env.bus, Answer::Deny).await;
    assert!(env.agent("claude-code", shot_of("A")).await.is_ok());
    assert!(notes.shown().is_empty());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unanswered_prompts_time_out_and_close() {
    let env = Env::start_full("", Duration::from_millis(20), Duration::from_millis(300)).await;
    let notes = MockNotifications::start(&env.bus, Answer::Ignore).await;

    let started = Instant::now();
    assert_eq!(env.agent("claude-code", shot_of("A")).await.unwrap_err(), "approval_timeout");

    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(notes.closed(), [1], "the prompt was taken down");
    assert!(env.portal.calls().is_empty());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_way_to_ask_is_a_clear_error() {
    // No notification server on the bus at all.
    let env = Env::start("").await;
    assert_eq!(env.agent("claude-code", shot_of("A")).await.unwrap_err(), "approval_unavailable");

    // A server without buttons.
    let _notes = MockNotifications::without_actions(&env.bus).await;
    assert_eq!(env.agent("claude-code", shot_of("A")).await.unwrap_err(), "approval_unavailable");
    assert!(env.portal.calls().is_empty());
    env.stop().await;
}

/// 5.4: the indicator says what is captured and for whom.
#[tokio::test(flavor = "multi_thread")]
async fn status_shows_what_is_captured_and_by_whom() {
    let env =
        Env::start_full("agent_approval = \"never\"", Duration::from_millis(400), Duration::from_secs(30))
            .await;
    assert!(env.status().await.active.is_empty());

    let shot = env.agent("claude-code", shot_of("B"));
    let watch = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        env.status().await
    };
    let (shot, during) = tokio::join!(shot, watch);
    assert!(shot.is_ok());
    assert_eq!(during.active.len(), 1, "{:?}", during.active);
    assert_eq!(during.active[0].kind, ActivityKind::Screenshot);
    assert_eq!(during.active[0].client, Client::agent("claude-code", "screenshot"));
    assert_eq!(during.active[0].target, "display B");
    assert!(env.status().await.active.is_empty());

    let region =
        Request::RecordStart(RecordArgs { region: Some(rect(10, 20, 40, 50)), ..Default::default() });
    let Ok(Reply::RecordingStarted(_)) = env.agent("codex", region).await else { panic!() };
    let active = env.status().await.active;
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].kind, ActivityKind::Recording);
    assert_eq!(active[0].client.name, "codex");
    assert_eq!(active[0].target, "region 10,20 40x50");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let stop = Request::RecordStop(StopArgs::default());
    let stopped = env.agent("codex", stop).await;
    assert!(stopped.is_ok(), "{stopped:?}");
    assert!(env.status().await.active.is_empty());
    env.stop().await;
}

/// M5 exit criterion: the audit log records every call.
#[tokio::test(flavor = "multi_thread")]
async fn the_audit_log_records_every_call() {
    let env = Env::start("agent_approval = \"never\"").await;

    assert!(env.agent("claude-code", shot_of("A")).await.is_ok());
    assert!(env.agent("claude-code", Request::ListDisplays).await.is_ok());
    assert!(env.agent("claude-code", Request::Status).await.is_ok());
    let bare = Request::Screenshot(Default::default());
    assert!(env.agent("claude-code", bare).await.is_err());
    assert!(env.user(shot_of("B")).await.is_ok());
    env.status().await; // the user's polling is not logged
    env.set_private(Some(true)).await;
    assert!(env.agent("codex", Request::ListCaptures(ListArgs::default())).await.is_err());

    let log = env.audit_log();
    let rows: Vec<_> = log
        .iter()
        .map(|e| {
            let result = match &e.result {
                Outcome::Ok(_) => "ok".to_owned(),
                Outcome::Error(err) => err.code.clone(),
            };
            (e.kind, e.client.as_str(), e.tool.as_str(), result)
        })
        .collect();
    use ClientKind::{Agent, User};
    assert_eq!(
        rows,
        [
            (Agent, "claude-code", "screenshot", "ok".to_owned()),
            (Agent, "claude-code", "list_displays", "ok".to_owned()),
            (Agent, "claude-code", "record_status", "ok".to_owned()),
            (Agent, "claude-code", "screenshot", "scope_denied".to_owned()),
            (User, "cli", "screenshot", "ok".to_owned()),
            (User, "cli", "set_private_mode", "ok".to_owned()),
            (Agent, "codex", "latest_screenshots", "private_mode".to_owned()),
        ]
    );
    assert_eq!(log[0].args, serde_json::json!({"display": "A"}));
    let Outcome::Ok(result) = &log[0].result else { panic!() };
    let path = result["path"].as_str().unwrap();
    assert!(Path::new(path).starts_with(&env.shots), "{path}");
    assert!(log.iter().all(|e| !e.time.is_empty()));
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn frames_are_audited_without_pixels() {
    let env = Env::start("agent_approval = \"never\"").await;
    let Ok(Reply::RecordingStarted(_)) = env.agent("claude-code", record_of("A")).await else { panic!() };
    tokio::time::sleep(Duration::from_millis(800)).await;
    let Ok(Reply::RecordingSaved(saved)) =
        env.agent("claude-code", Request::RecordStop(StopArgs::default())).await
    else {
        panic!()
    };
    let frames = Request::ExtractFrames(FramesArgs {
        path: saved.path.clone(),
        timestamps: vec![0.0, 0.3],
        max_edge: None,
    });
    let Ok(Reply::Frames(f)) = env.agent("claude-code", frames).await else { panic!() };
    assert_eq!(f.frames.len(), 2);

    let text = std::fs::read_to_string(&env.audit).unwrap();
    assert!(!text.contains(&f.frames[0].png_base64[..64]), "pixels leaked into the audit log");
    let last = env.audit_log().pop().unwrap();
    assert_eq!(last.tool, "extract_frames");
    assert_eq!(last.result, Outcome::Ok(serde_json::json!({"frames": 2})));
    env.stop().await;
}
