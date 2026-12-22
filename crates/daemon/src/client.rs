//! Client side of the IPC socket, used by the CLI and the MCP server.

use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use crate::protocol::Response;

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
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
}

async fn connect(socket: &Path) -> Result<UnixStream, ClientError> {
    UnixStream::connect(socket).await.map_err(|e| match e.kind() {
        io::ErrorKind::NotFound
        | io::ErrorKind::ConnectionRefused
        | io::ErrorKind::NotADirectory => ClientError::NotRunning,
        _ => ClientError::Io(e),
    })
}

async fn exchange(mut stream: UnixStream, request: &impl Serialize) -> Result<Response, ClientError> {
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

async fn wait_for_socket(socket: &Path, wait: Duration) -> Result<UnixStream, ClientError> {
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
