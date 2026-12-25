//! The daemon over its real channel, on every system: a Unix socket, or a
//! named pipe on Windows (D113). Nothing here needs a portal, so CI runs it
//! on Windows and macOS too, where capture answers `unsupported_platform`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pinakin_core::{Display, Rect};
use pinakin_daemon::client::{self, ClientError};
use pinakin_daemon::protocol::{ListArgs, PrivateArgs, Reply, Request, Response};
use pinakin_daemon::recording::VideoSource;
use pinakin_daemon::server::{self, Daemon, Options, Started};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const TIMEOUT: Duration = Duration::from_secs(5);
const SHOT: &str = "pinakin-2026-12-25_10-00-00.png";

/// Options for a daemon in `dir`. `bus_address` stays `None`: nothing here
/// may reach a real portal, so these tests never ask for a capture on Linux.
fn options(dir: &Path) -> Options {
    let config = dir.join("config.toml");
    // TOML literal strings, so Windows backslashes stay as they are.
    let text = format!(
        "[output]\nscreenshot_dir = '{}'\nvideo_dir = '{}'\n",
        dir.join("shots").display(),
        dir.join("videos").display()
    );
    std::fs::write(&config, text).unwrap();
    Options {
        runtime_dir: dir.join("run"),
        config_path: config,
        bus_address: None,
        portal_timeout: TIMEOUT,
        picker_timeout: TIMEOUT,
        displays: Arc::new(vec![Display {
            name: "DP-1".into(),
            logical: Rect { x: 0, y: 0, width: 1920, height: 1080 },
            scale: 1.0,
        }]),
        video_source: VideoSource::TestPattern { num_buffers: None },
        restore_tokens: None,
        audit_log: None,
        approvals: None,
        approval_timeout: TIMEOUT,
        frozen_ttl: Duration::from_secs(300),
    }
}

fn ready(opts: Options) -> Daemon {
    match server::bind(opts).unwrap() {
        Started::Ready(daemon) => daemon,
        Started::AlreadyRunning => panic!("no other daemon holds this folder's lock"),
    }
}

/// Runs `daemon` until the sender is used or dropped.
fn serve(daemon: Daemon) -> (PathBuf, oneshot::Sender<()>, JoinHandle<()>) {
    let socket = daemon.socket_path().to_owned();
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(daemon.run(async {
        let _ = stopped.await;
    }));
    (socket, stop, task)
}

async fn ok(socket: &Path, request: Request) -> Reply {
    match client::call(socket, &request).await.unwrap() {
        Response::Ok(reply) => reply,
        Response::Error(e) => panic!("{request:?} failed: {} ({})", e.message, e.code),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_daemon_answers_over_its_channel() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("shots")).unwrap();
    image::RgbImage::new(4, 3).save(tmp.path().join("shots").join(SHOT)).unwrap();

    let daemon = ready(options(tmp.path()));
    assert_eq!(daemon.socket_path(), pinakin_daemon::socket_path(&tmp.path().join("run")));
    let (socket, stop, task) = serve(daemon);

    let Reply::Status(status) = ok(&socket, Request::Status).await else { panic!("not a status") };
    assert_eq!(status.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(status.pid, std::process::id());
    assert!(!status.private_mode);

    // Clients at once: on Windows each needs its own pipe instance.
    let calls: Vec<_> = (0..8)
        .map(|_| {
            let socket = socket.clone();
            tokio::spawn(async move { client::call(&socket, &Request::Status).await })
        })
        .collect();
    for call in calls {
        assert!(matches!(call.await.unwrap().unwrap(), Response::Ok(Reply::Status(_))));
    }

    let Reply::Displays(list) = ok(&socket, Request::ListDisplays).await else { panic!("not displays") };
    assert_eq!(list.displays.len(), 1);
    assert_eq!(list.displays[0].name, "DP-1");

    let Reply::Captures(list) = ok(&socket, Request::ListCaptures(ListArgs::default())).await else {
        panic!("not captures")
    };
    assert_eq!(list.captures.len(), 1);
    assert_eq!(list.captures[0].path, tmp.path().join("shots").join(SHOT));
    assert_eq!((list.captures[0].width, list.captures[0].height), (Some(4), Some(3)));

    // A second daemon for the same folder leaves the first alone.
    assert!(matches!(server::bind(options(tmp.path())).unwrap(), Started::AlreadyRunning));
    ok(&socket, Request::Status).await;

    let Reply::PrivateMode(state) =
        ok(&socket, Request::SetPrivateMode(PrivateArgs { on: Some(true) })).await
    else {
        panic!("not private mode")
    };
    assert!(state.on);
    let Reply::Status(status) = ok(&socket, Request::Status).await else { panic!("not a status") };
    assert!(status.private_mode);

    stop.send(()).unwrap();
    task.await.unwrap();
    let gone = client::call(&socket, &Request::Status).await.unwrap_err();
    assert!(matches!(gone, ClientError::NotRunning), "{gone:?}");

    // The lock and the channel are free again for the next daemon. On
    // Windows a reply still being flushed keeps its pipe instance, and so
    // the pipe name, for a moment: allow for that.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let daemon = loop {
        match server::bind(options(tmp.path())) {
            Ok(Started::Ready(daemon)) => break daemon,
            Ok(Started::AlreadyRunning) => panic!("the stopped daemon still holds the lock"),
            Err(e) if std::time::Instant::now() < deadline => {
                eprintln!("restart: {e}; trying again");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(e) => panic!("the daemon could not start again: {e}"),
        }
    };
    let (socket, stop, task) = serve(daemon);
    ok(&socket, Request::Status).await;
    stop.send(()).unwrap();
    task.await.unwrap();
}

/// Without a capture backend, capture fails cleanly and the daemon stays up.
#[cfg(not(target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn capture_is_unsupported_here() {
    use pinakin_daemon::protocol::{RecordArgs, ScreenshotArgs};

    let tmp = tempfile::tempdir().unwrap();
    let (socket, stop, task) = serve(ready(options(tmp.path())));

    let requests = [
        Request::Screenshot(ScreenshotArgs::default()),
        Request::RecordStart(RecordArgs::default()),
        Request::SelectFreeze,
    ];
    for request in requests {
        match client::call(&socket, &request).await.unwrap() {
            Response::Error(e) => assert_eq!(e.code, "unsupported_platform", "{request:?}: {}", e.message),
            Response::Ok(reply) => panic!("{request:?} worked: {reply:?}"),
        }
    }
    ok(&socket, Request::Status).await;
    assert!(!tmp.path().join("shots").exists(), "no screenshot folder was made");

    stop.send(()).unwrap();
    task.await.unwrap();
}
