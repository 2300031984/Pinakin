//! Pinakin's desktop UI (5.6). This library holds the parts that need no
//! window, so they can be tested; `main.rs` wires them to Tauri.

pub mod activity;
pub mod agents;
pub mod autostart;
pub mod error;
pub mod gallery;
pub mod hiding;
pub mod select;
pub mod settings;
pub mod shortcuts;
pub mod status;
pub mod thumbs;

use std::path::Path;

pub use error::{Result, UiError};

/// `path` with the home folder written as `~`, as people write it.
pub fn contract_home(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() { "~".to_owned() } else { format!("~/{}", rest.display()) };
    }
    path.display().to_string()
}
