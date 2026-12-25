//! Client side of the IPC socket (a named pipe on Windows), used by the CLI
//! and the MCP server.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::protocol::Response;
use crate::transport::{self, ClientStream};

/// How long [`call_or_start`] waits for a freshly spawned daemon (R17).
pub const START_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("the daemon is not running")]
    NotRunning,
    #[error("the daemon did not start within {} s", .0.as_secs())]
    Unavailable(Duration),
    #[error("could not start the daemon: {0}")]
    Spawn(#[source] io::Error),
    #[error("talking to the daemon failed: {0}")]
    Io(#[from] io::Error),
    #[error("invalid reply from the daemon: {0}")]
    Protocol(String),
}

impl ClientError {
    /// Stable error code, matching the daemon's codes.
    pub fn code(&self) -> &'static str {
        match self {
            ClientError::NotRunning | ClientError::Unavailable(_) | ClientError::Spawn(_) => {
                "daemon_unavailable"
            }
            ClientError::Io(_) | ClientError::Protocol(_) => "daemon_protocol",
        }
    }
}

/// Starts `exe daemon` detached from the caller: in its own process group,
/// with stdin, stdout and stderr closed, so the daemon and its recordings
/// outlive the CLI, the MCP server or the UI that started it.
pub fn spawn_daemon(exe: &Path, verbose: bool) -> io::Result<()> {
    let mut cmd = Command::new(exe);
    cmd.arg("daemon");
    if verbose {
        cmd.arg("--verbose");
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    detach(&mut cmd);
    cmd.spawn().map(drop)
}

#[cfg(unix)]
fn detach(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

/// A new process group, so Ctrl+C in the caller's console doesn't reach the
/// daemon, and no console window of its own (D113).
#[cfg(windows)]
fn detach(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
}

/// The systemd user unit that runs `pinakin daemon` (D90).
pub const SYSTEMD_UNIT: &str = "pinakin.service";

/// Starts the daemon: on Linux through its systemd user unit when that can
/// serve this client (see [`systemd_can_serve`]), so its logs go to the
/// journal; otherwise detached, as [`spawn_daemon`] does. The caller waits
/// for the socket.
pub fn start_daemon(exe: &Path, verbose: bool) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    if systemd_usable() {
        // A simple service counts as started once it runs, so this is quick,
        // and a unit that fails to run falls back to the detached start.
        match systemctl(&["start", SYSTEMD_UNIT]) {
            Some(_) => {
                tracing::debug!("starting the daemon with systemctl --user start {SYSTEMD_UNIT}");
                return Ok(());
            }
            None => tracing::debug!("systemctl --user start failed; starting the daemon detached"),
        }
    }
    spawn_daemon(exe, verbose)
}

/// Runs `systemctl --user ARGS` and returns its output if it succeeded.
#[cfg(target_os = "linux")]
fn systemctl(args: &[&str]) -> Option<String> {
    let out = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(target_os = "linux")]
fn systemd_usable() -> bool {
    let Some(load_state) = systemctl(&["show", "--property=LoadState", "--value", SYSTEMD_UNIT]) else {
        return false;
    };
    let Some(manager_env) = systemctl(&["show-environment"]) else { return false };
    let own = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    systemd_can_serve(
        load_state.trim(),
        &manager_env,
        own("WAYLAND_DISPLAY").as_deref(),
        own("XDG_RUNTIME_DIR").as_deref(),
    )
}

/// Whether the daemon that systemd would start can serve this client: the
/// unit is installed, the user manager knows the Wayland display (the same
/// one as ours, if we have one), and it uses our runtime folder, where we
/// look for the socket. `manager_env` is `systemctl --user show-environment`.
pub fn systemd_can_serve(
    load_state: &str,
    manager_env: &str,
    own_wayland: Option<&str>,
    own_runtime: Option<&str>,
) -> bool {
    let var = |name: &str| {
        manager_env.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('=')).filter(|v| !v.is_empty())
    };
    let Some(wayland) = var("WAYLAND_DISPLAY") else { return false };
    load_state == "loaded"
        && own_wayland.is_none_or(|own| own == wayland)
        && own_runtime.is_some_and(|own| var("XDG_RUNTIME_DIR") == Some(own))
}

async fn connect(socket: &Path) -> Result<ClientStream, ClientError> {
    transport::connect(socket)
        .await
        .map_err(|e| if transport::is_not_running(&e) { ClientError::NotRunning } else { ClientError::Io(e) })
}

async fn exchange(mut stream: ClientStream, request: &impl Serialize) -> Result<Response, ClientError> {
    let mut line = serde_json::to_vec(request).map_err(|e| ClientError::Protocol(e.to_string()))?;
    line.push(b'\n');
    stream.write_all(&line).await?;

    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).await?;
    if reply.is_empty() {
        return Err(ClientError::Protocol("connection closed without a reply".into()));
    }
    serde_json::from_str(&reply).map_err(|e| ClientError::Protocol(e.to_string()))
}

/// Sends one request to a running daemon: a [`Request`](crate::protocol::Request), or an
/// [`Envelope`](crate::protocol::Envelope) that names its client.
pub async fn call(socket: &Path, request: &impl Serialize) -> Result<Response, ClientError> {
    let stream = connect(socket).await?;
    exchange(stream, request).await
}

/// Sends one request, starting the daemon with `spawn` first if it is not
/// running, then waiting up to `wait` for its socket.
pub async fn call_or_start(
    socket: &Path,
    request: &impl Serialize,
    spawn: impl FnOnce() -> io::Result<()>,
    wait: Duration,
) -> Result<Response, ClientError> {
    let stream = match connect(socket).await {
        Ok(stream) => stream,
        Err(ClientError::NotRunning) => {
            tracing::debug!("daemon not running; starting it");
            spawn().map_err(ClientError::Spawn)?;
            wait_for_socket(socket, wait).await?
        }
        Err(e) => return Err(e),
    };
    exchange(stream, request).await
}

async fn wait_for_socket(socket: &Path, wait: Duration) -> Result<ClientStream, ClientError> {
    let deadline = Instant::now() + wait;
    loop {
        match connect(socket).await {
            Ok(stream) => return Ok(stream),
            Err(ClientError::NotRunning) if Instant::now() < deadline => {
                tokio::time::sleep(POLL_INTERVAL).await;
            }
            Err(ClientError::NotRunning) => return Err(ClientError::Unavailable(wait)),
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::systemd_can_serve;

    const ENV: &str = "HOME=/home/u\nWAYLAND_DISPLAY=wayland-1\nXDG_RUNTIME_DIR=/run/user/1000\n";

    #[test]
    fn systemd_serves_when_the_unit_and_session_match() {
        assert!(systemd_can_serve("loaded", ENV, Some("wayland-1"), Some("/run/user/1000")));
        // A client without a display (an ssh shell) can still use it.
        assert!(systemd_can_serve("loaded", ENV, None, Some("/run/user/1000")));
    }

    #[test]
    fn systemd_is_skipped_otherwise() {
        // The unit isn't installed.
        assert!(!systemd_can_serve("not-found", ENV, Some("wayland-1"), Some("/run/user/1000")));
        // The user manager has no display: the compositor didn't import it.
        let no_display = "HOME=/home/u\nXDG_RUNTIME_DIR=/run/user/1000\n";
        assert!(!systemd_can_serve("loaded", no_display, Some("wayland-1"), Some("/run/user/1000")));
        assert!(!systemd_can_serve("loaded", "WAYLAND_DISPLAY=\n", None, Some("/run/user/1000")));
        // Another session's display.
        assert!(!systemd_can_serve("loaded", ENV, Some("wayland-2"), Some("/run/user/1000")));
        // A different runtime folder (as in the tests): the socket would be elsewhere.
        assert!(!systemd_can_serve("loaded", ENV, Some("wayland-1"), Some("/tmp/run")));
        assert!(!systemd_can_serve("loaded", ENV, Some("wayland-1"), None));
    }
}
