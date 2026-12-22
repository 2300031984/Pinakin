//! Talking to the daemon, as the client `app` (a user client).

use std::io;
use std::path::{Path, PathBuf};

use pinakin_app::{Result, UiError, agents};
use pinakin_daemon::client::{self, START_TIMEOUT};
use pinakin_daemon::protocol::{Client, Reply, Request, Response, Status};

/// Who the daemon sees: the user, through the app.
fn me() -> Client {
    Client::user("app")
}

pub struct Daemon {
    socket: Option<PathBuf>,
    /// The `pinakin` command, to start the daemon with.
    exe: Option<PathBuf>,
    verbose: bool,
}

/// The `pinakin` command next to this app, or on the search path.
pub fn find_pinakin() -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("pinakin")))
        .filter(|p| p.is_file());
    beside.or_else(|| agents::find_on_path("pinakin", agents::search_path().as_deref()))
}

impl Daemon {
    pub fn new(exe: Option<PathBuf>, verbose: bool) -> Self {
        let socket = pinakin_daemon::runtime_dir().map(|dir| pinakin_daemon::socket_path(&dir));
        Daemon { socket, exe, verbose }
    }

    fn socket(&self) -> Result<&Path> {
        self.socket
            .as_deref()
            .ok_or_else(|| UiError::new("daemon_unavailable", "XDG_RUNTIME_DIR is not set"))
    }

    fn spawn(&self) -> io::Result<()> {
        match &self.exe {
            Some(exe) => client::spawn_daemon(exe, self.verbose),
            None => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "the pinakin command is neither next to pinakin-app nor on PATH",
            )),
        }
    }

    /// Sends `request`, starting the daemon first if it isn't running.
    pub async fn request(&self, request: Request) -> Result<Reply> {
        let socket = self.socket()?;
        let envelope = request.by(me());
        match client::call_or_start(socket, &envelope, || self.spawn(), START_TIMEOUT).await? {
            Response::Ok(reply) => Ok(reply),
            Response::Error(e) => Err(e.into()),
        }
    }

    /// The daemon's status, or `None` if it isn't running. Never starts it,
    /// and isn't written to the audit log.
    pub async fn status(&self) -> Option<Status> {
        let socket = self.socket().ok()?;
        match client::call(socket, &Request::Status.by(me())).await {
            Ok(Response::Ok(Reply::Status(status))) => Some(status),
            _ => None,
        }
    }
}

pub fn unexpected() -> UiError {
    UiError::new("daemon_protocol", "the daemon sent an unexpected reply")
}
