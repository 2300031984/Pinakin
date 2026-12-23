//! Drag-to-select, like the Snipping Tool (D98). The daemon freezes the
//! whole desktop in one screenshot; an overlay shows the focused monitor's
//! part of it, and the user drags a rectangle on it. For a screenshot, the
//! daemon cuts that area from the frozen frame, so the picture is what the
//! screen showed when the user asked. For a recording, the area becomes the
//! region to record.
//!
//! This module holds the overlay's geometry; `commands.rs` runs the flow.

use pinakin_core::geometry::{self, Crop, PixelRect};
use pinakin_core::{Area, Display, Rect};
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

/// The area to record, in desktop coordinates: the drawn area rounded
/// outwards to whole logical pixels and kept inside the display. `None`
/// means the whole display. Screenshots don't use this: the daemon cuts
/// them at exact pixels (D98).
pub fn region(display: &Display, drawn: Option<Area>) -> Result<Rect> {
    let d = display.logical;
    let Some(drawn) = drawn else { return Ok(d) };
    let too_small = |w: f64, h: f64| {
        UiError::new(
            "invalid_region",
            format!(
                "a recording needs an area of at least {MIN_RECORDING}×{MIN_RECORDING} pixels; this one is {w:.0}×{h:.0}"
            ),
        )
    };
    let a = drawn.clamped(d.width, d.height).ok_or_else(|| too_small(0.0, 0.0))?;
    let (x0, y0) = (a.x.floor(), a.y.floor());
    let (x1, y1) = ((a.x + a.width).ceil(), (a.y + a.height).ceil());
    let (width, height) = ((x1 - x0) as u32, (y1 - y0) as u32);
    if width < MIN_RECORDING || height < MIN_RECORDING {
        return Err(too_small(f64::from(width), f64::from(height)));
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

    fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area { x, y, width, height }
    }

    #[test]
    fn a_drawn_area_becomes_a_desktop_region_to_record() {
        let ds = two();
        let r = region(&ds[1], Some(area(10.4, 20.6, 99.2, 50.0))).unwrap();
        assert_eq!(r, Rect { x: 1290, y: 20, width: 100, height: 51 });
    }

    #[test]
    fn an_area_past_the_edge_is_kept_inside_the_monitor() {
        let ds = two();
        let r = region(&ds[0], Some(area(1200.0, -30.0, 500.0, 100.0))).unwrap();
        assert_eq!(r, Rect { x: 1200, y: 0, width: 80, height: 70 });
    }

    #[test]
    fn no_area_means_the_whole_monitor() {
        let ds = two();
        assert_eq!(region(&ds[1], None).unwrap(), ds[1].logical);
    }

    #[test]
    fn recordings_need_at_least_32_pixels_a_side_and_say_so() {
        let ds = two();
        let err = region(&ds[0], Some(area(0.0, 0.0, 31.0, 200.0))).unwrap_err();
        assert_eq!(err.code, "invalid_region");
        assert!(err.message.contains("at least 32×32"), "{}", err.message);
        assert!(err.message.contains("31×200"), "{}", err.message);
        assert!(region(&ds[0], Some(area(5.0, 5.0, 0.0, 0.0))).is_err());
        assert!(region(&ds[0], Some(area(0.0, 0.0, 32.0, 32.0))).is_ok());
    }
}
