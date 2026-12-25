//! Drag-to-select (D98): the frozen frame, saving an area, cancelling,
//! private mode, the audit log and clean-up, against a daemon with a mock
//! portal on a private bus.

// The mock portal runs on a private D-Bus: Linux only (D113).
#![cfg(target_os = "linux")]

mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use image::GenericImageView;
use pinakin_core::{Area, Capture, Display, Rect};
use pinakin_daemon::audit::{self, Outcome};
use pinakin_daemon::client;
use pinakin_daemon::protocol::{
    Client, Frozen, PrivateArgs, Reply, Request, Response, SelectDiscardArgs, SelectSaveArgs,
};
use pinakin_daemon::recording::VideoSource;
use pinakin_daemon::server::{self, Options, Started};
use support::{MockPortal, PrivateBus, Reply as Portal, mock_pixel};
use tokio::sync::oneshot;

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect { x, y, width, height }
}

fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
    Area { x, y, width, height }
}

/// Two 100x100 logical monitors side by side at scale 2: a 400x200 image.
fn two_at_scale_2() -> (Vec<Display>, Portal) {
    let displays = vec![
        Display { name: "A".into(), logical: rect(0, 0, 100, 100), scale: 2.0 },
        Display { name: "B".into(), logical: rect(100, 0, 100, 100), scale: 2.0 },
    ];
    (displays, Portal::Success { width: 400, height: 200 })
}

/// One 1920x1080 monitor at `scale`.
fn one_at(scale: f64) -> (Vec<Display>, Portal) {
    let (w, h) = ((1920.0 / scale).round() as u32, (1080.0 / scale).round() as u32);
    let displays = vec![Display { name: "eDP-1".into(), logical: rect(0, 0, w, h), scale }];
    (displays, Portal::Success { width: 1920, height: 1080 })
}

struct Env {
    socket: PathBuf,
    runtime_dir: PathBuf,
    shots: PathBuf,
    portal_dir: PathBuf,
    audit: PathBuf,
    portal: MockPortal,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
    _bus: PrivateBus,
    _tmp: tempfile::TempDir,
}

struct Setup {
    layout: (Vec<Display>, Portal),
    ttl: Duration,
    /// Files a crashed daemon left in the frozen folder.
    leftovers: usize,
    /// Makes the screenshot folder a plain file, so saving fails.
    broken_shots: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { layout: two_at_scale_2(), ttl: Duration::from_secs(300), leftovers: 0, broken_shots: false }
    }
}

impl Env {
    async fn start() -> Env {
        Self::with(Setup::default()).await
    }

    async fn with(setup: Setup) -> Env {
        let bus = PrivateBus::start();
        let tmp = tempfile::tempdir().unwrap();
        let portal_dir = tmp.path().join("portal");
        std::fs::create_dir_all(&portal_dir).unwrap();
        let (displays, reply) = setup.layout;
        let portal = MockPortal::start(&bus, reply, &portal_dir).await;
        let shots = tmp.path().join("shots");
        if setup.broken_shots {
            std::fs::write(&shots, b"not a folder").unwrap();
        }
        let config_path = tmp.path().join("config.toml");
        std::fs::write(
            &config_path,
            format!("[output]\nscreenshot_dir = \"{}\"\nscreenshot_format = \"png\"\n", shots.display()),
        )
        .unwrap();
        let runtime_dir = tmp.path().join("run/pinakin");
        let frozen = runtime_dir.join("frozen");
        std::fs::create_dir_all(&frozen).unwrap();
        for n in 0..setup.leftovers {
            std::fs::write(frozen.join(format!("left-{n}.png")), b"old frame").unwrap();
        }
        let audit = tmp.path().join("state/audit.jsonl");
        let opts = Options {
            runtime_dir: runtime_dir.clone(),
            config_path,
            bus_address: Some(bus.address.clone()),
            portal_timeout: Duration::from_secs(30),
            picker_timeout: Duration::from_secs(30),
            displays: Arc::new(displays),
            video_source: VideoSource::TestPattern { num_buffers: None },
            restore_tokens: None,
            audit_log: Some(audit.clone()),
            approvals: None,
            approval_timeout: Duration::from_secs(30),
            frozen_ttl: setup.ttl,
        };
        let Started::Ready(daemon) = server::bind(opts).unwrap() else { panic!("fresh dir") };
        let socket = daemon.socket_path().to_owned();
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(daemon.run(async {
            let _ = stopped.await;
        }));
        Env {
            socket,
            runtime_dir,
            shots,
            portal_dir,
            audit,
            portal,
            stop: Some(stop),
            task: Some(task),
            _bus: bus,
            _tmp: tmp,
        }
    }

    async fn send(&self, client: Client, request: Request) -> Result<Reply, String> {
        match client::call(&self.socket, &request.by(client)).await.unwrap() {
            Response::Ok(reply) => Ok(reply),
            Response::Error(e) => Err(e.code),
        }
    }

    async fn app(&self, request: Request) -> Result<Reply, String> {
        self.send(Client::user("app"), request).await
    }

    async fn freeze(&self) -> Result<Frozen, String> {
        match self.app(Request::SelectFreeze).await? {
            Reply::Frozen(f) => Ok(f),
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn save(&self, id: &str, display: &str, area: Area) -> Result<Capture, String> {
        let args = SelectSaveArgs { id: id.to_owned(), display: display.to_owned(), area };
        match self.app(Request::SelectSave(args)).await? {
            Reply::Screenshot(c) => Ok(c),
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn discard(&self, id: &str) -> bool {
        match self.app(Request::SelectDiscard(SelectDiscardArgs { id: id.to_owned() })).await {
            Ok(Reply::Discarded { removed }) => removed,
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn private(&self, on: bool) {
        self.app(Request::SetPrivateMode(PrivateArgs { on: Some(on) })).await.unwrap();
    }

    fn frozen_files(&self) -> usize {
        count(&self.runtime_dir.join("frozen"))
    }

    fn audit_log(&self) -> Vec<audit::Entry> {
        audit::read(&self.audit).unwrap()
    }

    async fn stop(mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        self.task.take().unwrap().await.unwrap();
    }
}

fn count(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test(flavor = "multi_thread")]
async fn the_frozen_frame_is_private_and_the_portal_copy_is_gone() {
    let env = Env::start().await;
    let frozen = env.freeze().await.unwrap();
    assert!(frozen.path.starts_with(env.runtime_dir.join("frozen")), "{}", frozen.path.display());
    assert_eq!((frozen.width, frozen.height), (400, 200));
    assert_eq!(frozen.displays.len(), 2);
    assert_eq!(mode(&env.runtime_dir.join("frozen")), 0o700);
    assert_eq!(mode(&frozen.path), 0o600);
    assert_eq!(count(&env.portal_dir), 0, "the portal's own copy is removed");
    assert_eq!(count(&env.shots), 0, "freezing saves nothing");
    // The daemon took the shot; the portal saw one non-interactive request.
    assert_eq!(env.portal.calls().len(), 1);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_area_is_cut_from_the_frozen_frame_on_its_display() {
    let env = Env::start().await;
    let frozen = env.freeze().await.unwrap();
    let saved = env.save(&frozen.id, "B", area(10.5, 20.25, 30.0, 40.0)).await.unwrap();
    assert!(saved.path.starts_with(&env.shots));
    let img = image::open(&saved.path).unwrap().to_rgb8();
    // B starts at pixel 200; 10.5 and 20.25 logical are pixels 21 and 41.
    assert_eq!(img.dimensions(), (60, 80));
    assert_eq!(*img.get_pixel(0, 0), mock_pixel(221, 41));
    assert_eq!(*img.get_pixel(59, 79), mock_pixel(280, 120));
    assert_eq!(env.frozen_files(), 0, "saving drops the frame");
    assert_eq!(count(&env.shots), 1);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_crop_is_exact_at_scale_1_25_and_1_5() {
    for (scale, drawn, expected) in [
        // A pointer at physical 126 reports logical 100.8.
        (1.25, area(100.8, 50.4, 200.0, 100.0), (126, 63, 250, 125)),
        // Physical 31 is logical 20.666…
        (1.5, area(31.0 / 1.5, 2.0 / 1.5, 300.0 / 1.5, 151.0 / 1.5), (31, 2, 300, 151)),
    ] {
        let env = Env::with(Setup { layout: one_at(scale), ..Setup::default() }).await;
        let frozen = env.freeze().await.unwrap();
        let saved = env.save(&frozen.id, "eDP-1", drawn).await.unwrap();
        let img = image::open(&saved.path).unwrap();
        let (x, y, w, h) = expected;
        assert_eq!(img.dimensions(), (w, h), "scale {scale}");
        let rgb = img.to_rgb8();
        assert_eq!(*rgb.get_pixel(0, 0), mock_pixel(x, y), "scale {scale}");
        assert_eq!(*rgb.get_pixel(w - 1, h - 1), mock_pixel(x + w - 1, y + h - 1), "scale {scale}");
        env.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_leaves_nothing_on_disk() {
    let env = Env::start().await;
    let frozen = env.freeze().await.unwrap();
    assert!(env.discard(&frozen.id).await);
    assert!(!frozen.path.exists());
    assert_eq!(env.frozen_files(), 0);
    assert_eq!(count(&env.shots), 0);
    assert_eq!(count(&env.portal_dir), 0);
    // Saving after a cancel finds nothing.
    assert_eq!(env.save(&frozen.id, "A", area(0.0, 0.0, 50.0, 50.0)).await.unwrap_err(), "selection_gone");
    assert!(!env.discard(&frozen.id).await);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn private_mode_blocks_a_selection_before_anything_is_captured() {
    let env = Env::start().await;
    env.private(true).await;
    assert_eq!(env.freeze().await.unwrap_err(), "private_mode");
    assert!(env.portal.calls().is_empty(), "the portal was never asked");
    assert_eq!(env.frozen_files(), 0);
    assert_eq!(count(&env.portal_dir), 0);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mixed_or_unknown_scales_refuse_a_selection_before_anything_is_captured() {
    let mixed = vec![
        Display { name: "A".into(), logical: rect(0, 0, 100, 100), scale: 1.0 },
        Display { name: "B".into(), logical: rect(100, 0, 100, 100), scale: 2.0 },
    ];
    let unknown = vec![Display { name: "A".into(), logical: rect(0, 0, 100, 100), scale: 0.0 }];
    for displays in [mixed, unknown] {
        let env = Env::with(Setup {
            layout: (displays, Portal::Success { width: 300, height: 200 }),
            ..Setup::default()
        })
        .await;
        assert_eq!(env.freeze().await.unwrap_err(), "invalid_region");
        assert!(env.portal.calls().is_empty(), "the portal was never asked");
        assert_eq!(env.frozen_files(), 0);
        assert_eq!(count(&env.portal_dir), 0);
        env.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn private_mode_drops_an_open_selection() {
    let env = Env::start().await;
    let frozen = env.freeze().await.unwrap();
    env.private(true).await;
    assert_eq!(env.frozen_files(), 0, "the frame is gone as soon as private mode is on");
    assert_eq!(env.save(&frozen.id, "A", area(0.0, 0.0, 50.0, 50.0)).await.unwrap_err(), "private_mode");
    env.private(false).await;
    assert_eq!(env.save(&frozen.id, "A", area(0.0, 0.0, 50.0, 50.0)).await.unwrap_err(), "selection_gone");
    assert_eq!(count(&env.shots), 0);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_or_a_tiny_drag_saves_nothing() {
    let env = Env::start().await;
    let frozen = env.freeze().await.unwrap();
    for tiny in [area(5.0, 5.0, 0.0, 0.0), area(5.0, 5.0, 3.9, 50.0), area(5.0, 5.0, 50.0, 1.0)] {
        assert_eq!(env.save(&frozen.id, "A", tiny).await.unwrap_err(), "invalid_region", "{tiny:?}");
    }
    assert_eq!(count(&env.shots), 0);
    // The frame stays, so the user can draw again.
    assert_eq!(env.frozen_files(), 1);
    let saved = env.save(&frozen.id, "A", area(5.0, 5.0, 4.0, 4.0)).await.unwrap();
    assert_eq!((saved.width, saved.height), (8, 8));
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_save_drops_the_frame_too() {
    let env = Env::with(Setup { broken_shots: true, ..Setup::default() }).await;
    let frozen = env.freeze().await.unwrap();
    let err = env.save(&frozen.id, "A", area(0.0, 0.0, 50.0, 50.0)).await.unwrap_err();
    assert_eq!(err, "io");
    assert_eq!(env.frozen_files(), 0, "no full-screen image is left after a failed save");
    assert_eq!(count(&env.portal_dir), 0);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forgotten_frame_times_out() {
    let env = Env::with(Setup { ttl: Duration::from_millis(300), ..Setup::default() }).await;
    let frozen = env.freeze().await.unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(env.frozen_files(), 0, "an app that crashed mid-selection leaves nothing for long");
    assert_eq!(env.save(&frozen.id, "A", area(0.0, 0.0, 50.0, 50.0)).await.unwrap_err(), "selection_gone");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_daemon_removes_frames_left_by_a_crash() {
    let env = Env::with(Setup { leftovers: 2, ..Setup::default() }).await;
    assert_eq!(env.frozen_files(), 0);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_daemon_drops_the_frame() {
    let env = Env::start().await;
    let frozen = env.freeze().await.unwrap();
    let path = frozen.path.clone();
    env.stop().await;
    assert!(!path.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_selection_replaces_an_open_one() {
    let env = Env::start().await;
    let first = env.freeze().await.unwrap();
    let second = env.freeze().await.unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(env.frozen_files(), 1);
    assert_eq!(env.save(&first.id, "A", area(0.0, 0.0, 50.0, 50.0)).await.unwrap_err(), "selection_gone");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_cannot_select() {
    let env = Env::start().await;
    let agent = Client::agent("claude-code", "screenshot");
    assert_eq!(env.send(agent, Request::SelectFreeze).await.unwrap_err(), "agent_not_allowed");
    assert!(env.portal.calls().is_empty());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_audit_log_has_the_final_area_and_no_saved_capture_for_a_cancel() {
    let env = Env::start().await;
    let cancelled = env.freeze().await.unwrap();
    env.discard(&cancelled.id).await;
    let kept = env.freeze().await.unwrap();
    let saved = env.save(&kept.id, "B", area(10.0, 20.0, 30.0, 40.0)).await.unwrap();

    let log = env.audit_log();
    let tools: Vec<&str> = log.iter().map(|e| e.tool.as_str()).collect();
    assert_eq!(tools, ["select_freeze", "select_discard", "select_freeze", "select_save"]);
    for entry in &log[..3] {
        let Outcome::Ok(result) = &entry.result else { panic!("{entry:?}") };
        assert!(result.get("path").is_none(), "{} logs no saved file: {result}", entry.tool);
    }
    let Outcome::Ok(discarded) = &log[1].result else { unreachable!() };
    assert_eq!(discarded["saved"], false);

    let save = &log[3];
    assert_eq!(save.args["display"], "B");
    assert_eq!(save.args["area"]["x"], 10.0);
    assert_eq!(save.args["area"]["width"], 30.0);
    let Outcome::Ok(result) = &save.result else { panic!("{save:?}") };
    assert_eq!(result["path"], saved.path.to_str().unwrap());
    assert_eq!((result["width"].as_u64(), result["height"].as_u64()), (Some(60), Some(80)));
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_portal_leaves_nothing() {
    let bus = PrivateBus::start();
    let tmp = tempfile::tempdir().unwrap();
    let _portal = MockPortal::start(&bus, Portal::Code(2), tmp.path()).await;
    let runtime_dir = tmp.path().join("run/pinakin");
    let config_path = tmp.path().join("config.toml");
    std::fs::write(&config_path, "").unwrap();
    let opts = Options {
        runtime_dir: runtime_dir.clone(),
        config_path,
        bus_address: Some(bus.address.clone()),
        portal_timeout: Duration::from_secs(30),
        picker_timeout: Duration::from_secs(30),
        displays: Arc::new(two_at_scale_2().0),
        video_source: VideoSource::TestPattern { num_buffers: None },
        restore_tokens: None,
        audit_log: None,
        approvals: None,
        approval_timeout: Duration::from_secs(30),
        frozen_ttl: Duration::from_secs(300),
    };
    let Started::Ready(daemon) = server::bind(opts).unwrap() else { panic!("fresh dir") };
    let socket = daemon.socket_path().to_owned();
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(daemon.run(async {
        let _ = stopped.await;
    }));
    let reply = client::call(&socket, &Request::SelectFreeze.by(Client::user("app"))).await.unwrap();
    assert!(matches!(reply, Response::Error(_)), "{reply:?}");
    assert_eq!(count(&runtime_dir.join("frozen")), 0);
    stop.send(()).unwrap();
    task.await.unwrap();
}
