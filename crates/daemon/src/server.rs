//! The daemon: a Unix socket server that owns all portal access.

use std::fs::{self, DirBuilder, File, Permissions};
use std::future::Future;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use pinakin_core::geometry::resolve_target;
use pinakin_core::screenshot::PORTAL_TIMEOUT;
use pinakin_core::{Config, Display, ShotOptions, Target, take_screenshot};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Mutex;

use crate::approval::Approvals;
use crate::audit::{self, AuditLog};
use crate::protocol::{
    Activity, ActivityKind, Client, Envelope, ErrorReply, MAX_REQUEST_BYTES, PrivateArgs, PrivateState,
    Reply, Request, Response, ScreenshotArgs, Status, StopArgs, describe_target,
};
use crate::recording::{Recordings, VideoSource};
use crate::{consent, library, select};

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
    /// The audit log; `None` keeps none.
    pub audit_log: Option<PathBuf>,
    /// Agents allowed under `ask-once`; `None` remembers none.
    pub approvals: Option<PathBuf>,
    /// How long an approval prompt waits for the user.
    pub approval_timeout: Duration,
    /// How long a frozen frame for a selection lives unsaved (D98).
    pub frozen_ttl: Duration,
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
            audit_log: AuditLog::default_path(),
            approvals: Approvals::default_path(),
            approval_timeout: crate::approval::APPROVAL_TIMEOUT,
            frozen_ttl: Duration::from_secs(crate::protocol::FROZEN_TTL_SECS),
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
    pub(crate) capture_lock: Mutex<()>,
    pub(crate) pending: AtomicUsize,
    pub(crate) recordings: Recordings,
    private: AtomicBool,
    pub(crate) approvals: Approvals,
    audit: AuditLog,
    /// Screenshots being taken, for the indicator.
    shots: StdMutex<Vec<(u64, Activity)>>,
    next_shot: AtomicU64,
    /// The frozen frame of a selection in progress (D98).
    pub(crate) frozen: select::Slot,
    pub(crate) next_frozen: AtomicU64,
}

impl State {
    pub(crate) fn private_mode(&self) -> bool {
        self.private.load(Ordering::SeqCst)
    }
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
    let listener =
        UnixListener::bind(&socket_path).map_err(io_err(format!("binding {}", socket_path.display())))?;
    fs::set_permissions(&socket_path, Permissions::from_mode(0o600))
        .map_err(io_err(format!("securing {}", socket_path.display())))?;

    // Frames for selections don't outlive the daemon that took them.
    select::sweep(dir);

    // The config's private_mode is the state at start (5.5).
    let private = match Config::load(&opts.config_path) {
        Ok(c) => c.privacy.private_mode,
        Err(e) => {
            tracing::warn!(error = %e, "config is invalid; private mode starts off");
            false
        }
    };
    tracing::info!(socket = %socket_path.display(), private, "daemon listening");
    Ok(Started::Ready(Daemon {
        listener,
        socket_path,
        state: Arc::new(State {
            approvals: Approvals::new(opts.approvals.clone(), opts.approval_timeout),
            audit: AuditLog::new(opts.audit_log.clone()),
            opts,
            started: Instant::now(),
            capture_lock: Mutex::new(()),
            pending: AtomicUsize::new(0),
            recordings: Recordings::default(),
            private: AtomicBool::new(private),
            shots: StdMutex::new(Vec::new()),
            next_shot: AtomicU64::new(0),
            frozen: Arc::default(),
            next_frozen: AtomicU64::new(0),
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
        select::drop_frame(&self.state.frozen);
        let _ = fs::remove_file(&self.socket_path);
        tracing::info!("daemon stopped");
    }
}

async fn serve(stream: UnixStream, state: &State) {
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    let mut reader = BufReader::new(read.take(MAX_REQUEST_BYTES));
    let response = match reader.read_line(&mut line).await {
        Ok(_) if !line.ends_with('\n') => {
            Response::Error(ErrorReply::new("invalid_request", "request must be one JSON line under 64 KiB"))
        }
        Ok(_) => match serde_json::from_str::<Envelope>(&line) {
            Ok(envelope) => handle(envelope, state).await,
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

async fn handle(envelope: Envelope, state: &State) -> Response {
    let Envelope { client, request } = envelope;
    let audited = audit::is_audited(&client, &request).then(|| request.clone());
    let result = match consent::check(&client, &request, state).await {
        Ok(()) => dispatch(&client, request, state).await,
        Err(e) => Err(e),
    };
    if let Some(request) = audited {
        let keep_days = Config::load(&state.opts.config_path)
            .map(|c| c.privacy.audit_log_days)
            .unwrap_or_else(|_| pinakin_core::config::Privacy::default().audit_log_days);
        let entry = audit::Entry::new(chrono::Local::now(), &client, &request, &result);
        state.audit.record(entry, keep_days).await;
    }
    match result {
        Ok(reply) => Response::Ok(reply),
        Err(e) => {
            tracing::info!(code = %e.code, message = %e.message, client = %client.name, "request failed");
            Response::Error(e)
        }
    }
}

async fn dispatch(client: &Client, request: Request, state: &State) -> Result<Reply, ErrorReply> {
    match request {
        Request::Status => Ok(Reply::Status(status(state))),
        Request::Screenshot(args) => screenshot(args, client, state).await.map(Reply::Screenshot),
        Request::RecordStart(args) => {
            state.recordings.start(args, client, state).await.map(Reply::RecordingStarted)
        }
        Request::RecordStop(args) => state.recordings.stop(args).await.map(Reply::RecordingSaved),
        Request::ListDisplays => library::displays(state).await.map(Reply::Displays),
        Request::ListCaptures(args) => library::list_captures(args, state).await.map(Reply::Captures),
        Request::ExtractFrames(args) => library::extract_frames(args, state).await.map(Reply::Frames),
        Request::SetPrivateMode(args) => Ok(Reply::PrivateMode(set_private(args, state).await)),
        Request::SelectFreeze => select::freeze(client, state).await.map(Reply::Frozen),
        Request::SelectSave(args) => select::save(args, client, state).await.map(Reply::Screenshot),
        Request::SelectDiscard(args) => Ok(Reply::Discarded { removed: select::discard(&args, state) }),
    }
}

/// Switches private mode. Switching it on stops any recording first.
async fn set_private(args: PrivateArgs, state: &State) -> PrivateState {
    let on = match args.on {
        Some(on) => {
            state.private.store(on, Ordering::SeqCst);
            on
        }
        None => !state.private.fetch_xor(true, Ordering::SeqCst),
    };
    tracing::info!(on, "private mode switched");
    if on && select::drop_frame(&state.frozen) {
        tracing::info!("private mode dropped the frozen frame of a selection");
    }
    let stopped = if on {
        match state.recordings.stop(StopArgs::default()).await {
            Ok(saved) => Some(saved),
            Err(e) if e.code == "not_recording" => None,
            Err(e) => {
                tracing::warn!(code = %e.code, "the recording failed as private mode stopped it");
                None
            }
        }
    } else {
        None
    };
    PrivateState { on, stopped }
}

fn status(state: &State) -> Status {
    let mut active: Vec<Activity> = state.shots.lock().unwrap().iter().map(|(_, a)| a.clone()).collect();
    active.extend(state.recordings.activity());
    Status {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        pid: std::process::id(),
        uptime_secs: state.started.elapsed().as_secs(),
        captures_pending: state.pending.load(Ordering::SeqCst),
        recordings: state.recordings.status(),
        private_mode: state.private_mode(),
        active,
    }
}

/// Lists a screenshot in `status` while it is being taken.
pub(crate) struct Shooting<'a> {
    state: &'a State,
    id: u64,
}

impl<'a> Shooting<'a> {
    pub(crate) fn new(state: &'a State, activity: Activity) -> Self {
        let id = state.next_shot.fetch_add(1, Ordering::SeqCst);
        state.shots.lock().unwrap().push((id, activity));
        Shooting { state, id }
    }
}

impl Drop for Shooting<'_> {
    fn drop(&mut self) {
        self.state.shots.lock().unwrap().retain(|(id, _)| *id != self.id);
    }
}

pub(crate) struct Pending<'a>(&'a AtomicUsize);

impl<'a> Pending<'a> {
    pub(crate) fn new(counter: &'a AtomicUsize) -> Self {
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
    client: &Client,
    state: &State,
) -> Result<pinakin_core::Capture, ErrorReply> {
    let _pending = Pending::new(&state.pending);
    let opts = &state.opts;
    let activity = Activity {
        kind: ActivityKind::Screenshot,
        client: client.clone(),
        target: describe_target(args.display.as_deref(), args.region.as_ref(), false),
    };

    let target = match (args.display, args.region) {
        (Some(_), Some(_)) => {
            return Err(ErrorReply::new("invalid_request", "pass either a display or a region, not both"));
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
    // Private mode may have come on while this request waited.
    if state.private_mode() {
        return Err(consent::private_mode_error());
    }
    let _shooting = Shooting::new(state, activity);
    let conn = connect_bus(opts.bus_address.as_deref()).await?;
    let capture = take_screenshot(&conn, &shot).await?;
    if state.private_mode() {
        let _ = fs::remove_file(&capture.path);
        return Err(consent::private_mode_error());
    }
    tracing::info!(path = %capture.path.display(), client = %client.name, "screenshot saved");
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
