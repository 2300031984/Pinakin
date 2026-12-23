//! Display layout and mapping from compositor (logical) coordinates to pixels
//! in the portal's full-desktop image.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// A rectangle in compositor logical coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn right(&self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    fn bottom(&self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }

    /// Whether `other` lies entirely inside `self`.
    pub fn contains(&self, other: &Rect) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }
}

impl fmt::Display for Rect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{},{},{}", self.x, self.y, self.width, self.height)
    }
}

/// Parses `X,Y,W,H`, as taken by `pinakin shot --region`.
impl FromStr for Rect {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let bad = || Error::InvalidRegion(format!("expected X,Y,W,H, got {s:?}"));
        let parts: Vec<&str> = s.split(',').map(str::trim).collect();
        let [x, y, w, h] = parts.as_slice() else {
            return Err(bad());
        };
        let rect = Rect {
            x: x.parse().map_err(|_| bad())?,
            y: y.parse().map_err(|_| bad())?,
            width: w.parse().map_err(|_| bad())?,
            height: h.parse().map_err(|_| bad())?,
        };
        if rect.width == 0 || rect.height == 0 {
            return Err(Error::InvalidRegion("width and height must be positive".into()));
        }
        Ok(rect)
    }
}

/// A monitor, as reported by the compositor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Display {
    /// Connector name, e.g. `eDP-1`.
    pub name: String,
    /// Position and size in logical coordinates.
    pub logical: Rect,
    /// Physical pixels per logical pixel, or zero when unknown.
    pub scale: f64,
}

/// What a screenshot should contain.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The whole desktop, as the portal returns it.
    #[default]
    Full,
    /// One monitor, by connector name.
    Display(String),
    /// A rectangle in logical coordinates.
    Region(Rect),
}

/// A crop to apply to the portal image: `target` within the desktop `bounds`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crop {
    pub target: Rect,
    pub bounds: Rect,
}

/// A rectangle in image pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The smallest rectangle containing every display.
pub fn desktop_bounds(displays: &[Display]) -> Option<Rect> {
    let first = displays.first()?.logical;
    let (mut left, mut top) = (i64::from(first.x), i64::from(first.y));
    let (mut right, mut bottom) = (first.right(), first.bottom());
    for d in &displays[1..] {
        left = left.min(i64::from(d.logical.x));
        top = top.min(i64::from(d.logical.y));
        right = right.max(d.logical.right());
        bottom = bottom.max(d.logical.bottom());
    }
    Some(Rect {
        x: left as i32,
        y: top as i32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    })
}

/// Resolves a [`Target`] against the display layout. `Full` needs no crop.
pub fn resolve_target(target: &Target, displays: &[Display]) -> Result<Option<Crop>> {
    if *target == Target::Full {
        return Ok(None);
    }
    let bounds = desktop_bounds(displays)
        .ok_or_else(|| Error::NoDisplay("the compositor reported no displays".into()))?;
    // shortcut: mixed-scale layouts are unsupported, upgrade when portal pixel mapping is verified.
    if displays.iter().any(|d| !d.scale.is_finite() || d.scale <= 0.0 || d.scale != displays[0].scale) {
        return Err(Error::InvalidRegion(
            "scoped screenshots are unavailable when display scales differ or are unknown".into(),
        ));
    }
    let rect = match target {
        Target::Full => unreachable!(),
        Target::Display(name) => {
            displays
                .iter()
                .find(|d| &d.name == name)
                .ok_or_else(|| {
                    let known: Vec<&str> = displays.iter().map(|d| d.name.as_str()).collect();
                    Error::NoDisplay(format!(
                        "no display named {name:?}; available: {}",
                        known.join(", ")
                    ))
                })?
                .logical
        }
        Target::Region(rect) => {
            if !bounds.contains(rect) {
                return Err(Error::InvalidRegion(format!(
                    "{rect} is outside the desktop {bounds}"
                )));
            }
            *rect
        }
    };
    Ok(Some(Crop { target: rect, bounds }))
}

/// Maps a crop in logical coordinates to pixels of an image of the whole
/// desktop that is `img_w` by `img_h` pixels.
pub fn to_pixels(crop: &Crop, img_w: u32, img_h: u32) -> Result<PixelRect> {
    let Crop { target, bounds } = crop;
    if !bounds.contains(target) {
        return Err(Error::InvalidRegion(format!(
            "{target} is outside the desktop {bounds}"
        )));
    }
    let fx = f64::from(img_w) / f64::from(bounds.width);
    let fy = f64::from(img_h) / f64::from(bounds.height);
    let x0 = (f64::from(target.x - bounds.x) * fx).round() as u32;
    let y0 = (f64::from(target.y - bounds.y) * fy).round() as u32;
    let x1 = ((target.right() - i64::from(bounds.x)) as f64 * fx).round() as u32;
    let y1 = ((target.bottom() - i64::from(bounds.y)) as f64 * fy).round() as u32;
    let (x1, y1) = (x1.min(img_w), y1.min(img_h));
    Ok(PixelRect {
        x: x0.min(img_w.saturating_sub(1)),
        y: y0.min(img_h.saturating_sub(1)),
        width: x1.saturating_sub(x0).max(1),
        height: y1.saturating_sub(y0).max(1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    fn display(name: &str, r: Rect, scale: f64) -> Display {
        Display { name: name.into(), logical: r, scale }
    }

    #[test]
    fn parses_region() {
        assert_eq!("10,20,300,400".parse::<Rect>().unwrap(), rect(10, 20, 300, 400));
        assert_eq!(" -5 , 0, 1, 1".parse::<Rect>().unwrap(), rect(-5, 0, 1, 1));
    }

    #[test]
    fn rejects_bad_regions() {
        for s in ["", "1,2,3", "1,2,3,4,5", "a,b,c,d", "0,0,-1,5", "0,0,0,5", "0,0,5,0"] {
            let err = s.parse::<Rect>().unwrap_err();
            assert_eq!(err.code(), "invalid_region", "{s:?}");
        }
    }

    #[test]
    fn bounds_cover_all_displays() {
        let ds = [
            display("A", rect(0, 0, 1920, 1080), 1.0),
            display("B", rect(-1280, 200, 1280, 1024), 1.0),
        ];
        assert_eq!(desktop_bounds(&ds), Some(rect(-1280, 0, 3200, 1224)));
        assert_eq!(desktop_bounds(&[]), None);
    }

    #[test]
    fn full_target_needs_no_displays() {
        assert_eq!(resolve_target(&Target::Full, &[]).unwrap(), None);
    }

    #[test]
    fn mixed_scale_layout_refuses_scoped_screenshots() {
        let ds = [display("A", rect(0, 0, 100, 100), 1.0), display("B", rect(100, 0, 100, 100), 2.0)];
        for target in [Target::Display("A".into()), Target::Region(rect(10, 10, 20, 20))] {
            let err = resolve_target(&target, &ds).unwrap_err();
            assert_eq!(err.code(), "invalid_region");
            assert!(err.to_string().contains("scales differ"));
        }
        assert_eq!(resolve_target(&Target::Full, &ds).unwrap(), None);
        let unknown = [display("A", rect(0, 0, 100, 100), 0.0)];
        assert!(resolve_target(&Target::Display("A".into()), &unknown).is_err());
    }

    #[test]
    fn display_target_resolves_by_name() {
        let ds = [
            display("eDP-1", rect(0, 0, 1920, 1080), 1.0),
            display("DP-2", rect(1920, 0, 2560, 1440), 1.0),
        ];
        let crop = resolve_target(&Target::Display("DP-2".into()), &ds).unwrap().unwrap();
        assert_eq!(crop.target, rect(1920, 0, 2560, 1440));
        assert_eq!(crop.bounds, rect(0, 0, 4480, 1440));
    }

    #[test]
    fn unknown_display_lists_available_names() {
        let ds = [display("eDP-1", rect(0, 0, 10, 10), 1.0)];
        let err = resolve_target(&Target::Display("HDMI-1".into()), &ds).unwrap_err();
        assert_eq!(err.code(), "no_display");
        assert!(err.to_string().contains("eDP-1"));
    }

    #[test]
    fn display_or_region_without_displays_is_no_display() {
        let err = resolve_target(&Target::Region(rect(0, 0, 1, 1)), &[]).unwrap_err();
        assert_eq!(err.code(), "no_display");
    }

    #[test]
    fn region_outside_desktop_is_rejected() {
        let ds = [display("A", rect(0, 0, 100, 100), 1.0)];
        let err = resolve_target(&Target::Region(rect(50, 50, 51, 10)), &ds).unwrap_err();
        assert_eq!(err.code(), "invalid_region");
    }

    #[test]
    fn pixels_at_scale_one() {
        let crop = Crop { target: rect(10, 20, 30, 40), bounds: rect(0, 0, 100, 100) };
        assert_eq!(
            to_pixels(&crop, 100, 100).unwrap(),
            PixelRect { x: 10, y: 20, width: 30, height: 40 }
        );
    }

    #[test]
    fn pixels_scale_with_image_size() {
        // A 2x image of a 100x50 logical desktop.
        let crop = Crop { target: rect(50, 0, 50, 50), bounds: rect(0, 0, 100, 50) };
        assert_eq!(
            to_pixels(&crop, 200, 100).unwrap(),
            PixelRect { x: 100, y: 0, width: 100, height: 100 }
        );
    }

    #[test]
    fn pixels_account_for_negative_origin() {
        let crop = Crop { target: rect(-100, 0, 100, 100), bounds: rect(-100, 0, 300, 100) };
        assert_eq!(
            to_pixels(&crop, 300, 100).unwrap(),
            PixelRect { x: 0, y: 0, width: 100, height: 100 }
        );
    }
}
