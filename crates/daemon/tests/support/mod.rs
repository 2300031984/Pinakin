//! Test support: a private D-Bus session bus, a mock portal with the
//! Screenshot and ScreenCast interfaces, and a mock notification server for
//! approval prompts.
//!
//! Shared by the daemon tests and the CLI tests (included there by path).

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use image::{Rgb, RgbImage};
use zbus::message::Header;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

/// A `dbus-daemon` on a private socket, killed on drop. It has no service
/// directories, so nothing (such as the real portal) is auto-activated.
pub struct PrivateBus {
    child: Child,
    pub address: String,
    _dir: tempfile::TempDir,
}

impl PrivateBus {
    pub fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bus.conf");
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir={}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>"#,
                dir.path().display()
            ),
        )
        .unwrap();

        let mut child = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon must be installed to run integration tests");
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let address = address.trim().to_owned();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        PrivateBus { child, address, _dir: dir }
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// How the mock portal answers a Screenshot request.
#[derive(Debug, Clone, Copy)]
pub enum Reply {
    /// Write a `width`x`height` PNG and answer with code 0 and its URI.
    Success { width: u32, height: u32 },
    /// Answer with the given non-zero response code (1 = cancelled, 2 = other).
    Code(u32),
    /// Never answer.
    Never,
}

/// Pixel at (x, y) of the mock image, so crops can be checked.
pub fn mock_pixel(x: u32, y: u32) -> Rgb<u8> {
    Rgb([(x % 256) as u8, (y % 256) as u8, 7])
}

#[derive(Default)]
pub struct Stats {
    /// (parent_window, interactive option) per call.
    pub calls: Mutex<Vec<(String, Option<bool>)>>,
    in_flight: AtomicUsize,
    /// Most requests the mock was handling at the same moment.
    pub max_in_flight: AtomicUsize,
}

struct MockScreenshot {
    reply: Reply,
    delay: Duration,
    out_dir: PathBuf,
    stats: Arc<Stats>,
    files: AtomicUsize,
}

#[zbus::interface(name = "org.freedesktop.portal.Screenshot")]
impl MockScreenshot {
    async fn screenshot(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        parent_window: String,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let interactive = options.get("interactive").and_then(|v| bool::try_from(v).ok());
        self.stats.calls.lock().unwrap().push((parent_window, interactive));
        let now = self.stats.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.stats.max_in_flight.fetch_max(now, Ordering::SeqCst);

        let token = options
            .get("handle_token")
            .and_then(|v| <&str>::try_from(v).ok())
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("handle_token missing".into()))?
            .to_owned();
        let sender = header.sender().unwrap().as_str().to_owned();
        let path = pinakin_core::portal::request_path(&sender, &token);

        let (code, uri) = match self.reply {
            Reply::Never => (None, None),
            Reply::Code(code) => (Some(code), None),
            Reply::Success { width, height } => {
                let n = self.files.fetch_add(1, Ordering::SeqCst);
                let file = self.out_dir.join(format!("Screenshot from mock {n}.png"));
                RgbImage::from_fn(width, height, mock_pixel)
                    .save_with_format(&file, image::ImageFormat::Png)
                    .unwrap();
                // Percent-encode spaces so the client's URI decoding is exercised.
                let uri = format!("file://{}", file.display().to_string().replace(' ', "%20"));
                (Some(0), Some(uri))
            }
        };

        // Answer asynchronously, after the method reply, like a real portal.
        let conn = conn.clone();
        let stats = self.stats.clone();
        let delay = self.delay;
        let signal_path = path.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let Some(code) = code else { return };
            let mut results: HashMap<&str, Value<'_>> = HashMap::new();
            if let Some(uri) = &uri {
                results.insert("uri", Value::from(uri.as_str()));
            }
            stats.in_flight.fetch_sub(1, Ordering::SeqCst);
            conn.emit_signal(
                None::<&str>,
                signal_path.as_str(),
                "org.freedesktop.portal.Request",
                "Response",
                &(code, results),
            )
            .await
            .unwrap();
        });

        Ok(OwnedObjectPath::try_from(path).unwrap())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }
}

/// How the mock ScreenCast portal answers `Start`.
#[derive(Debug, Clone)]
pub enum Cast {
    /// Share one monitor stream with these properties.
    Share { position: Option<(i32, i32)>, size: Option<(i32, i32)> },
    /// Answer `Start` with this non-zero code (1 = cancelled, 2 = other).
    Code(u32),
    /// Never answer `Start`, like a picker nobody uses.
    NeverStart,
}

impl Cast {
    pub fn monitor(x: i32, y: i32, w: i32, h: i32) -> Cast {
        Cast::Share { position: Some((x, y)), size: Some((w, h)) }
    }
}

/// (types, multiple, persist_mode, cursor_mode) passed to SelectSources.
pub type SelectOptions = (Option<u32>, Option<bool>, Option<u32>, Option<u32>);

#[derive(Default)]
pub struct CastStats {
    /// Method names, in call order.
    pub calls: Mutex<Vec<String>>,
    /// The `restore_token` passed to each SelectSources call.
    pub restore_tokens: Mutex<Vec<Option<String>>>,
    /// (types, multiple, persist_mode, cursor_mode) of each SelectSources call.
    pub selects: Mutex<Vec<SelectOptions>>,
    /// Session paths created, and the ones closed by the client.
    pub sessions: Mutex<Vec<String>>,
    pub closed: Mutex<Vec<String>>,
    tokens_issued: AtomicUsize,
}

fn request_path_for(header: &Header<'_>, options: &HashMap<String, OwnedValue>) -> zbus::fdo::Result<String> {
    let token = options
        .get("handle_token")
        .and_then(|v| <&str>::try_from(v).ok())
        .ok_or_else(|| zbus::fdo::Error::InvalidArgs("handle_token missing".into()))?;
    let sender = header.sender().unwrap().as_str().to_owned();
    Ok(pinakin_core::portal::request_path(&sender, token))
}

/// Emits `Response(code, results)` on `path` after `delay`.
fn respond_later(
    conn: &zbus::Connection,
    path: String,
    delay: Duration,
    code: u32,
    results: HashMap<String, OwnedValue>,
) {
    let conn = conn.clone();
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        conn.emit_signal(
            None::<&str>,
            path.as_str(),
            "org.freedesktop.portal.Request",
            "Response",
            &(code, results),
        )
        .await
        .unwrap();
    });
}

fn owned(v: Value<'_>) -> OwnedValue {
    v.try_to_owned().unwrap()
}

struct MockSession {
    path: String,
    stats: Arc<CastStats>,
}

#[zbus::interface(name = "org.freedesktop.portal.Session")]
impl MockSession {
    async fn close(&self) {
        self.stats.closed.lock().unwrap().push(self.path.clone());
    }
}

struct MockScreenCast {
    cast: Cast,
    delay: Duration,
    stats: Arc<CastStats>,
}

#[zbus::interface(name = "org.freedesktop.portal.ScreenCast")]
impl MockScreenCast {
    async fn create_session(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        self.stats.calls.lock().unwrap().push("CreateSession".into());
        let path = request_path_for(&header, &options)?;
        let session_token = options
            .get("session_handle_token")
            .and_then(|v| <&str>::try_from(v).ok())
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("session_handle_token missing".into()))?;
        let sender = header.sender().unwrap().as_str().trim_start_matches(':').replace('.', "_");
        let session = format!("/org/freedesktop/portal/desktop/session/{sender}/{session_token}");
        conn.object_server()
            .at(session.as_str(), MockSession { path: session.clone(), stats: self.stats.clone() })
            .await?;
        self.stats.sessions.lock().unwrap().push(session.clone());

        let mut results = HashMap::new();
        results.insert("session_handle".to_owned(), owned(Value::from(session.as_str())));
        respond_later(conn, path.clone(), self.delay, 0, results);
        Ok(OwnedObjectPath::try_from(path).unwrap())
    }

    async fn select_sources(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        _session: OwnedObjectPath,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        self.stats.calls.lock().unwrap().push("SelectSources".into());
        let token = options.get("restore_token").and_then(|v| <&str>::try_from(v).ok()).map(str::to_owned);
        self.stats.restore_tokens.lock().unwrap().push(token);
        let get_u32 = |k: &str| options.get(k).and_then(|v| u32::try_from(v).ok());
        let multiple = options.get("multiple").and_then(|v| bool::try_from(v).ok());
        self.stats.selects.lock().unwrap().push((
            get_u32("types"),
            multiple,
            get_u32("persist_mode"),
            get_u32("cursor_mode"),
        ));
        let path = request_path_for(&header, &options)?;
        respond_later(conn, path.clone(), self.delay, 0, HashMap::new());
        Ok(OwnedObjectPath::try_from(path).unwrap())
    }

    async fn start(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        _session: OwnedObjectPath,
        _parent_window: String,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        self.stats.calls.lock().unwrap().push("Start".into());
        let path = request_path_for(&header, &options)?;
        match &self.cast {
            Cast::Code(code) => respond_later(conn, path.clone(), self.delay, *code, HashMap::new()),
            Cast::NeverStart => {}
            Cast::Share { position, size } => {
                let mut props: HashMap<&str, Value<'_>> = HashMap::new();
                if let Some(p) = position {
                    props.insert("position", Value::from(*p));
                }
                if let Some(s) = size {
                    props.insert("size", Value::from(*s));
                }
                props.insert("source_type", Value::from(1u32));
                let n = self.stats.tokens_issued.fetch_add(1, Ordering::SeqCst) + 1;
                let mut results = HashMap::new();
                results.insert("streams".to_owned(), owned(Value::from(vec![(42u32, props)])));
                results.insert("restore_token".to_owned(), owned(Value::from(format!("token-{n}"))));
                respond_later(conn, path.clone(), self.delay, 0, results);
            }
        }
        Ok(OwnedObjectPath::try_from(path).unwrap())
    }

    async fn open_pipe_wire_remote(
        &self,
        _session: OwnedObjectPath,
        _options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<zbus::zvariant::OwnedFd> {
        self.stats.calls.lock().unwrap().push("OpenPipeWireRemote".into());
        let file = std::fs::File::open("/dev/null").unwrap();
        Ok(std::os::fd::OwnedFd::from(file).into())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        5
    }

    /// Hidden, embedded and metadata.
    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        7
    }
}

/// A running mock portal, owning `org.freedesktop.portal.Desktop` on a bus.
pub struct MockPortal {
    conn: zbus::Connection,
    pub stats: Arc<Stats>,
    pub cast: Arc<CastStats>,
    pub out_dir: PathBuf,
}

impl MockPortal {
    pub async fn start(bus: &PrivateBus, reply: Reply, out_dir: &Path) -> Self {
        Self::start_with_delay(bus, reply, out_dir, Duration::from_millis(20)).await
    }

    /// Like [`MockPortal::start`], answering each request after `delay`.
    pub async fn start_with_delay(bus: &PrivateBus, reply: Reply, out_dir: &Path, delay: Duration) -> Self {
        Self::start_full(bus, reply, Cast::monitor(0, 0, 320, 200), out_dir, delay).await
    }

    /// A portal whose ScreenCast `Start` answers with `cast`.
    pub async fn with_cast(bus: &PrivateBus, cast: Cast, out_dir: &Path) -> Self {
        let reply = Reply::Success { width: 320, height: 200 };
        Self::start_full(bus, reply, cast, out_dir, Duration::from_millis(20)).await
    }

    pub async fn start_full(
        bus: &PrivateBus,
        reply: Reply,
        cast: Cast,
        out_dir: &Path,
        delay: Duration,
    ) -> Self {
        let stats = Arc::new(Stats::default());
        let cast_stats = Arc::new(CastStats::default());
        let conn = zbus::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .name("org.freedesktop.portal.Desktop")
            .unwrap()
            .serve_at(
                "/org/freedesktop/portal/desktop",
                MockScreenshot {
                    reply,
                    delay,
                    out_dir: out_dir.to_owned(),
                    stats: stats.clone(),
                    files: AtomicUsize::new(0),
                },
            )
            .unwrap()
            .serve_at(
                "/org/freedesktop/portal/desktop",
                MockScreenCast { cast, delay, stats: cast_stats.clone() },
            )
            .unwrap()
            .build()
            .await
            .unwrap();
        MockPortal { conn, stats, cast: cast_stats, out_dir: out_dir.to_owned() }
    }

    /// Emits `Closed` on every session, as when the compositor goes away.
    pub async fn close_sessions(&self) {
        let sessions = self.cast.sessions.lock().unwrap().clone();
        for path in sessions {
            let details: HashMap<&str, Value<'_>> = HashMap::new();
            self.conn
                .emit_signal(
                    None::<&str>,
                    path.as_str(),
                    "org.freedesktop.portal.Session",
                    "Closed",
                    &(details,),
                )
                .await
                .unwrap();
        }
    }

    pub fn cast_calls(&self) -> Vec<String> {
        self.cast.calls.lock().unwrap().clone()
    }

    pub fn restore_tokens_seen(&self) -> Vec<Option<String>> {
        self.cast.restore_tokens.lock().unwrap().clone()
    }

    pub fn closed_sessions(&self) -> usize {
        self.cast.closed.lock().unwrap().len()
    }

    pub fn calls(&self) -> Vec<(String, Option<bool>)> {
        self.stats.calls.lock().unwrap().clone()
    }

    pub fn max_in_flight(&self) -> usize {
        self.stats.max_in_flight.load(Ordering::SeqCst)
    }
}

/// How the mock notification server answers an approval prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The user clicks Allow.
    Allow,
    /// The user clicks Deny.
    Deny,
    /// The user dismisses the notification.
    Dismiss,
    /// Allow, from a server that sends NotificationClosed before
    /// ActionInvoked.
    AllowClosingFirst,
    /// Nobody answers.
    Ignore,
}

#[derive(Default)]
pub struct Prompts {
    /// (summary, body, actions) of each notification shown.
    pub shown: Mutex<Vec<(String, String, Vec<String>)>>,
    /// Ids passed to `CloseNotification`.
    pub closed: Mutex<Vec<u32>>,
}

struct MockNotify {
    answer: Arc<Mutex<Answer>>,
    actions: bool,
    prompts: Arc<Prompts>,
    next: AtomicU32,
}

const NOTIFY_PATH: &str = "/org/freedesktop/Notifications";
const NOTIFY_INTERFACE: &str = "org.freedesktop.Notifications";

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl MockNotify {
    fn get_capabilities(&self) -> Vec<String> {
        let mut caps = vec!["body".to_owned()];
        if self.actions {
            caps.push("actions".to_owned());
        }
        caps
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("mock".into(), "pinakin-tests".into(), "1".into(), "1.2".into())
    }

    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        _app_name: String,
        _replaces_id: u32,
        _app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        _hints: HashMap<String, OwnedValue>,
        _expire_timeout: i32,
    ) -> u32 {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        self.prompts.shown.lock().unwrap().push((summary, body, actions));
        let answer = *self.answer.lock().unwrap();
        let conn = conn.clone();
        // Answer after the method reply, as a person would.
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let emit = async |name: &str, body: &(u32, &str)| {
                conn.emit_signal(None::<&str>, NOTIFY_PATH, NOTIFY_INTERFACE, name, body).await.unwrap();
            };
            let closed = async |reason: u32| {
                conn.emit_signal(
                    None::<&str>,
                    NOTIFY_PATH,
                    NOTIFY_INTERFACE,
                    "NotificationClosed",
                    &(id, reason),
                )
                .await
                .unwrap();
            };
            match answer {
                Answer::Allow => {
                    emit("ActionInvoked", &(id, "allow")).await;
                    closed(3).await;
                }
                Answer::Deny => {
                    emit("ActionInvoked", &(id, "deny")).await;
                    closed(3).await;
                }
                Answer::Dismiss => closed(2).await,
                Answer::AllowClosingFirst => {
                    closed(3).await;
                    tokio::time::sleep(Duration::from_millis(30)).await;
                    emit("ActionInvoked", &(id, "allow")).await;
                }
                Answer::Ignore => {}
            }
        });
        id
    }

    fn close_notification(&self, id: u32) {
        self.prompts.closed.lock().unwrap().push(id);
    }
}

/// A running mock notification server, owning `org.freedesktop.Notifications`.
pub struct MockNotifications {
    _conn: zbus::Connection,
    answer: Arc<Mutex<Answer>>,
    pub prompts: Arc<Prompts>,
}

impl MockNotifications {
    /// A server with action buttons that answers every prompt with `answer`.
    pub async fn start(bus: &PrivateBus, answer: Answer) -> Self {
        Self::start_full(bus, answer, true).await
    }

    /// A server that can't show buttons.
    pub async fn without_actions(bus: &PrivateBus) -> Self {
        Self::start_full(bus, Answer::Ignore, false).await
    }

    async fn start_full(bus: &PrivateBus, answer: Answer, actions: bool) -> Self {
        let answer = Arc::new(Mutex::new(answer));
        let prompts = Arc::new(Prompts::default());
        let conn = zbus::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .name("org.freedesktop.Notifications")
            .unwrap()
            .serve_at(
                NOTIFY_PATH,
                MockNotify {
                    answer: answer.clone(),
                    actions,
                    prompts: prompts.clone(),
                    next: AtomicU32::new(0),
                },
            )
            .unwrap()
            .build()
            .await
            .unwrap();
        MockNotifications { _conn: conn, answer, prompts }
    }

    pub fn set_answer(&self, answer: Answer) {
        *self.answer.lock().unwrap() = answer;
    }

    pub fn shown(&self) -> Vec<(String, String, Vec<String>)> {
        self.prompts.shown.lock().unwrap().clone()
    }

    pub fn closed(&self) -> Vec<u32> {
        self.prompts.closed.lock().unwrap().clone()
    }
}
