//! Pinakin core: capture through xdg-desktop-portal, output paths, timestamps.

pub mod error;
pub mod paths;
pub mod portal;
pub mod screenshot;

pub use error::{Error, Result};
pub use screenshot::{ShotOptions, take_screenshot};
