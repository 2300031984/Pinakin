//! Pinakin daemon: owns portal access and recordings, and serves clients over a Unix socket
//! in `$XDG_RUNTIME_DIR/pinakin/`.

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

/// `$XDG_RUNTIME_DIR/pinakin`, or `None` when `XDG_RUNTIME_DIR` is unset.
pub fn runtime_dir() -> Option<PathBuf> {
    dirs::runtime_dir().map(|d| d.join("pinakin"))
}

/// The socket inside a runtime directory.
pub fn socket_path(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("daemon.sock")
}
