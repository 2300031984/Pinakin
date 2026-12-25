//! The daemon in-process, against a mock portal on a private bus.

// The mock portal runs on a private D-Bus: Linux only (D113).
#![cfg(target_os = "linux")]

mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pinakin_core::{Capture, Display, ImageFormat, Rect};
use pinakin_daemon::client;
use pinakin_daemon::protocol::{
    ActiveRecording, RecordArgs, Reply, Request, Response, SavedRecording, ScreenshotArgs, Status, StopArgs,
};
use pinakin_daemon::recording::VideoSource;
use pinakin_daemon::server::{self, Options, Started};
use support::{Cast, MockPortal, PrivateBus, Reply as Portal, mock_pixel};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

struct TestDaemon {
    socket: PathBuf,
    runtime_dir: PathBuf,
    config_path: PathBuf,
    shots: PathBuf,
    videos: PathBuf,
    tokens: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
    _tmp: tempfile::TempDir,
}

impl TestDaemon {
    async fn start(bus: &PrivateBus, displays: Vec<Display>, timeout: Duration) -> Self {
        let source = VideoSource::TestPattern { num_buffers: None };
        Self::start_with(bus, displays, timeout, source).await
    }

    async fn start_with(
        bus: &PrivateBus,
        displays: Vec<Display>,
        timeout: Duration,
        video_source: VideoSource,
    ) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let shots = tmp.path().join("shots");
        let videos = tmp.path().join("videos");
        let tokens = tmp.path().join("state/restore-tokens.json");
        let config_path = tmp.path().join("config.toml");
        std::fs::write(
            &config_path,
            format!(
                "[output]\nscreenshot_dir = \"{}\"\nvideo_dir = \"{}\"\n",
                shots.display(),
                videos.display()
            ),
        )
        .unwrap();
        let runtime_dir = tmp.path().join("run/pinakin");
        let opts = Options {
            runtime_dir: runtime_dir.clone(),
            config_path: config_path.clone(),
            bus_address: Some(bus.address.clone()),
            portal_timeout: timeout,
            picker_timeout: timeout * 2,
            displays: Arc::new(displays),
            video_source,
            restore_tokens: Some(tokens.clone()),
            audit_log: None,
            approvals: None,
            approval_timeout: timeout,
            frozen_ttl: std::time::Duration::from_secs(300),
        };
        let Started::Ready(daemon) = server::bind(opts).unwrap() else {
            panic!("a fresh runtime dir cannot have a daemon");
        };
        let socket = daemon.socket_path().to_owned();
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(daemon.run(async {
            let _ = stopped.await;
        }));
        TestDaemon {
            socket,
            runtime_dir,
            config_path,
            shots,
            videos,
            tokens,
            stop: Some(stop),
            task: Some(task),
            _tmp: tmp,
        }
    }

    async fn call(&self, request: Request) -> Response {
        client::call(&self.socket, &request).await.unwrap()
    }

    async fn shot(&self, args: ScreenshotArgs) -> Result<Capture, (String, String)> {
        match self.call(Request::Screenshot(args)).await {
            Response::Ok(Reply::Screenshot(c)) => Ok(c),
            Response::Error(e) => Err((e.code, e.message)),
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn record(&self, args: RecordArgs) -> Result<ActiveRecording, (String, String)> {
        match self.call(Request::RecordStart(args)).await {
            Response::Ok(Reply::RecordingStarted(r)) => Ok(r),
            Response::Error(e) => Err((e.code, e.message)),
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn stop_recording(&self, id: Option<&str>) -> Result<SavedRecording, (String, String)> {
        let args = StopArgs { id: id.map(str::to_owned) };
        match self.call(Request::RecordStop(args)).await {
            Response::Ok(Reply::RecordingSaved(r)) => Ok(r),
            Response::Error(e) => Err((e.code, e.message)),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Waits until no recording is active, for up to 10 s.
    async fn wait_until_idle(&self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.status().await.recordings.is_empty() {
            assert!(Instant::now() < deadline, "the recording did not end");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn status(&self) -> Status {
        match self.call(Request::Status).await {
            Response::Ok(Reply::Status(s)) => s,
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn stop(mut self) {
        self.shutdown().await;
    }

    /// Stops the daemon but keeps its files.
    async fn shutdown(&mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        self.task.take().unwrap().await.unwrap();
    }
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect { x, y, width, height }
}

/// Two 100x100 logical monitors side by side.
fn two_displays() -> Vec<Display> {
    vec![
        Display { name: "A".into(), logical: rect(0, 0, 100, 100), scale: 2.0 },
        Display { name: "B".into(), logical: rect(100, 0, 100, 100), scale: 2.0 },
    ]
}

const TIMEOUT: Duration = Duration::from_secs(30);

async fn setup(reply: Portal) -> (PrivateBus, MockPortal, TestDaemon, tempfile::TempDir) {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let portal = MockPortal::start(&bus, reply, portal_dir.path()).await;
    let daemon = TestDaemon::start(&bus, two_displays(), TIMEOUT).await;
    (bus, portal, daemon, portal_dir)
}

/// The mock image: a 2x-scaled shot of the 200x100 logical desktop.
const FULL: Portal = Portal::Success { width: 400, height: 200 };

fn count_files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn status_reports_the_daemon() {
    let (_bus, _portal, daemon, _p) = setup(FULL).await;
    let s = daemon.status().await;
    assert_eq!(s.pid, std::process::id());
    assert_eq!(s.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(s.captures_pending, 0);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn full_screenshot_goes_to_configured_folder() {
    let (_bus, portal, daemon, portal_dir) = setup(FULL).await;

    let cap = daemon.shot(ScreenshotArgs::default()).await.unwrap();

    assert_eq!(cap.path.parent().unwrap(), daemon.shots);
    assert_eq!((cap.width, cap.height, cap.format), (400, 200, ImageFormat::Png));
    assert_eq!(image::image_dimensions(&cap.path).unwrap(), (400, 200));
    assert_eq!(count_files(portal_dir.path()), 0, "portal copy should be moved");
    assert_eq!(portal.calls(), vec![(String::new(), Some(false))]);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mixed_scale_layout_refuses_scoped_screenshot_before_portal() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let portal = MockPortal::start(&bus, FULL, portal_dir.path()).await;
    let mut displays = two_displays();
    displays[1].scale = 1.0;
    let daemon = TestDaemon::start(&bus, displays, TIMEOUT).await;
    let result = daemon.shot(ScreenshotArgs { display: Some("A".into()), ..Default::default() }).await;
    assert_eq!(result.unwrap_err().0, "invalid_region");
    assert!(portal.calls().is_empty());
    assert!(daemon.shot(ScreenshotArgs::default()).await.is_ok());
    daemon.stop().await;
}

/// M2 exit criterion: concurrent clients get correct, separate results, and
/// the daemon stays responsive while captures run.
#[tokio::test(flavor = "multi_thread")]
async fn concurrent_clients_do_not_conflict() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let portal =
        MockPortal::start_with_delay(&bus, FULL, portal_dir.path(), Duration::from_millis(150)).await;
    let daemon = Arc::new(TestDaemon::start(&bus, two_displays(), TIMEOUT).await);

    let mut shots = Vec::new();
    for i in 0..4 {
        let d = daemon.clone();
        // Mix full, display and region requests.
        let args = match i {
            0 => ScreenshotArgs::default(),
            1 => ScreenshotArgs { display: Some("B".into()), ..Default::default() },
            2 => ScreenshotArgs { region: Some(rect(10, 10, 50, 40)), ..Default::default() },
            _ => ScreenshotArgs { format: Some(ImageFormat::Jpeg), ..Default::default() },
        };
        shots.push(tokio::spawn(async move { d.shot(args).await }));
    }

    // While captures are queued, status still answers at once.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let started = Instant::now();
    let s = daemon.status().await;
    assert!(started.elapsed() < Duration::from_millis(100), "status was blocked");
    assert!(s.captures_pending >= 1, "{s:?}");

    let mut caps = Vec::new();
    for shot in shots {
        caps.push(shot.await.unwrap().expect("every client succeeds"));
    }
    let sizes: Vec<_> = caps.iter().map(|c| (c.width, c.height, c.format)).collect();
    assert_eq!(
        sizes,
        vec![
            (400, 200, ImageFormat::Png),
            (200, 200, ImageFormat::Png),
            (100, 80, ImageFormat::Png),
            (400, 200, ImageFormat::Jpeg),
        ]
    );
    let mut paths: Vec<_> = caps.iter().map(|c| c.path.clone()).collect();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), 4, "every capture has its own file");
    assert_eq!(count_files(&daemon.shots), 4);
    assert_eq!(portal.max_in_flight(), 1, "portal requests must not overlap");
    assert_eq!(daemon.status().await.captures_pending, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn display_capture_is_cropped_to_that_monitor() {
    let (_bus, _portal, daemon, _p) = setup(FULL).await;

    let cap = daemon.shot(ScreenshotArgs { display: Some("B".into()), ..Default::default() }).await.unwrap();

    let img = image::open(&cap.path).unwrap().to_rgb8();
    assert_eq!(img.dimensions(), (200, 200));
    // Logical x=100 is pixel 200 in the 2x image.
    assert_eq!(*img.get_pixel(0, 0), mock_pixel(200, 0));
    assert_eq!(*img.get_pixel(199, 199), mock_pixel(399, 199));
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn region_capture_as_jpeg() {
    let (_bus, _portal, daemon, _p) = setup(FULL).await;

    let cap = daemon
        .shot(ScreenshotArgs {
            region: Some(rect(10, 10, 50, 40)),
            format: Some(ImageFormat::Jpeg),
            ..Default::default()
        })
        .await
        .unwrap();

    assert_eq!(cap.path.extension().unwrap(), "jpg");
    assert_eq!(image::image_dimensions(&cap.path).unwrap(), (100, 80));
    assert_eq!(&std::fs::read(&cap.path).unwrap()[..3], b"\xff\xd8\xff");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_requests_get_structured_errors() {
    let (_bus, portal, daemon, _p) = setup(FULL).await;
    let cases = [
        (ScreenshotArgs { display: Some("HDMI-9".into()), ..Default::default() }, "no_display"),
        (ScreenshotArgs { region: Some(rect(150, 50, 100, 10)), ..Default::default() }, "invalid_region"),
        (
            ScreenshotArgs {
                display: Some("A".into()),
                region: Some(rect(0, 0, 1, 1)),
                ..Default::default()
            },
            "invalid_request",
        ),
        (ScreenshotArgs { dir: Some("relative".into()), ..Default::default() }, "invalid_request"),
    ];
    for (args, code) in cases {
        let err = daemon.shot(args.clone()).await.unwrap_err();
        assert_eq!(err.0, code, "{args:?}: {}", err.1);
    }
    assert!(portal.calls().is_empty(), "invalid requests never reach the portal");
    assert_eq!(count_files(&daemon.shots), 0);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_input_is_rejected() {
    let (_bus, _portal, daemon, _p) = setup(FULL).await;
    for raw in [&b"not json\n"[..], b"{\"cmd\":\"screenshot\",\"window\":3}\n"] {
        let mut stream = tokio::net::UnixStream::connect(&daemon.socket).await.unwrap();
        stream.write_all(raw).await.unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).await.unwrap();
        let resp: Response = serde_json_from(&line);
        match resp {
            Response::Error(e) => assert_eq!(e.code, "invalid_request"),
            other => panic!("unexpected {other:?}"),
        }
    }
    // The daemon is still healthy.
    daemon.status().await;
    daemon.stop().await;
}

fn serde_json_from(line: &str) -> Response {
    // The client module parses replies; reuse the same wire format here.
    serde_json::from_str(line).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn display_requests_without_displays_fail_clearly() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let _portal = MockPortal::start(&bus, FULL, portal_dir.path()).await;
    let daemon = TestDaemon::start(&bus, vec![], TIMEOUT).await;

    let err = daemon
        .shot(ScreenshotArgs { region: Some(rect(0, 0, 10, 10)), ..Default::default() })
        .await
        .unwrap_err();
    assert_eq!(err.0, "no_display");
    // Full captures do not need the layout.
    daemon.shot(ScreenshotArgs::default()).await.unwrap();
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn silent_portal_times_out() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let _portal = MockPortal::start(&bus, Portal::Never, portal_dir.path()).await;
    let daemon = TestDaemon::start(&bus, two_displays(), Duration::from_millis(300)).await;

    let started = Instant::now();
    let err = daemon.shot(ScreenshotArgs::default()).await.unwrap_err();

    assert_eq!(err.0, "portal_timeout");
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(daemon.status().await.captures_pending, 0);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn portal_denial_and_cancel_have_codes() {
    for (code, expected) in [(2, "portal_denied"), (1, "portal_cancelled")] {
        let (_bus, _portal, daemon, _p) = setup(Portal::Code(code)).await;
        let err = daemon.shot(ScreenshotArgs::default()).await.unwrap_err();
        assert_eq!(err.0, expected);
        assert_eq!(count_files(&daemon.shots), 0);
        daemon.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn config_changes_apply_without_restart() {
    let (_bus, _portal, daemon, _p) = setup(FULL).await;

    let first = daemon.shot(ScreenshotArgs::default()).await.unwrap();
    assert_eq!(first.format, ImageFormat::Png);

    let other = daemon.shots.with_file_name("other");
    std::fs::write(
        &daemon.config_path,
        format!("[output]\nscreenshot_dir = \"{}\"\nscreenshot_format = \"jpeg\"\n", other.display()),
    )
    .unwrap();
    let second = daemon.shot(ScreenshotArgs::default()).await.unwrap();
    assert_eq!(second.format, ImageFormat::Jpeg);
    assert_eq!(second.path.parent().unwrap(), other);

    std::fs::write(&daemon.config_path, "[recording]\nfps = 0\n").unwrap();
    let err = daemon.shot(ScreenshotArgs::default()).await.unwrap_err();
    assert_eq!(err.0, "config_invalid");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn socket_is_user_only_and_single_instance() {
    let (bus, _portal, daemon, _p) = setup(FULL).await;

    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&daemon.runtime_dir), 0o700);
    assert_eq!(mode(&daemon.socket), 0o600);

    let second = server::bind(Options {
        runtime_dir: daemon.runtime_dir.clone(),
        config_path: daemon.config_path.clone(),
        bus_address: Some(bus.address.clone()),
        portal_timeout: TIMEOUT,
        picker_timeout: TIMEOUT,
        displays: Arc::new(two_displays()),
        video_source: VideoSource::TestPattern { num_buffers: None },
        restore_tokens: None,
        audit_log: None,
        approvals: None,
        approval_timeout: TIMEOUT,
        frozen_ttl: std::time::Duration::from_secs(300),
    })
    .unwrap();
    assert!(matches!(second, Started::AlreadyRunning));
    // The first daemon is unaffected.
    daemon.status().await;

    let socket = daemon.socket.clone();
    daemon.stop().await;
    assert!(!socket.exists(), "socket is removed on shutdown");
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_socket_is_replaced() {
    let bus = PrivateBus::start();
    let tmp = tempfile::tempdir().unwrap();
    let runtime_dir = tmp.path().join("pinakin");
    std::fs::create_dir_all(&runtime_dir).unwrap();
    // A socket file left by a crashed daemon.
    drop(std::os::unix::net::UnixListener::bind(runtime_dir.join("daemon.sock")).unwrap());

    let Started::Ready(daemon) = server::bind(Options {
        runtime_dir: runtime_dir.clone(),
        config_path: tmp.path().join("none.toml"),
        bus_address: Some(bus.address.clone()),
        portal_timeout: TIMEOUT,
        picker_timeout: TIMEOUT,
        displays: Arc::new(two_displays()),
        video_source: VideoSource::TestPattern { num_buffers: None },
        restore_tokens: None,
        audit_log: None,
        approvals: None,
        approval_timeout: TIMEOUT,
        frozen_ttl: std::time::Duration::from_secs(300),
    })
    .unwrap() else {
        panic!("no daemon holds the lock");
    };
    let socket = daemon.socket_path().to_owned();
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(daemon.run(async {
        let _ = stopped.await;
    }));

    match client::call(&socket, &Request::Status).await.unwrap() {
        Response::Ok(Reply::Status(_)) => {}
        other => panic!("unexpected {other:?}"),
    }
    stop.send(()).unwrap();
    task.await.unwrap();
}

// ---------------------------------------------------------------- recording

/// What `ffprobe` (a test-only tool, R15) says about a recording.
#[derive(Debug)]
struct Probe {
    codec: String,
    width: u64,
    height: u64,
    duration: f64,
    frames: u64,
}

fn ffprobe(path: &Path) -> Probe {
    let out = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-count_frames", "-select_streams", "v:0"])
        .args(["-show_entries", "stream=codec_name,width,height,nb_read_frames:format=duration"])
        .args(["-of", "json"])
        .arg(path)
        .output()
        .expect("ffprobe must be installed to run recording tests (R15)");
    assert!(out.status.success(), "ffprobe failed: {}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let stream = &v["streams"][0];
    let num = |x: &serde_json::Value| -> f64 {
        x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok())).unwrap_or(f64::NAN)
    };
    Probe {
        codec: stream["codec_name"].as_str().unwrap_or_default().to_owned(),
        width: stream["width"].as_u64().unwrap_or(0),
        height: stream["height"].as_u64().unwrap_or(0),
        duration: num(&v["format"]["duration"]),
        frames: num(&stream["nb_read_frames"]) as u64,
    }
}

async fn cast_setup(cast: Cast) -> (PrivateBus, MockPortal, TestDaemon, tempfile::TempDir) {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let portal = MockPortal::with_cast(&bus, cast, portal_dir.path()).await;
    let daemon = TestDaemon::start(&bus, two_displays(), TIMEOUT).await;
    (bus, portal, daemon, portal_dir)
}

/// Checks the file is an H.264 MP4 of `secs` seconds at `fps`.
fn assert_plays(path: &Path, secs: f64, fps: u32) -> Probe {
    let p = ffprobe(path);
    assert_eq!(p.codec, "h264", "{p:?}");
    assert!((p.duration - secs).abs() < 0.35, "file lasts {} s, expected {secs} s: {p:?}", p.duration);
    let expected = secs * f64::from(fps);
    let frames = p.frames as f64;
    assert!(
        (frames - expected).abs() <= expected * 0.1 + 2.0,
        "{} frames, expected ~{expected}: {p:?}",
        p.frames
    );
    p
}

/// M3 exit criterion, against the mock portal: the file plays back at the
/// wall-clock speed it was recorded at, with the requested frame rate.
#[tokio::test(flavor = "multi_thread")]
async fn recording_plays_back_at_the_right_speed() {
    let (_bus, portal, daemon, _p) = cast_setup(Cast::monitor(0, 0, 320, 200)).await;

    let started = daemon.record(RecordArgs { fps: Some(30), ..Default::default() }).await.unwrap();
    assert_eq!(started.path.parent().unwrap(), daemon.videos);
    assert_eq!(started.path.extension().unwrap(), "mp4");
    assert_eq!(started.id, started.path.file_stem().unwrap().to_str().unwrap());

    tokio::time::sleep(Duration::from_millis(1500)).await;
    let s = daemon.status().await;
    assert_eq!(s.recordings.len(), 1, "{s:?}");
    assert_eq!(s.recordings[0].id, started.id);
    assert!(s.recordings[0].elapsed_secs >= 1.0, "{s:?}");
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let saved = daemon.stop_recording(Some(&started.id)).await.unwrap();
    assert_eq!(saved.path, started.path);
    assert!((saved.duration_secs - 3.0).abs() < 0.5, "{saved:?}");
    assert_eq!(saved.size_bytes, std::fs::metadata(&saved.path).unwrap().len());

    let p = assert_plays(&saved.path, saved.duration_secs, 30);
    assert_eq!((p.width, p.height), (320, 200));
    assert!(daemon.status().await.recordings.is_empty());
    assert_eq!(portal.cast_calls(), vec!["CreateSession", "SelectSources", "Start", "OpenPipeWireRemote"]);
    assert_eq!(portal.closed_sessions(), 1, "the session is closed after stopping");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fps_comes_from_the_config_by_default() {
    let (_bus, _portal, daemon, _p) = cast_setup(Cast::monitor(0, 0, 320, 200)).await;
    std::fs::write(
        &daemon.config_path,
        format!("[output]\nvideo_dir = \"{}\"\n[recording]\nfps = 10\n", daemon.videos.display()),
    )
    .unwrap();

    let started = daemon.record(RecordArgs::default()).await.unwrap();
    assert_eq!(started.fps, 10);
    tokio::time::sleep(Duration::from_secs(2)).await;
    let saved = daemon.stop_recording(None).await.unwrap();
    assert_plays(&saved.path, saved.duration_secs, 10);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_token_is_saved_and_reused() {
    let (_bus, portal, daemon, _p) = cast_setup(Cast::monitor(0, 0, 320, 200)).await;

    for _ in 0..2 {
        daemon.record(RecordArgs::default()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        daemon.stop_recording(None).await.unwrap();
    }

    assert_eq!(portal.restore_tokens_seen(), vec![None, Some("token-1".to_owned())]);
    let selects = portal.cast.selects.lock().unwrap().clone();
    assert_eq!(
        selects[0],
        (Some(1), Some(false), Some(2), Some(2)),
        "one monitor, persistent, cursor embedded"
    );
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&daemon.tokens).unwrap()).unwrap();
    assert_eq!(stored, serde_json::json!({"*": "token-2"}));
    let mode = std::fs::metadata(&daemon.tokens).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn region_recording_is_cropped_inside_its_monitor() {
    // The portal shares monitor B (100,0 100x100).
    let (_bus, _portal, daemon, _p) = cast_setup(Cast::monitor(100, 0, 100, 100)).await;

    let region = rect(110, 10, 50, 40);
    daemon.record(RecordArgs { region: Some(region), ..Default::default() }).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    let saved = daemon.stop_recording(None).await.unwrap();

    let p = ffprobe(&saved.path);
    assert_eq!((p.width, p.height), (50, 40), "{p:?}");
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&daemon.tokens).unwrap()).unwrap();
    assert_eq!(stored, serde_json::json!({"B": "token-1"}), "tokens are kept per monitor");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_different_monitor_than_asked_is_refused() {
    let (_bus, portal, daemon, _p) = cast_setup(Cast::monitor(100, 0, 100, 100)).await;
    std::fs::create_dir_all(daemon.tokens.parent().unwrap()).unwrap();
    std::fs::write(&daemon.tokens, r#"{"A": "stale"}"#).unwrap();

    let (code, message) =
        daemon.record(RecordArgs { display: Some("A".into()), ..Default::default() }).await.unwrap_err();

    assert_eq!(code, "wrong_source", "{message}");
    assert!(message.contains('A'), "{message}");
    assert_eq!(portal.restore_tokens_seen(), vec![Some("stale".to_owned())]);
    assert_eq!(std::fs::read_to_string(&daemon.tokens).unwrap().trim(), "{}", "the bad token is dropped");
    assert_eq!(portal.closed_sessions(), 1);
    assert_eq!(count_files(&daemon.videos), 0);
    assert!(daemon.status().await.recordings.is_empty());

    // The monitor that was shared works.
    daemon.record(RecordArgs { display: Some("B".into()), ..Default::default() }).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    daemon.stop_recording(None).await.unwrap();
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn scoped_recording_requires_portal_monitor_metadata() {
    for cast in [
        Cast::Share { position: None, size: Some((100, 100)) },
        Cast::Share { position: Some((0, 0)), size: None },
        Cast::Share { position: None, size: None },
    ] {
        let (_bus, portal, daemon, _p) = cast_setup(cast).await;
        let (code, _) =
            daemon.record(RecordArgs { display: Some("A".into()), ..Default::default() }).await.unwrap_err();
        assert_eq!(code, "source_unverified");
        assert_eq!(portal.closed_sessions(), 1);
        assert_eq!(count_files(&daemon.videos), 0);
        daemon.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_recording_at_a_time() {
    let (_bus, _portal, daemon, _p) = cast_setup(Cast::monitor(0, 0, 320, 200)).await;

    let (code, _) = daemon.stop_recording(None).await.unwrap_err();
    assert_eq!(code, "not_recording");

    let first = daemon.record(RecordArgs::default()).await.unwrap();
    let (code, message) = daemon.record(RecordArgs::default()).await.unwrap_err();
    assert_eq!(code, "already_recording");
    assert!(message.contains(&first.id), "{message}");

    let (code, _) = daemon.stop_recording(Some("nope")).await.unwrap_err();
    assert_eq!(code, "unknown_recording");
    assert_eq!(daemon.status().await.recordings.len(), 1, "a wrong id leaves it running");

    tokio::time::sleep(Duration::from_millis(500)).await;
    daemon.stop_recording(Some(&first.id)).await.unwrap();
    assert_eq!(count_files(&daemon.videos), 1);
    daemon.stop().await;
}

/// Compositor exit: the portal closes the session; the file is finished.
#[tokio::test(flavor = "multi_thread")]
async fn closed_session_finishes_the_file() {
    let (_bus, portal, daemon, _p) = cast_setup(Cast::monitor(0, 0, 320, 200)).await;

    let started = daemon.record(RecordArgs::default()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    portal.close_sessions().await;
    daemon.wait_until_idle().await;

    // The result is still collected by the next stop.
    let saved = daemon.stop_recording(None).await.unwrap();
    assert_eq!(saved.path, started.path);
    assert_plays(&saved.path, saved.duration_secs, 30);
    daemon.stop().await;
}

/// The stream itself ends (as when PipeWire drops the node).
#[tokio::test(flavor = "multi_thread")]
async fn ended_stream_finishes_the_file() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let _portal = MockPortal::with_cast(&bus, Cast::monitor(0, 0, 320, 200), portal_dir.path()).await;
    // 90 frames of a 60 fps source: 1.5 s.
    let source = VideoSource::TestPattern { num_buffers: Some(90) };
    let daemon = TestDaemon::start_with(&bus, two_displays(), TIMEOUT, source).await;

    daemon.record(RecordArgs::default()).await.unwrap();
    daemon.wait_until_idle().await;
    let saved = daemon.stop_recording(None).await.unwrap();
    assert_plays(&saved.path, 1.5, 30);

    // A new recording can start afterwards.
    daemon.record(RecordArgs::default()).await.unwrap();
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn daemon_shutdown_finishes_the_recording() {
    let (_bus, portal, mut daemon, _p) = cast_setup(Cast::monitor(0, 0, 320, 200)).await;

    let started = daemon.record(RecordArgs::default()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let socket = daemon.socket.clone();
    daemon.shutdown().await;

    assert!(!socket.exists());
    let p = ffprobe(&started.path);
    assert_eq!(p.codec, "h264");
    assert!((p.duration - 1.5).abs() < 0.4, "{p:?}");
    assert_eq!(portal.closed_sessions(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_smallest_allowed_region_records() {
    let (_bus, _portal, daemon, _p) = cast_setup(Cast::monitor(0, 0, 100, 100)).await;
    let side = pinakin_daemon::recording::MIN_REGION;

    daemon.record(RecordArgs { region: Some(rect(5, 5, side, side)), ..Default::default() }).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    let saved = daemon.stop_recording(None).await.unwrap();

    let p = ffprobe(&saved.path);
    assert_eq!((p.width, p.height), (u64::from(side), u64::from(side)), "{p:?}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_record_requests_get_structured_errors() {
    let (_bus, _portal, daemon, _p) = cast_setup(Cast::monitor(0, 0, 320, 200)).await;
    let cases = [
        (
            RecordArgs { display: Some("A".into()), region: Some(rect(0, 0, 10, 10)), ..Default::default() },
            "invalid_request",
        ),
        (RecordArgs { fps: Some(0), ..Default::default() }, "invalid_request"),
        (RecordArgs { fps: Some(121), ..Default::default() }, "invalid_request"),
        (RecordArgs { dir: Some("relative".into()), ..Default::default() }, "invalid_request"),
        (RecordArgs { display: Some("HDMI-9".into()), ..Default::default() }, "no_display"),
        // Spans monitors A and B.
        (RecordArgs { region: Some(rect(80, 0, 40, 40)), ..Default::default() }, "invalid_region"),
        // Smaller than hardware encoders accept.
        (RecordArgs { region: Some(rect(10, 10, 31, 40)), ..Default::default() }, "invalid_region"),
        (RecordArgs { region: Some(rect(10, 10, 40, 31)), ..Default::default() }, "invalid_region"),
    ];
    for (args, want) in cases {
        let (code, message) = daemon.record(args.clone()).await.unwrap_err();
        assert_eq!(code, want, "{args:?}: {message}");
    }
    assert_eq!(count_files(&daemon.videos), 0);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelled_picker_leaves_nothing_behind() {
    let (_bus, portal, daemon, _p) = cast_setup(Cast::Code(1)).await;
    let (code, _) = daemon.record(RecordArgs::default()).await.unwrap_err();
    assert_eq!(code, "portal_cancelled");
    assert_eq!(portal.closed_sessions(), 1, "the half-made session is closed");
    assert_eq!(count_files(&daemon.videos), 0);
    assert!(daemon.status().await.recordings.is_empty());
    daemon.stop().await;
}

/// O6: the picker step gets its own, longer timeout.
#[tokio::test(flavor = "multi_thread")]
async fn picker_has_its_own_timeout() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let portal = MockPortal::with_cast(&bus, Cast::NeverStart, portal_dir.path()).await;
    // Other steps get 300 ms; the picker gets 600 ms.
    let daemon = TestDaemon::start(&bus, two_displays(), Duration::from_millis(300)).await;

    let started = Instant::now();
    let (code, _) = daemon.record(RecordArgs::default()).await.unwrap_err();
    let waited = started.elapsed();

    assert_eq!(code, "portal_timeout");
    assert!(waited >= Duration::from_millis(550), "gave up after {waited:?}");
    assert!(waited < Duration::from_secs(5), "{waited:?}");
    assert_eq!(portal.cast_calls(), vec!["CreateSession", "SelectSources", "Start"]);
    assert!(daemon.status().await.recordings.is_empty());
    assert_eq!(count_files(&daemon.videos), 0);
    daemon.stop().await;
}
