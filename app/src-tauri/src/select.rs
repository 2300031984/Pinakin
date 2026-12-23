//! Drag-to-select, like the Snipping Tool (D98). Pinakin takes one
//! screenshot of the whole desktop first; an overlay shows the focused
//! monitor's part of it, frozen, and the user drags a rectangle on it. For a
//! screenshot, that frozen image is cropped, so the picture is what the
//! screen showed when the user asked. For a recording, the rectangle becomes
//! the region to record.
//!
//! This module holds the geometry; `commands.rs` runs the flow.

use pinakin_core::geometry::{self, Crop, PixelRect};
use pinakin_core::{Display, Rect};
use serde::{Deserialize, Serialize};

use crate::error::{Result, UiError};

/// The smallest region a recording takes (D59).
pub const MIN_RECORDING: u32 = 32;

/// What the selection is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Shot,
    Record,
}

/// A rectangle the user drew, in logical pixels of the overlay's monitor.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Drawn {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The display a window is on, from its monitor's position in physical
/// pixels and that monitor's scale, as the toolkit reports them. Falls back
/// to the first display when none matches.
pub fn display_at(displays: &[Display], x: i32, y: i32, scale: f64) -> Option<&Display> {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let (lx, ly) = (f64::from(x) / scale, f64::from(y) / scale);
    displays
        .iter()
        .find(|d| (f64::from(d.logical.x) - lx).abs() < 1.0 && (f64::from(d.logical.y) - ly).abs() < 1.0)
        .or_else(|| displays.first())
}

/// The part of a whole-desktop image of `img_w` by `img_h` pixels that shows
/// `display`.
pub fn view(display: &Display, displays: &[Display], img_w: u32, img_h: u32) -> Result<PixelRect> {
    let bounds = bounds(displays)?;
    Ok(geometry::to_pixels(&Crop { target: display.logical, bounds }, img_w, img_h)?)
}

/// The smallest rectangle around every display, in logical pixels.
pub fn bounds(displays: &[Display]) -> Result<Rect> {
    geometry::desktop_bounds(displays)
        .ok_or_else(|| UiError::new("no_display", "the compositor reported no displays"))
}

/// The rectangle the user drew, in desktop coordinates: rounded outwards to
/// whole pixels and kept inside the display. `None` means the whole display.
pub fn region(display: &Display, drawn: Option<Drawn>, mode: Mode) -> Result<Rect> {
    let d = display.logical;
    let Some(drawn) = drawn else { return Ok(d) };
    let clamp = |v: f64, max: u32| v.clamp(0.0, f64::from(max));
    let (x0, y0) = (clamp(drawn.x, d.width).floor(), clamp(drawn.y, d.height).floor());
    let x1 = clamp(drawn.x + drawn.width, d.width).ceil();
    let y1 = clamp(drawn.y + drawn.height, d.height).ceil();
    let (width, height) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let min = if mode == Mode::Record { MIN_RECORDING } else { 1 };
    if width < min || height < min {
        return Err(UiError::new(
            "invalid_region",
            format!("the area must be at least {min}×{min} pixels; this one is {width}×{height}"),
        ));
    }
    Ok(Rect { x: d.x + x0 as i32, y: d.y + y0 as i32, width, height })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(name: &str, x: i32, y: i32, width: u32, height: u32, scale: f64) -> Display {
        Display { name: name.into(), logical: Rect { x, y, width, height }, scale }
    }

    fn two() -> Vec<Display> {
        // A 2560x1440 panel at scale 2 (1280x720 logical), and a 1920x1080
        // monitor at scale 1 to its right.
        vec![display("eDP-1", 0, 0, 1280, 720, 2.0), display("HDMI-A-1", 1280, 0, 1920, 1080, 1.0)]
    }

    #[test]
    fn the_monitor_is_found_from_its_scaled_position() {
        let ds = two();
        assert_eq!(display_at(&ds, 0, 0, 2.0).unwrap().name, "eDP-1");
        // The toolkit reports positions as logical times its own scale.
        assert_eq!(display_at(&ds, 2560, 0, 2.0).unwrap().name, "HDMI-A-1");
        assert_eq!(display_at(&ds, 1280, 0, 1.0).unwrap().name, "HDMI-A-1");
        assert_eq!(display_at(&ds, 9999, 0, 1.0).unwrap().name, "eDP-1", "unknown falls back to the first");
        assert!(display_at(&[], 0, 0, 1.0).is_none());
    }

    #[test]
    fn the_view_is_the_monitors_part_of_the_frozen_image() {
        let ds = two();
        // The portal's image of the 3200x1080 logical desktop, at scale 1.
        let px = view(&ds[1], &ds, 3200, 1080).unwrap();
        assert_eq!(px, PixelRect { x: 1280, y: 0, width: 1920, height: 1080 });
    }

    #[test]
    fn a_drawn_rectangle_becomes_a_desktop_region() {
        let ds = two();
        let drawn = Drawn { x: 10.4, y: 20.6, width: 99.2, height: 50.0 };
        let r = region(&ds[1], Some(drawn), Mode::Shot).unwrap();
        assert_eq!(r, Rect { x: 1290, y: 20, width: 100, height: 51 });
    }

    #[test]
    fn a_rectangle_past_the_edge_is_kept_inside_the_monitor() {
        let ds = two();
        let drawn = Drawn { x: 1200.0, y: -30.0, width: 500.0, height: 100.0 };
        assert_eq!(
            region(&ds[0], Some(drawn), Mode::Shot).unwrap(),
            Rect { x: 1200, y: 0, width: 80, height: 70 }
        );
    }

    #[test]
    fn no_rectangle_means_the_whole_monitor() {
        let ds = two();
        assert_eq!(region(&ds[1], None, Mode::Record).unwrap(), ds[1].logical);
    }

    #[test]
    fn recordings_need_at_least_32_pixels_a_side() {
        let ds = two();
        let small = Drawn { x: 0.0, y: 0.0, width: 31.0, height: 200.0 };
        assert_eq!(region(&ds[0], Some(small), Mode::Record).unwrap_err().code, "invalid_region");
        assert!(region(&ds[0], Some(small), Mode::Shot).is_ok());
        let nothing = Drawn { x: 5.0, y: 5.0, width: 0.0, height: 0.0 };
        assert!(region(&ds[0], Some(nothing), Mode::Shot).is_err());
    }
}
