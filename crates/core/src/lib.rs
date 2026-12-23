//! Pinakin core: capture through xdg-desktop-portal, recording with
//! GStreamer, display layout, image output, configuration, and paths.

pub mod captures;
pub mod config;
pub mod displays;
pub mod error;
pub mod frames;
pub mod geometry;
pub mod paths;
pub mod portal;
pub mod recorder;
pub mod screencast;
pub mod screenshot;

pub use config::{Config, ImageFormat};
pub use error::{Error, Result};
pub use geometry::{Area, Display, Rect, Target};
pub use screenshot::{Capture, ShotOptions, take_screenshot};
