//! End-to-end: `pinakin toggle`, `pinakin private` and `pinakin status`
//! against a daemon that runs in this test, with a mock ScreenCast portal and
//! a test-pattern source.

// The mock portal runs on a private D-Bus: Linux only (D113).
#![cfg(target_os = "linux")]

#[path = "../../daemon/tests/support/mod.rs"]
mod support;

use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;

use pinakin_daemon::recording::VideoSource;
use pinakin_daemon::server::{self, Options, Started};
use support::{Cast, MockPortal, PrivateBus};
use tokio::sync::oneshot;

struct Env {
    tmp: tempfile::TempDir,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Env {
    /// Starts a daemon in-process on this environment's socket, so the
    /// binary finds it running and never spawns its own.
    async fn start(bus: &PrivateBus) -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let opts = Options {
            runtime_dir: tmp.path().join("run/pinakin"),
            config_path: tmp.path().join("config/pinakin/config.toml"),
            bus_address: Some(bus.address.clone()),
            portal_timeout: Duration::from_secs(30),
            picker_timeout: Duration::from_secs(30),
            displays: Arc::new(Vec::new()),
            video_source: VideoSource::TestPattern { num_buffers: None },
            restore_tokens: None,
            audit_log: None,
            approvals: None,
            approval_timeout: Duration::from_secs(30),
            frozen_ttl: std::time::Duration::from_secs(300),
        };
        let Started::Ready(daemon) = server::bind(opts).unwrap() else {
            panic!("fresh runtime dir");
        };
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(daemon.run(async {
            let _ = stopped.await;
        }));
        Env { tmp, stop: Some(stop), task: Some(task) }
    }

    fn videos(&self) -> PathBuf {
        self.tmp.path().join("videos")
    }

    async fn run(&self, args: &[&str]) -> Output {
        tokio::process::Command::new(env!("CARGO_BIN_EXE_pinakin"))
            .args(args)
            .current_dir(self.tmp.path())
            .env("XDG_RUNTIME_DIR", self.tmp.path().join("run"))
            .env("XDG_CONFIG_HOME", self.tmp.path().join("config"))
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("RUST_LOG")
            .output()
            .await
            .unwrap()
    }

    async fn toggle(&self, extra: &[&str]) -> Output {
        let videos = self.videos();
        let mut args = vec!["toggle", "--dir", videos.to_str().unwrap()];
        args.extend_from_slice(extra);
        self.run(&args).await
    }

    async fn stop(mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        self.task.take().unwrap().await.unwrap();
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn is_h264_mp4(path: &Path) -> bool {
    let out = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=codec_name"])
        .args(["-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe must be installed to run recording tests (R15)");
    out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "h264"
}

#[tokio::test(flavor = "multi_thread")]
async fn toggle_starts_then_stops_a_recording() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let _portal = MockPortal::with_cast(&bus, Cast::monitor(0, 0, 320, 200), portal_dir.path()).await;
    let env = Env::start(&bus).await;

    let out = env.toggle(&["--fps", "24"]).await;
    assert!(out.status.success(), "start failed: {}", stderr(&out));
    let text = stdout(&out);
    let path = text
        .strip_prefix("recording started: ")
        .and_then(|rest| rest.strip_suffix('\n'))
        .unwrap_or_else(|| panic!("unexpected output {text:?}"));
    let path = PathBuf::from(path);
    assert_eq!(path.parent().unwrap(), env.videos());

    let status = env.run(&["status"]).await;
    assert!(status.status.success());
    let status = stdout(&status);
    assert!(status.contains(&format!("recording: {}", path.display())), "{status}");
    assert!(status.contains("24 fps"), "{status}");

    tokio::time::sleep(Duration::from_secs(1)).await;
    let out = env.toggle(&[]).await;
    assert!(out.status.success(), "stop failed: {}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.starts_with(&format!("recording saved: {} (", path.display())),
        "unexpected output {text:?}"
    );
    assert!(is_h264_mp4(&path));

    let status = stdout(&env.run(&["status"]).await);
    assert!(status.contains("recording: none"), "{status}");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn toggle_reports_portal_errors_with_their_code() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let _portal = MockPortal::with_cast(&bus, Cast::Code(1), portal_dir.path()).await;
    let env = Env::start(&bus).await;

    let out = env.toggle(&[]).await;
    assert!(!out.status.success());
    assert!(stderr(&out).starts_with("pinakin: error [portal_cancelled]: "), "{}", stderr(&out));
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn toggle_rejects_bad_arguments_before_calling_the_daemon() {
    let bus = PrivateBus::start();
    let env = Env::start(&bus).await;
    for args in [
        vec!["--fps", "0"],
        vec!["--fps", "500"],
        vec!["--display", "A", "--region", "0,0,10,10"],
        vec!["--region", "0,0,0,10"],
    ] {
        let out = env.toggle(&args).await;
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
    }
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn private_mode_switches_from_the_cli_and_stops_recording() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let _portal = MockPortal::with_cast(&bus, Cast::monitor(0, 0, 320, 200), portal_dir.path()).await;
    let env = Env::start(&bus).await;

    // A recording is running, and status names who is capturing.
    let out = env.toggle(&[]).await;
    assert!(out.status.success(), "{}", stderr(&out));
    let status = stdout(&env.run(&["status"]).await);
    assert!(status.contains("private mode: off"), "{status}");
    assert!(status.contains("capturing: recording of a display chosen in the dialog for cli"), "{status}");
    tokio::time::sleep(Duration::from_millis(600)).await;

    // Switching private mode on stops and saves it.
    let out = env.run(&["private", "on"]).await;
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.starts_with("private mode: on\nrecording saved: "), "{text:?}");
    let status = stdout(&env.run(&["status"]).await);
    assert!(status.contains("private mode: on") && status.contains("recording: none"), "{status}");

    // Nothing starts while it is on.
    let out = env.toggle(&[]).await;
    assert!(!out.status.success());
    assert!(stderr(&out).starts_with("pinakin: error [private_mode]: "), "{}", stderr(&out));

    // Without an argument it switches.
    assert_eq!(stdout(&env.run(&["private"]).await), "private mode: off\n");
    assert_eq!(stdout(&env.run(&["private", "off"]).await), "private mode: off\n");
    let out = env.run(&["private", "maybe"]).await;
    assert_eq!(out.status.code(), Some(2));
    env.stop().await;
}
