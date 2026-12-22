//! The daemon: a Unix socket server that owns all portal access.

use std::fs::{self, DirBuilder, File, Permissions};
use std::future::Future;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use pinakin_core::geometry::resolve_target;
use pinakin_core::screenshot::PORTAL_TIMEOUT;
use pinakin_core::{Config, Display, ShotOptions, Target, take_screenshot};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Mutex;

use crate::protocol::{
    ErrorReply, MAX_REQUEST_BYTES, Reply, Request, Response, ScreenshotArgs, Status,
};
use crate::library;
use crate::recording::{Recordings, VideoSource};

/// Source of the monitor layout. Real daemons ask Wayland; tests use a fixed list.
pub trait DisplaySource: Send + Sync + 'static {
    fn displays(&self) -> pinakin_core::Result<Vec<Display>>;
}

/// Reads the layout from the Wayland compositor on every call.
pub struct WaylandDisplays;

impl DisplaySource for WaylandDisplays {
    fn displays(&self) -> pinakin_core::Result<Vec<Display>> {
        pinakin_core::displays::query()
    }
}

impl DisplaySource for Vec<Display> {
    fn displays(&self) -> pinakin_core::Result<Vec<Display>> {
        Ok(self.clone())
    }
}

/// Daemon settings.
pub struct Options {
    /// Directory for the socket and lock file, e.g. `$XDG_RUNTIME_DIR/pinakin`.
    pub runtime_dir: PathBuf,
    pub config_path: PathBuf,
    /// D-Bus address for portal calls; `None` means the session bus.
    pub bus_address: Option<String>,
    pub portal_timeout: Duration,
    /// Timeout for the ScreenCast picker step (O6).
    pub picker_timeout: Duration,
    pub displays: Arc<dyn DisplaySource>,
    /// Where recordings get their frames.
    pub video_source: VideoSource,
    /// File for ScreenCast restore tokens; `None` keeps none.
    pub restore_tokens: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("XDG_RUNTIME_DIR is not set")]
    NoRuntimeDir,
    #[error("no config directory (HOME and XDG_CONFIG_HOME are unset)")]
    NoConfigDir,
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: io::Error,
    },
}

fn io_err(context: impl Into<String>) -> impl FnOnce(io::Error) -> StartError {
    let context = context.into();
    move |source| StartError::Io { context, source }
}

impl Options {
    /// Settings for a real daemon, from the environment.
    pub fn from_env() -> Result<Options, StartError> {
        Ok(Options {
            runtime_dir: crate::runtime_dir().ok_or(StartError::NoRuntimeDir)?,
            config_path: Config::default_path().ok_or(StartError::NoConfigDir)?,
            bus_address: None,
            portal_timeout: PORTAL_TIMEOUT,
            picker_timeout: pinakin_core::screencast::PICKER_TIMEOUT,
            displays: Arc::new(WaylandDisplays),
            video_source: VideoSource::PipeWire,
            restore_tokens: pinakin_core::screencast::TokenStore::default_path(),
        })
    }
}

pub enum Started {
    Ready(Daemon),
    /// Another daemon holds the lock for this runtime directory.
    AlreadyRunning,
}

pub struct Daemon {
    listener: UnixListener,
    socket_path: PathBuf,
    state: Arc<State>,
    _lock: File,
}

pub(crate) struct State {
    pub(crate) opts: Options,
    started: Instant,
    /// Portal captures run one at a time.
    capture_lock: Mutex<()>,
    pending: AtomicUsize,
    recordings: Recordings,
}

/// Takes the single-instance lock and binds the socket. Must be called inside
/// a Tokio runtime.
pub fn bind(opts: Options) -> Result<Started, StartError> {
    let dir = &opts.runtime_dir;
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(io_err(format!("creating {}", dir.display())))?;
    fs::set_permissions(dir, Permissions::from_mode(0o700))
        .map_err(io_err(format!("securing {}", dir.display())))?;

    let lock_path = dir.join("daemon.lock");
    let mut lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(io_err(format!("opening {}", lock_path.display())))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(Started::AlreadyRunning),
        Err(fs::TryLockError::Error(e)) => {
            return Err(io_err(format!("locking {}", lock_path.display()))(e));
        }
    }
    lock.set_len(0)
        .and_then(|()| writeln!(lock, "{}", std::process::id()))
        .map_err(io_err(format!("writing {}", lock_path.display())))?;

    // Holding the lock means any socket file left here is stale.
    let socket_path = crate::socket_path(dir);
    match fs::remove_file(&socket_path) {
        Ok(()) => tracing::info!("removed stale socket"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_err(format!("removing {}", socket_path.display()))(e)),
    }
    let listener = UnixListener::bind(&socket_path)
        .map_err(io_err(format!("binding {}", socket_path.display())))?;
    fs::set_permissions(&socket_path, Permissions::from_mode(0o600))
        .map_err(io_err(format!("securing {}", socket_path.display())))?;

    tracing::info!(socket = %socket_path.display(), "daemon listening");
    Ok(Started::Ready(Daemon {
        listener,
        socket_path,
        state: Arc::new(State {
            opts,
            started: Instant::now(),
            capture_lock: Mutex::new(()),
            pending: AtomicUsize::new(0),
            recordings: Recordings::default(),
        }),
        _lock: lock,
    }))
}

impl Daemon {
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Serves clients until `shutdown` completes, then finishes any
    /// recording and removes the socket.
    pub async fn run(self, shutdown: impl Future<Output = ()>) {
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                accepted = self.listener.accept() => match accepted {
                    Ok((stream, _)) => {
                        let state = self.state.clone();
                        tokio::spawn(async move { serve(stream, &state).await });
                    }
                    Err(e) => tracing::warn!(error = %e, "accept failed"),
                },
            }
        }
        self.state.recordings.shutdown().await;
        let _ = fs::remove_file(&self.socket_path);
        tracing::info!("daemon stopped");
    }
}

async fn serve(stream: UnixStream, state: &State) {
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    let mut reader = BufReader::new(read.take(MAX_REQUEST_BYTES));
    let response = match reader.read_line(&mut line).await {
        Ok(_) if !line.ends_with('\n') => Response::Error(ErrorReply::new(
            "invalid_request",
            "request must be one JSON line under 64 KiB",
        )),
        Ok(_) => match serde_json::from_str::<Request>(&line) {
            Ok(request) => handle(request, state).await,
            Err(e) => Response::Error(ErrorReply::new("invalid_request", e.to_string())),
        },
        Err(e) => {
            tracing::debug!(error = %e, "reading request failed");
            return;
        }
    };
    let mut out = serde_json::to_vec(&response).expect("responses always serialize");
    out.push(b'\n');
    if let Err(e) = write.write_all(&out).await {
        tracing::debug!(error = %e, "client went away before the reply");
    }
}

async fn handle(request: Request, state: &State) -> Response {
    let result = match request {
        Request::Status => Ok(Reply::Status(status(state))),
        Request::Screenshot(args) => screenshot(args, state).await.map(Reply::Screenshot),
        Request::RecordStart(args) => {
            state.recordings.start(args, state).await.map(Reply::RecordingStarted)
        }
        Request::RecordStop(args) => state.recordings.stop(args).await.map(Reply::RecordingSaved),
        Request::ListDisplays => library::displays(state).await.map(Reply::Displays),
        Request::ListCaptures(args) => library::list_captures(args, state).await.map(Reply::Captures),
        Request::ExtractFrames(args) => library::extract_frames(args, state).await.map(Reply::Frames),
    };
    match result {
        Ok(reply) => Response::Ok(reply),
        Err(e) => {
            tracing::info!(code = %e.code, message = %e.message, "request failed");
            Response::Error(e)
        }
    }
}

fn status(state: &State) -> Status {
    Status {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        pid: std::process::id(),
        uptime_secs: state.started.elapsed().as_secs(),
        captures_pending: state.pending.load(Ordering::SeqCst),
        recordings: state.recordings.status(),
    }
}

struct Pending<'a>(&'a AtomicUsize);

impl<'a> Pending<'a> {
    fn new(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Pending(counter)
    }
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn screenshot(
    args: ScreenshotArgs,
    state: &State,
) -> Result<pinakin_core::Capture, ErrorReply> {
    let _pending = Pending::new(&state.pending);
    let opts = &state.opts;

    let target = match (args.display, args.region) {
        (Some(_), Some(_)) => {
            return Err(ErrorReply::new(
                "invalid_request",
                "pass either a display or a region, not both",
            ));
        }
        (Some(name), None) => Target::Display(name),
        (None, Some(rect)) => Target::Region(rect),
        (None, None) => Target::Full,
    };
    if let Some(dir) = &args.dir
        && !dir.is_absolute()
    {
        return Err(ErrorReply::new("invalid_request", "dir must be an absolute path"));
    }

    // Read on every request, so edits take effect without a restart (5.5).
    let config = Config::load(&opts.config_path)?;

    let crop = if target == Target::Full {
        None
    } else {
        let source = opts.displays.clone();
        let displays = tokio::task::spawn_blocking(move || source.displays())
            .await
            .map_err(|e| ErrorReply::new("internal", e.to_string()))??;
        resolve_target(&target, &displays)?
    };

    let shot = ShotOptions {
        dir: args.dir.unwrap_or(config.output.screenshot_dir),
        format: args.format.unwrap_or(config.output.screenshot_format),
        crop,
        timeout: opts.portal_timeout,
    };

    let _turn = state.capture_lock.lock().await;
    let conn = connect_bus(opts.bus_address.as_deref()).await?;
    let capture = take_screenshot(&conn, &shot).await?;
    tracing::info!(path = %capture.path.display(), "screenshot saved");
    Ok(capture)
}

pub(crate) async fn connect_bus(address: Option<&str>) -> Result<zbus::Connection, ErrorReply> {
    let conn = match address {
        None => zbus::Connection::session().await,
        Some(addr) => match zbus::connection::Builder::address(addr) {
            Ok(builder) => builder.build().await,
            Err(e) => Err(e),
        },
    };
    conn.map_err(|e| pinakin_core::Error::NoSessionBus(e.to_string()).into())
}
