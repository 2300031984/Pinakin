//! The daemon in-process, against a mock portal on a private bus.

mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pinakin_core::{Capture, Display, ImageFormat, Rect};
use pinakin_daemon::client;
use pinakin_daemon::protocol::{Reply, Request, Response, ScreenshotArgs, Status};
use pinakin_daemon::server::{self, Options, Started};
use support::{MockPortal, PrivateBus, Reply as Portal, mock_pixel};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

struct TestDaemon {
    socket: PathBuf,
    runtime_dir: PathBuf,
    config_path: PathBuf,
    shots: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
    _tmp: tempfile::TempDir,
}

impl TestDaemon {
    async fn start(bus: &PrivateBus, displays: Vec<Display>, timeout: Duration) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let shots = tmp.path().join("shots");
        let config_path = tmp.path().join("config.toml");
        std::fs::write(
            &config_path,
            format!("[output]\nscreenshot_dir = \"{}\"\n", shots.display()),
        )
        .unwrap();
        let runtime_dir = tmp.path().join("run/pinakin");
        let opts = Options {
            runtime_dir: runtime_dir.clone(),
            config_path: config_path.clone(),
            bus_address: Some(bus.address.clone()),
            portal_timeout: timeout,
            displays: Arc::new(displays),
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

    async fn status(&self) -> Status {
        match self.call(Request::Status).await {
            Response::Ok(Reply::Status(s)) => s,
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn stop(mut self) {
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

/// M2 exit criterion: concurrent clients get correct, separate results, and
/// the daemon stays responsive while captures run.
#[tokio::test(flavor = "multi_thread")]
async fn concurrent_clients_do_not_conflict() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let portal =
        MockPortal::start_with_delay(&bus, FULL, portal_dir.path(), Duration::from_millis(150))
            .await;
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

    let cap = daemon
        .shot(ScreenshotArgs { display: Some("B".into()), ..Default::default() })
        .await
        .unwrap();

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
        format!(
            "[output]\nscreenshot_dir = \"{}\"\nscreenshot_format = \"jpeg\"\n",
            other.display()
        ),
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
        displays: Arc::new(two_displays()),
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
        displays: Arc::new(two_displays()),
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
