//! Pinakin daemon: owns portal access and recordings, and serves clients over a Unix socket
//! in `$XDG_RUNTIME_DIR/pinakin/`, or over a named pipe on Windows (D113).

use std::path::{Path, PathBuf};

pub mod approval;
pub mod audit;
pub mod client;
mod consent;
mod library;
pub mod protocol;
pub mod recording;
pub mod select;
pub mod server;
mod transport;

/// The daemon's runtime folder, for its lock file, socket and frozen frames.
///
/// On Linux it is `$XDG_RUNTIME_DIR/pinakin`, and `None` when that is
/// unset. Windows and macOS have no runtime folder, so there it is
/// `pinakin/run` in the user's cache folder (`%LOCALAPPDATA%`,
/// `~/Library/Caches`).
pub fn runtime_dir() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    let dir = dirs::runtime_dir().map(|d| d.join("pinakin"));
    #[cfg(not(target_os = "linux"))]
    let dir = dirs::cache_dir().map(|d| d.join("pinakin").join("run"));
    dir
}

/// Why [`runtime_dir`] found no folder, for error messages.
#[cfg(target_os = "linux")]
pub const NO_RUNTIME_DIR: &str = "XDG_RUNTIME_DIR is not set";
/// Why [`runtime_dir`] found no folder, for error messages.
#[cfg(not(target_os = "linux"))]
pub const NO_RUNTIME_DIR: &str = "no cache folder for the daemon (the home folder is unknown)";

/// Where clients reach the daemon of a runtime folder: the socket
/// `daemon.sock` in it, or on Windows a named pipe named after it.
pub fn socket_path(runtime_dir: &Path) -> PathBuf {
    transport::address(runtime_dir)
}
