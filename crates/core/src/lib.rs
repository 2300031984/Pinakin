//! Pinakin core: capture through xdg-desktop-portal, recording with
//! GStreamer, display layout, image output, configuration, and paths.
//!
//! Capture is Linux-only for now. Elsewhere the portal, PipeWire and
//! GStreamer modules are left out, and listing displays, screenshots and
//! frame extraction fail with [`Error::Unsupported`] (D113).

pub mod captures;
pub mod config;
pub mod desktop;
#[cfg(target_os = "linux")]
pub mod displays;
#[cfg(not(target_os = "linux"))]
#[path = "unsupported/displays.rs"]
pub mod displays;
pub mod error;
pub mod frames;
pub mod geometry;
pub mod paths;
#[cfg(target_os = "linux")]
pub mod portal;
pub mod private;
#[cfg(target_os = "linux")]
pub mod recorder;
#[cfg(target_os = "linux")]
pub mod screencast;
pub mod screenshot;

pub use config::{Config, ImageFormat};
pub use desktop::Desktop;
pub use error::{Error, Result};
pub use geometry::{Area, Display, Rect, Target};
pub use screenshot::{Capture, ShotOptions, take_screenshot};
