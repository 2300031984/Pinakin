//! `org.freedesktop.portal.ScreenCast`: a session that shares one monitor as a
//! PipeWire stream, plus the restore tokens that let a later session skip the
//! portal's picker dialog (5.4).

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use zbus::Connection;
use zbus::proxy::SignalStream;
use zbus::zvariant::{self, ObjectPath, OwnedObjectPath, OwnedValue, Value};

use crate::error::{Error, Result};
use crate::geometry::Rect;
use crate::portal::{self, PORTAL_BUS_NAME, Results};

pub const SCREENCAST_INTERFACE: &str = "org.freedesktop.portal.ScreenCast";
pub const SESSION_INTERFACE: &str = "org.freedesktop.portal.Session";

/// `types` bit for monitors. Windows are not supported (R4).
const SOURCE_MONITOR: u32 = 1;
/// `persist_mode`: keep the permission until the user revokes it.
const PERSIST_UNTIL_REVOKED: u32 = 2;
/// `cursor_mode`: the compositor draws the cursor into the frames.
pub const CURSOR_EMBEDDED: u32 = 2;

/// How long `Start` may take. It shows the picker dialog, so it waits on a
/// person rather than a program (O6).
pub const PICKER_TIMEOUT: Duration = Duration::from_secs(120);

/// The stream the portal shares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    /// PipeWire node id.
    pub node_id: u32,
    /// Position in compositor coordinates, if the portal reports it.
    pub position: Option<(i32, i32)>,
    /// Size in compositor coordinates, if the portal reports it.
    pub size: Option<(i32, i32)>,
}

impl Stream {
    /// Whether the portal identifies this stream as the expected monitor.
    pub fn matches(&self, expected: &Rect) -> bool {
        let position_ok = self.position == Some((expected.x, expected.y));
        let size_ok = self
            .size
            .is_some_and(|s| i64::from(s.0) == i64::from(expected.width) && i64::from(s.1) == i64::from(expected.height));
        position_ok && size_ok
    }
}

/// An open ScreenCast session. Close it with [`Session::close`].
pub struct Session {
    conn: Connection,
    handle: OwnedObjectPath,
    closed: Option<SignalStream<'static>>,
}

/// A started session and what it shares.
pub struct Started {
    pub session: Session,
    pub stream: Stream,
    /// Token to pass next time to skip the picker, if the portal gave one.
    pub restore_token: Option<String>,
}

/// Timeouts for [`start`].
#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    /// For each portal step but `Start` (R8).
    pub request: Duration,
    /// For `Start`, which may show the picker.
    pub picker: Duration,
}

/// Creates a session, asks for one monitor (restoring `restore_token`'s
/// choice if possible) with the cursor drawn in when the portal can, and
/// starts it.
pub async fn start(conn: &Connection, restore_token: Option<&str>, timeouts: Timeouts) -> Result<Started> {
    let timeout = timeouts.request;
    let session_token = portal::new_token();
    let results = portal::request(conn, timeout, |token| {
        let session_token = session_token.clone();
        async move {
            let proxy = portal::portal_proxy(conn, SCREENCAST_INTERFACE).await?;
            let mut options: HashMap<&str, Value<'_>> = HashMap::new();
            options.insert("handle_token", Value::from(token.as_str()));
            options.insert("session_handle_token", Value::from(session_token.as_str()));
            tracing::debug!("calling ScreenCast.CreateSession");
            proxy
                .call("CreateSession", &(options,))
                .await
                .map_err(|e| Error::PortalUnavailable(e.to_string()))
        }
    })
    .await?;
    let handle = session_handle(&results)?;

    // Subscribe before anything else can close it.
    let closed = closed_signal(conn, &handle).await;
    let mut session = Session { conn: conn.clone(), handle, closed };

    match select_and_start(conn, &session.handle, restore_token, timeouts).await {
        Ok((stream, restore_token)) => Ok(Started { session, stream, restore_token }),
        Err(e) => {
            session.close().await;
            session.closed = None;
            Err(e)
        }
    }
}

async fn select_and_start(
    conn: &Connection,
    session: &OwnedObjectPath,
    restore_token: Option<&str>,
    timeouts: Timeouts,
) -> Result<(Stream, Option<String>)> {
    let cursor_mode = cursor_mode(conn).await;
    portal::request(conn, timeouts.request, |token| async move {
        let proxy = portal::portal_proxy(conn, SCREENCAST_INTERFACE).await?;
        let mut options: HashMap<&str, Value<'_>> = HashMap::new();
        options.insert("handle_token", Value::from(token.as_str()));
        options.insert("types", Value::from(SOURCE_MONITOR));
        options.insert("multiple", Value::from(false));
        options.insert("persist_mode", Value::from(PERSIST_UNTIL_REVOKED));
        if let Some(mode) = cursor_mode {
            options.insert("cursor_mode", Value::from(mode));
        }
        if let Some(restore) = restore_token {
            options.insert("restore_token", Value::from(restore));
        }
        tracing::debug!(restoring = restore_token.is_some(), "calling ScreenCast.SelectSources");
        proxy
            .call("SelectSources", &(session, options))
            .await
            .map_err(|e| Error::PortalUnavailable(e.to_string()))
    })
    .await?;

    let results = portal::request(conn, timeouts.picker, |token| async move {
        let proxy = portal::portal_proxy(conn, SCREENCAST_INTERFACE).await?;
        let mut options: HashMap<&str, Value<'_>> = HashMap::new();
        options.insert("handle_token", Value::from(token.as_str()));
        tracing::debug!("calling ScreenCast.Start");
        proxy
            .call("Start", &(session, "", options))
            .await
            .map_err(|e| Error::PortalUnavailable(e.to_string()))
    })
    .await?;

    let stream = parse_streams(&results)?;
    let restore_token = results
        .get("restore_token")
        .and_then(|v| <&str>::try_from(v).ok())
        .map(str::to_owned);
    Ok((stream, restore_token))
}

/// [`CURSOR_EMBEDDED`] if the portal offers it, else `None` (its default,
/// usually hidden). Older portals have no `AvailableCursorModes`.
async fn cursor_mode(conn: &Connection) -> Option<u32> {
    let proxy = portal::portal_proxy(conn, SCREENCAST_INTERFACE).await.ok()?;
    match proxy.get_property::<u32>("AvailableCursorModes").await {
        Ok(modes) => {
            tracing::debug!(modes, "available cursor modes");
            pick_cursor_mode(modes)
        }
        Err(e) => {
            tracing::debug!(error = %e, "no AvailableCursorModes; leaving the cursor to the portal");
            None
        }
    }
}

/// The cursor mode to ask for, given the portal's `AvailableCursorModes`.
pub fn pick_cursor_mode(available: u32) -> Option<u32> {
    (available & CURSOR_EMBEDDED != 0).then_some(CURSOR_EMBEDDED)
}

fn session_handle(results: &Results) -> Result<OwnedObjectPath> {
    let value = results
        .get("session_handle")
        .ok_or_else(|| Error::PortalProtocol("CreateSession response has no session_handle".into()))?;
    // The spec says `s`; some backends send `o`.
    let path = match &**value {
        Value::Str(s) => ObjectPath::try_from(s.as_str()).map(|p| p.into()),
        Value::ObjectPath(p) => Ok(p.clone().into()),
        other => {
            return Err(Error::PortalProtocol(format!(
                "session_handle has type {}",
                other.value_signature()
            )));
        }
    };
    path.map_err(|e| Error::PortalProtocol(format!("bad session_handle: {e}")))
}

/// Reads the single stream from a `Start` response.
pub fn parse_streams(results: &Results) -> Result<Stream> {
    let value = results
        .get("streams")
        .ok_or_else(|| Error::PortalProtocol("Start response has no streams".into()))?;
    let streams: Vec<(u32, HashMap<String, OwnedValue>)> = value
        .try_clone()
        .map_err(|e| Error::PortalProtocol(e.to_string()))?
        .try_into()
        .map_err(|e: zvariant::Error| Error::PortalProtocol(format!("bad streams: {e}")))?;
    let (node_id, props) = streams
        .into_iter()
        .next()
        .ok_or_else(|| Error::PortalProtocol("the portal shared no stream".into()))?;
    let pair = |key: &str| -> Option<(i32, i32)> {
        let v = props.get(key)?;
        <(i32, i32)>::try_from(v.try_clone().ok()?).ok()
    };
    Ok(Stream { node_id, position: pair("position"), size: pair("size") })
}

async fn closed_signal(conn: &Connection, handle: &OwnedObjectPath) -> Option<SignalStream<'static>> {
    let subscribe = async {
        let proxy = zbus::Proxy::new(
            conn,
            PORTAL_BUS_NAME,
            ObjectPath::from(handle.clone()),
            SESSION_INTERFACE,
        )
        .await?;
        proxy.receive_signal("Closed").await
    };
    match subscribe.await {
        Ok(stream) => Some(stream),
        Err(e) => {
            tracing::warn!(error = %e, "cannot watch the ScreenCast session for closing");
            None
        }
    }
}

impl Session {
    /// The PipeWire connection for this session's stream.
    pub async fn open_pipewire_remote(&self, timeout: Duration) -> Result<OwnedFd> {
        let call = async {
            let proxy = portal::portal_proxy(&self.conn, SCREENCAST_INTERFACE).await?;
            let options: HashMap<&str, Value<'_>> = HashMap::new();
            let fd: zvariant::OwnedFd = proxy
                .call("OpenPipeWireRemote", &(&self.handle, options))
                .await
                .map_err(|e| Error::PortalUnavailable(e.to_string()))?;
            Ok(OwnedFd::from(fd))
        };
        tokio::time::timeout(timeout, call)
            .await
            .map_err(|_| Error::PortalTimeout(timeout.as_secs()))?
    }

    /// Resolves when the portal or compositor closes the session. Never
    /// resolves if the `Closed` signal could not be watched.
    pub async fn closed(&mut self) {
        use futures_util::StreamExt;
        match self.closed.as_mut() {
            Some(stream) => {
                stream.next().await;
            }
            None => std::future::pending().await,
        }
    }

    /// Closes the session (best effort).
    pub async fn close(&self) {
        portal::close_object(&self.conn, self.handle.as_str(), SESSION_INTERFACE).await;
    }
}

/// Restore tokens on disk, one per key (a display name, or [`ANY_DISPLAY`]).
///
/// Stored as JSON in a user-only file. A missing or unreadable file means no
/// tokens; tokens are a convenience, so errors are logged, not returned.
pub struct TokenStore {
    path: PathBuf,
}

/// Key for "whichever monitor the user picks".
pub const ANY_DISPLAY: &str = "*";

impl TokenStore {
    pub fn new(path: PathBuf) -> Self {
        TokenStore { path }
    }

    /// `$XDG_STATE_HOME/pinakin/restore-tokens.json`.
    pub fn default_path() -> Option<PathBuf> {
        dirs::state_dir().map(|d| d.join("pinakin").join("restore-tokens.json"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read(&self) -> BTreeMap<String, String> {
        match fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                tracing::warn!(path = %self.path.display(), error = %e, "ignoring bad token file");
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        }
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.read().remove(key)
    }

    /// Stores `token` for `key`, or removes the key when `token` is `None`.
    pub fn set(&self, key: &str, token: Option<&str>) {
        let mut tokens = self.read();
        match token {
            Some(t) => tokens.insert(key.to_owned(), t.to_owned()),
            None => tokens.remove(key),
        };
        if let Err(e) = self.write(&tokens) {
            tracing::warn!(path = %self.path.display(), error = %e, "could not save restore token");
        }
    }

    fn write(&self, tokens: &BTreeMap<String, String>) -> std::io::Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let tmp = self.path.with_extension("json.tmp");
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(serde_json::to_string_pretty(tokens)?.as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    fn owned(v: Value<'_>) -> OwnedValue {
        v.try_to_owned().unwrap()
    }

    #[test]
    fn stream_matches_requires_both_properties() {
        let full = Stream { node_id: 1, position: Some((1920, 0)), size: Some((2560, 1440)) };
        assert!(full.matches(&rect(1920, 0, 2560, 1440)));
        assert!(!full.matches(&rect(0, 0, 2560, 1440)));
        assert!(!full.matches(&rect(1920, 0, 1920, 1080)));

        let size_only = Stream { node_id: 1, position: None, size: Some((1920, 1080)) };
        assert!(!size_only.matches(&rect(5, 5, 1920, 1080)));
        let position_only = Stream { node_id: 1, position: Some((0, 0)), size: None };
        assert!(!position_only.matches(&rect(0, 0, 1920, 1080)));
        let nothing = Stream { node_id: 1, position: None, size: None };
        assert!(!nothing.matches(&rect(0, 0, 1, 1)));
    }

    #[test]
    fn parses_the_first_stream() {
        let mut props: HashMap<&str, Value<'_>> = HashMap::new();
        props.insert("position", Value::from((10i32, 20i32)));
        props.insert("size", Value::from((1280i32, 720i32)));
        props.insert("source_type", Value::from(1u32));
        let streams = vec![(42u32, props)];
        let mut results = Results::new();
        results.insert("streams".into(), owned(Value::from(streams)));

        let s = parse_streams(&results).unwrap();
        assert_eq!(s, Stream { node_id: 42, position: Some((10, 20)), size: Some((1280, 720)) });
    }

    #[test]
    fn missing_or_empty_streams_are_protocol_errors() {
        assert_eq!(parse_streams(&Results::new()).unwrap_err().code(), "portal_protocol");
        let mut results = Results::new();
        let empty: Vec<(u32, HashMap<&str, Value<'_>>)> = Vec::new();
        results.insert("streams".into(), owned(Value::from(empty)));
        assert_eq!(parse_streams(&results).unwrap_err().code(), "portal_protocol");
    }

    #[test]
    fn session_handle_accepts_string_or_path() {
        let mut r = Results::new();
        r.insert("session_handle".into(), owned(Value::from("/org/x/session/1")));
        assert_eq!(session_handle(&r).unwrap().as_str(), "/org/x/session/1");
        let mut r = Results::new();
        r.insert(
            "session_handle".into(),
            owned(Value::from(ObjectPath::try_from("/org/x/session/2").unwrap())),
        );
        assert_eq!(session_handle(&r).unwrap().as_str(), "/org/x/session/2");
        assert!(session_handle(&Results::new()).is_err());
    }

    #[test]
    fn cursor_is_embedded_only_when_offered() {
        assert_eq!(pick_cursor_mode(1 | 2 | 4), Some(CURSOR_EMBEDDED));
        assert_eq!(pick_cursor_mode(2), Some(CURSOR_EMBEDDED));
        assert_eq!(pick_cursor_mode(1 | 4), None);
        assert_eq!(pick_cursor_mode(0), None);
    }

    #[test]
    fn token_store_round_trips_and_is_private() {
        let tmp = tempfile::tempdir().unwrap();
        let store = TokenStore::new(tmp.path().join("state/restore-tokens.json"));
        assert_eq!(store.get("eDP-1"), None);

        store.set("eDP-1", Some("abc"));
        store.set(ANY_DISPLAY, Some("xyz"));
        assert_eq!(store.get("eDP-1").as_deref(), Some("abc"));
        assert_eq!(store.get(ANY_DISPLAY).as_deref(), Some("xyz"));
        let mode = fs::metadata(store.path()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        store.set("eDP-1", None);
        assert_eq!(store.get("eDP-1"), None);
        assert_eq!(store.get(ANY_DISPLAY).as_deref(), Some("xyz"));
    }

    #[test]
    fn corrupt_token_file_is_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.json");
        fs::write(&path, "not json").unwrap();
        let store = TokenStore::new(path);
        assert_eq!(store.get("x"), None);
        store.set("x", Some("1"));
        assert_eq!(store.get("x").as_deref(), Some("1"));
    }
}
