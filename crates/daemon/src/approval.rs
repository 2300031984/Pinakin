//! Agent approval (5.4, R3): the user allows an agent through a desktop
//! notification with Allow and Deny buttons.
//!
//! `agent_approval` decides when to ask: `ask-once` asks on a client's first
//! request and remembers the answer "allow" in
//! `$XDG_STATE_HOME/pinakin/approvals.json`; `always` asks every time;
//! `never` doesn't ask.
//!
//! The prompt is a Linux notification for now. Elsewhere asking fails with
//! `approval_unavailable`, so an agent is never let in unasked (D113).

use std::collections::BTreeMap;
#[cfg(target_os = "linux")]
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Local;
#[cfg(target_os = "linux")]
use futures_util::StreamExt;
use pinakin_core::Desktop;
use pinakin_core::config::AgentApproval;
use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
use zbus::zvariant::Value;

use crate::protocol::ErrorReply;

/// How long a prompt waits for an answer.
pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(60);

#[cfg(target_os = "linux")]
const BUS_NAME: &str = "org.freedesktop.Notifications";
#[cfg(target_os = "linux")]
const PATH: &str = "/org/freedesktop/Notifications";
#[cfg(target_os = "linux")]
const INTERFACE: &str = "org.freedesktop.Notifications";
/// How long to wait for an action after the prompt closed.
#[cfg(target_os = "linux")]
const LATE_ACTION: Duration = Duration::from_millis(200);
#[cfg(target_os = "linux")]
const ALLOW: &str = "allow";
#[cfg(target_os = "linux")]
const DENY: &str = "deny";

/// Clients allowed under `ask-once`, by name, with when they were allowed.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Remembered {
    #[serde(default)]
    clients: BTreeMap<String, String>,
}

pub(crate) struct Approvals {
    /// `None` remembers nothing between requests (only in tests).
    store: Option<PathBuf>,
    timeout: Duration,
    /// One prompt at a time, so parallel requests from a new agent ask once.
    turn: tokio::sync::Mutex<()>,
}

impl Approvals {
    pub(crate) fn new(store: Option<PathBuf>, timeout: Duration) -> Self {
        Approvals { store, timeout, turn: tokio::sync::Mutex::new(()) }
    }

    /// `$XDG_STATE_HOME/pinakin/approvals.json`.
    pub fn default_path() -> Option<PathBuf> {
        default_path()
    }

    /// Succeeds when `client` may go ahead with `what` (e.g. "take a
    /// screenshot of display eDP-1"), asking the user if the policy says so.
    pub(crate) async fn require(
        &self,
        client: &str,
        what: &str,
        policy: AgentApproval,
        desktop: impl AsyncFnOnce() -> Result<Desktop, ErrorReply>,
    ) -> Result<(), ErrorReply> {
        if policy == AgentApproval::Never {
            return Ok(());
        }
        let _turn = self.turn.lock().await;
        let once = policy == AgentApproval::AskOnce;
        if once && self.is_remembered(client) {
            return Ok(());
        }
        let body = if once {
            format!("{client} wants to {what}. If you allow it, Pinakin won't ask again for {client}.")
        } else {
            format!("{client} wants to {what}.")
        };
        let desktop = desktop().await?;
        if !ask(&desktop, &format!("Allow {client} to see your screen?"), &body, self.timeout).await? {
            return Err(ErrorReply::new(
                "consent_denied",
                format!("the user did not allow {client} to {what}"),
            ));
        }
        if once {
            self.remember(client);
        }
        Ok(())
    }

    fn load(&self) -> Remembered {
        let Some(path) = &self.store else { return Remembered::default() };
        load(path)
    }

    fn is_remembered(&self, client: &str) -> bool {
        self.load().clients.contains_key(client)
    }

    fn remember(&self, client: &str) {
        let Some(path) = &self.store else { return };
        let mut remembered = self.load();
        remembered.clients.insert(client.to_owned(), Local::now().to_rfc3339());
        if let Err(e) = save(path, &remembered) {
            tracing::warn!(error = %e, "saving approvals failed; Pinakin will ask again");
        }
    }
}

/// `approvals.json` in the state folder: `$XDG_STATE_HOME/pinakin` on Linux
/// (see [`pinakin_core::paths::state_dir`]).
pub fn default_path() -> Option<PathBuf> {
    pinakin_core::paths::state_dir().map(|d| d.join("approvals.json"))
}

fn load(path: &Path) -> Remembered {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "approvals file is unreadable; asking again");
            Remembered::default()
        }),
        Err(_) => Remembered::default(),
    }
}

/// The clients allowed under `ask-once`: name to RFC 3339 time allowed.
pub fn remembered(path: &Path) -> BTreeMap<String, String> {
    load(path).clients
}

/// Forgets `client`, so Pinakin asks again on its next capture. Returns
/// whether it was remembered.
pub fn forget(path: &Path, client: &str) -> io::Result<bool> {
    let mut remembered = load(path);
    if remembered.clients.remove(client).is_none() {
        return Ok(false);
    }
    save(path, &remembered)?;
    Ok(true)
}

fn save(path: &Path, remembered: &Remembered) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        pinakin_core::private::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(remembered).map_err(io::Error::other)?;
    pinakin_core::private::file_options()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)?
        .write_all(&bytes)?;
    fs::rename(tmp, path)
}

fn unavailable(detail: impl std::fmt::Display) -> ErrorReply {
    #[cfg(target_os = "linux")]
    const NEEDS: &str = "It needs a notification server with action buttons; or set \
                         agent_approval = \"never\" under [privacy]";
    #[cfg(not(target_os = "linux"))]
    const NEEDS: &str = "To let agents in without asking, set agent_approval = \"never\" under [privacy]";
    ErrorReply::new("approval_unavailable", format!("Pinakin could not ask for approval ({detail}). {NEEDS}"))
}

/// Asks the user, and fails closed: there is no prompt here yet.
#[cfg(not(target_os = "linux"))]
async fn ask(
    _desktop: &Desktop,
    _summary: &str,
    _body: &str,
    _timeout: Duration,
) -> Result<bool, ErrorReply> {
    Err(unavailable(format!("there is no approval prompt on {} yet", std::env::consts::OS)))
}

/// Shows a notification with Allow and Deny, and waits for the answer.
/// Dismissing it counts as Deny; no answer within `timeout` is an error.
#[cfg(target_os = "linux")]
async fn ask(desktop: &Desktop, summary: &str, body: &str, timeout: Duration) -> Result<bool, ErrorReply> {
    let proxy = zbus::Proxy::new(desktop.bus(), BUS_NAME, PATH, INTERFACE).await.map_err(unavailable)?;
    let caps: Vec<String> = proxy.call("GetCapabilities", &()).await.map_err(unavailable)?;
    if !caps.iter().any(|c| c == "actions") {
        return Err(unavailable("the notification server has no action buttons"));
    }
    // Subscribe before showing it, so a quick answer isn't missed.
    let mut actions = proxy.receive_signal("ActionInvoked").await.map_err(unavailable)?;
    let mut closed = proxy.receive_signal("NotificationClosed").await.map_err(unavailable)?;

    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("urgency", Value::U8(2));
    let id: u32 = proxy
        .call(
            "Notify",
            &("Pinakin", 0u32, "", summary, body, vec![ALLOW, "Allow", DENY, "Deny"], hints, 0i32),
        )
        .await
        .map_err(unavailable)?;

    let action_of = |msg: zbus::Message| {
        msg.body().deserialize::<(u32, String)>().ok().filter(|(n, _)| *n == id).map(|(_, key)| key)
    };
    let answer = async {
        loop {
            // Servers send ActionInvoked, then NotificationClosed: look at
            // actions first, so a click isn't read as a dismissal.
            tokio::select! {
                biased;
                Some(msg) = actions.next() => {
                    if let Some(key) = action_of(msg) {
                        return key == ALLOW;
                    }
                }
                Some(msg) = closed.next() => {
                    if msg.body().deserialize::<(u32, u32)>().is_ok_and(|(n, _)| n == id) {
                        // Allow for a server that closes first.
                        let late = async {
                            while let Some(msg) = actions.next().await {
                                if let Some(key) = action_of(msg) {
                                    return key == ALLOW;
                                }
                            }
                            false
                        };
                        return tokio::time::timeout(LATE_ACTION, late).await.unwrap_or(false);
                    }
                }
                else => return false,
            }
        }
    };
    match tokio::time::timeout(timeout, answer).await {
        Ok(allowed) => {
            // Some servers leave the notification up after an action.
            let _ = proxy.call_method("CloseNotification", &(id,)).await;
            Ok(allowed)
        }
        Err(_) => {
            let _ = proxy.call_method("CloseNotification", &(id,)).await;
            Err(ErrorReply::new(
                "approval_timeout",
                format!("nobody answered the approval prompt within {} s", timeout.as_secs()),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn never_needs_no_bus() {
        let a = Approvals::new(None, APPROVAL_TIMEOUT);
        let no_bus = async || -> Result<Desktop, ErrorReply> { panic!("must not connect") };
        a.require("x", "look", AgentApproval::Never, no_bus).await.unwrap();
    }

    #[tokio::test]
    async fn remembered_clients_are_not_asked_under_ask_once() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("state/approvals.json");
        let a = Approvals::new(Some(path.clone()), APPROVAL_TIMEOUT);
        a.remember("claude-code");

        let no_bus = async || -> Result<Desktop, ErrorReply> { panic!("must not connect") };
        a.require("claude-code", "look", AgentApproval::AskOnce, no_bus).await.unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"claude-code\""), "{text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[tokio::test]
    async fn a_forgotten_client_is_asked_again() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("approvals.json");
        let a = Approvals::new(Some(path.clone()), APPROVAL_TIMEOUT);
        a.remember("claude-code");
        a.remember("codex");
        assert_eq!(remembered(&path).keys().collect::<Vec<_>>(), ["claude-code", "codex"]);

        assert!(forget(&path, "claude-code").unwrap());
        assert!(!forget(&path, "claude-code").unwrap());
        assert!(!a.is_remembered("claude-code"));
        assert!(a.is_remembered("codex"));
        let failing = async || Err(ErrorReply::new("no_session_bus", "none"));
        let err = a.require("claude-code", "look", AgentApproval::AskOnce, failing).await.unwrap_err();
        assert_eq!(err.code, "no_session_bus", "a forgotten client must be asked");
    }

    #[tokio::test]
    async fn a_broken_store_means_asking_again() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("approvals.json");
        fs::write(&path, "{not json").unwrap();
        let a = Approvals::new(Some(path), APPROVAL_TIMEOUT);
        assert!(!a.is_remembered("claude-code"));
        let failing = async || Err(ErrorReply::new("no_session_bus", "none"));
        let err = a.require("claude-code", "look", AgentApproval::AskOnce, failing).await.unwrap_err();
        assert_eq!(err.code, "no_session_bus");
    }
}
