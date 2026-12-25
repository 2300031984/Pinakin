//! End-to-end: the `pinakin` binary, the daemon it starts, and a mock
//! Screenshot portal on a private bus.

// The mock portal runs on a private D-Bus: Linux only (D113).
#![cfg(target_os = "linux")]

#[path = "../../daemon/tests/support/mod.rs"]
mod support;

use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, Instant};

use support::{MockPortal, PrivateBus, Reply};

const FULL: Reply = Reply::Success { width: 320, height: 200 };

/// An isolated environment: its own runtime dir (so its own daemon), config
/// dir and bus. Stops the daemon it started on drop.
struct Env {
    tmp: tempfile::TempDir,
    bus_address: String,
}

impl Env {
    fn new(bus: &PrivateBus) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("run")).unwrap();
        Env { tmp, bus_address: bus.address.clone() }
    }

    fn runtime_dir(&self) -> PathBuf {
        self.tmp.path().join("run")
    }

    fn shots(&self) -> PathBuf {
        self.tmp.path().join("shots")
    }

    fn command(&self, args: &[&str]) -> tokio::process::Command {
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_pinakin"));
        cmd.args(args)
            .current_dir(self.tmp.path())
            .env("XDG_RUNTIME_DIR", self.runtime_dir())
            .env("XDG_CONFIG_HOME", self.tmp.path().join("config"))
            .env("DBUS_SESSION_BUS_ADDRESS", &self.bus_address)
            // Keep the daemon off the real compositor.
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("RUST_LOG");
        cmd
    }

    async fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().await.unwrap()
    }

    async fn shot(&self, extra: &[&str]) -> Output {
        let shots = self.shots();
        let mut args = vec!["shot", "--dir", shots.to_str().unwrap()];
        args.extend_from_slice(extra);
        self.run(&args).await
    }

    /// Pid recorded by the daemon holding this environment's lock.
    fn daemon_pid(&self) -> Option<u32> {
        let text = std::fs::read_to_string(self.runtime_dir().join("pinakin/daemon.lock")).ok()?;
        text.trim().parse().ok()
    }

    /// Live `pinakin daemon` processes started for this environment.
    fn daemon_processes(&self) -> Vec<u32> {
        let ours = format!("XDG_RUNTIME_DIR={}", self.runtime_dir().display());
        let mut pids = Vec::new();
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else { continue };
            let Ok(cmdline) = std::fs::read(entry.path().join("cmdline")) else { continue };
            let is_daemon = cmdline.split(|&b| b == 0).nth(1) == Some(b"daemon");
            let Ok(environ) = std::fs::read(entry.path().join("environ")) else { continue };
            let in_env = environ.split(|&b| b == 0).any(|v| v == ours.as_bytes());
            let stat = std::fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
            let zombie = stat.rsplit(')').next().is_some_and(|s| s.trim_start().starts_with('Z'));
            if is_daemon && in_env && !zombie {
                pids.push(pid);
            }
        }
        pids
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        if let Some(pid) = self.daemon_pid() {
            let _ = std::process::Command::new("kill").arg(pid.to_string()).status();
        }
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn files_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn shot_starts_the_daemon_and_prints_path() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let portal = MockPortal::start(&bus, FULL, portal_dir.path()).await;
    let env = Env::new(&bus);

    let before = env.run(&["status"]).await;
    assert!(!before.status.success());
    assert_eq!(stdout(&before), "daemon: not running\n");

    let out = env.shot(&[]).await;

    assert!(out.status.success(), "shot failed: {}", stderr(&out));
    let text = stdout(&out);
    assert_eq!(text.lines().count(), 1, "stdout should be just the path: {text:?}");
    let path = PathBuf::from(text.trim_end());
    assert_eq!(path.parent().unwrap(), env.shots());
    let name = path.file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("pinakin-") && name.ends_with(".png"), "{name}");
    assert_eq!(image::image_dimensions(&path).unwrap(), (320, 200));
    assert_eq!(files_in(portal_dir.path()), 0, "portal copy should be moved");
    assert_eq!(portal.calls(), vec![(String::new(), Some(false))]);

    // The daemon keeps running for the next client.
    let after = env.run(&["status"]).await;
    assert!(after.status.success(), "{}", stderr(&after));
    let pid = env.daemon_pid().unwrap();
    assert!(stdout(&after).starts_with(&format!("daemon: running (pid {pid},")), "{}", stdout(&after));
}

/// M2 exit criterion, end to end: several `pinakin shot` processes at once,
/// with no daemon running, all succeed through one daemon.
#[tokio::test(flavor = "multi_thread")]
async fn concurrent_shots_share_one_daemon() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let portal =
        MockPortal::start_with_delay(&bus, FULL, portal_dir.path(), Duration::from_millis(100)).await;
    let env = Env::new(&bus);

    let (a, b, c) = tokio::join!(env.shot(&[]), env.shot(&[]), env.shot(&["--format", "jpeg"]));

    for out in [&a, &b, &c] {
        assert!(out.status.success(), "shot failed: {}", stderr(out));
    }
    let mut paths = vec![stdout(&a), stdout(&b), stdout(&c)];
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), 3, "each client gets its own file");
    assert_eq!(files_in(&env.shots()), 3);
    assert!(stdout(&c).trim_end().ends_with(".jpg"));
    assert_eq!(portal.max_in_flight(), 1);

    // Extra daemons started by the race exit; exactly one stays.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut daemons = env.daemon_processes();
    while daemons.len() > 1 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
        daemons = env.daemon_processes();
    }
    assert_eq!(daemons, vec![env.daemon_pid().unwrap()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn relative_dir_is_resolved_against_the_callers_cwd() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let _portal = MockPortal::start(&bus, FULL, portal_dir.path()).await;
    let env = Env::new(&bus);

    let out = env.run(&["shot", "--dir", "rel/shots"]).await;

    assert!(out.status.success(), "{}", stderr(&out));
    let path = PathBuf::from(stdout(&out).trim_end());
    assert_eq!(path.parent().unwrap(), env.tmp.path().join("rel/shots"));
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_arguments_fail_before_any_capture() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let portal = MockPortal::start(&bus, FULL, portal_dir.path()).await;
    let env = Env::new(&bus);

    let bad_region = env.run(&["shot", "--region", "1,2,3"]).await;
    assert_eq!(bad_region.status.code(), Some(2));
    assert!(stderr(&bad_region).contains("X,Y,W,H"), "{}", stderr(&bad_region));

    let both = env.run(&["shot", "--display", "A", "--region", "0,0,1,1"]).await;
    assert_eq!(both.status.code(), Some(2));

    let bad_format = env.run(&["shot", "--format", "gif"]).await;
    assert_eq!(bad_format.status.code(), Some(2));

    assert!(portal.calls().is_empty());
    assert_eq!(env.daemon_pid(), None, "no daemon is started for invalid input");
}

#[tokio::test(flavor = "multi_thread")]
async fn daemon_errors_are_printed_with_codes() {
    let cases = [
        (Some(Reply::Code(2)), vec![], "[portal_denied]"),
        (Some(Reply::Code(1)), vec![], "[portal_cancelled]"),
        (None, vec![], "[portal_unavailable]"),
        // No Wayland in the test environment, so no layout to crop with.
        (Some(FULL), vec!["--region", "0,0,10,10"], "[no_display]"),
    ];
    for (reply, extra, code) in cases {
        let bus = PrivateBus::start();
        let portal_dir = tempfile::tempdir().unwrap();
        let _portal = match reply {
            Some(r) => Some(MockPortal::start(&bus, r, portal_dir.path()).await),
            None => None,
        };
        let env = Env::new(&bus);

        let out = env.shot(&extra).await;

        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(stderr(&out).contains(code), "expected {code}: {}", stderr(&out));
        assert_eq!(files_in(&env.shots()), 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn daemon_that_cannot_start_gives_daemon_unavailable() {
    let bus = PrivateBus::start();
    let env = Env::new(&bus);
    // A file where the runtime directory should be: the daemon cannot start.
    let blocker = env.tmp.path().join("not-a-dir");
    std::fs::write(&blocker, b"").unwrap();

    let started = Instant::now();
    let out = env.command(&["shot"]).env("XDG_RUNTIME_DIR", &blocker).output().await.unwrap();

    assert!(!out.status.success());
    assert!(stderr(&out).contains("[daemon_unavailable]"), "{}", stderr(&out));
    let waited = started.elapsed();
    assert!(waited >= Duration::from_secs(5) && waited < Duration::from_secs(10), "{waited:?}");
}
