//! The monitor layout, on systems without a backend yet (D113). On Linux it
//! comes from Wayland (`displays.rs`).

use crate::error::{Error, Result};
use crate::geometry::Display;

/// Fails with [`Error::Unsupported`]: Pinakin can't list displays here yet.
pub fn query() -> Result<Vec<Display>> {
    Err(Error::Unsupported("listing displays"))
}
