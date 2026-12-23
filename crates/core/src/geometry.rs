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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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
    Some(Rect { x: left as i32, y: top as i32, width: (right - left) as u32, height: (bottom - top) as u32 })
}

/// Resolves a [`Target`] against the display layout. `Full` needs no crop.
/// Refuses a layout whose displays' scales differ or are unknown. Crops map
/// logical coordinates onto the portal image with one scale (D21), so
/// scoped screenshots and drawn areas (D98) need this to hold.
pub fn check_uniform_scale(displays: &[Display]) -> Result<()> {
    // shortcut: mixed-scale layouts are unsupported, upgrade when portal pixel mapping is verified.
    if displays.iter().any(|d| !d.scale.is_finite() || d.scale <= 0.0 || d.scale != displays[0].scale) {
        return Err(Error::InvalidRegion(
            "scoped screenshots are unavailable when display scales differ or are unknown".into(),
        ));
    }
    Ok(())
}

pub fn resolve_target(target: &Target, displays: &[Display]) -> Result<Option<Crop>> {
    if *target == Target::Full {
        return Ok(None);
    }
    let bounds = desktop_bounds(displays)
        .ok_or_else(|| Error::NoDisplay("the compositor reported no displays".into()))?;
    check_uniform_scale(displays)?;
    let rect = match target {
        Target::Full => unreachable!(),
        Target::Display(name) => {
            displays
                .iter()
                .find(|d| &d.name == name)
                .ok_or_else(|| {
                    let known: Vec<&str> = displays.iter().map(|d| d.name.as_str()).collect();
                    Error::NoDisplay(format!("no display named {name:?}; available: {}", known.join(", ")))
                })?
                .logical
        }
        Target::Region(rect) => {
            if !bounds.contains(rect) {
                return Err(Error::InvalidRegion(format!("{rect} is outside the desktop {bounds}")));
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
        return Err(Error::InvalidRegion(format!("{target} is outside the desktop {bounds}")));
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

/// An area the user drew on one display, in logical pixels from that
/// display's top-left corner. Fractional: at scale 1.25 or 1.5 a pointer
/// lands between logical pixels, on a physical one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    /// The area, clamped to a `width` by `height` display. `None` if it is
    /// not finite or has no size left.
    pub fn clamped(&self, width: u32, height: u32) -> Option<Area> {
        let all = [self.x, self.y, self.width, self.height];
        if all.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let (w, h) = (f64::from(width), f64::from(height));
        let x0 = self.x.clamp(0.0, w);
        let y0 = self.y.clamp(0.0, h);
        let x1 = (self.x + self.width).clamp(0.0, w);
        let y1 = (self.y + self.height).clamp(0.0, h);
        (x1 > x0 && y1 > y0).then_some(Area { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
    }
}

impl fmt::Display for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2},{:.2} {:.2}x{:.2}", self.x, self.y, self.width, self.height)
    }
}

/// Maps `area` on the display at `display` (logical) to pixels of an image
/// of the whole desktop `bounds` that is `img_w` by `img_h` pixels. Each
/// edge goes to the nearest pixel boundary, so at scale 1.25 or 1.5 the crop
/// is the pixels the user saw inside the rectangle, and never reaches past
/// the display.
pub fn area_to_pixels(
    display: &Rect,
    bounds: &Rect,
    area: &Area,
    img_w: u32,
    img_h: u32,
) -> Result<PixelRect> {
    let shown = to_pixels(&Crop { target: *display, bounds: *bounds }, img_w, img_h)?;
    let area = area
        .clamped(display.width, display.height)
        .ok_or_else(|| Error::InvalidRegion(format!("the area {area} has no part on the display")))?;
    let fx = f64::from(img_w) / f64::from(bounds.width);
    let fy = f64::from(img_h) / f64::from(bounds.height);
    let (ox, oy) = (f64::from(display.x - bounds.x), f64::from(display.y - bounds.y));
    let edge =
        |logical: f64, f: f64, lo: u32, len: u32| ((logical * f).round().max(0.0) as u32).clamp(lo, lo + len);
    let x0 = edge(ox + area.x, fx, shown.x, shown.width);
    let y0 = edge(oy + area.y, fy, shown.y, shown.height);
    let x1 = edge(ox + area.x + area.width, fx, shown.x, shown.width);
    let y1 = edge(oy + area.y + area.height, fy, shown.y, shown.height);
    if x1 <= x0 || y1 <= y0 {
        return Err(Error::InvalidRegion(format!("the area {area} is smaller than one pixel")));
    }
    Ok(PixelRect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area { x, y, width, height }
    }

    fn px(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
        PixelRect { x, y, width, height }
    }

    #[test]
    fn areas_are_exact_at_scale_1_25() {
        // A 1920x1080 monitor at 1.25 is 1536x864 logical.
        let d = rect(0, 0, 1536, 864);
        // A pointer at physical pixel 126 reports logical 100.8.
        let a = area(100.8, 50.4, 200.0, 100.0);
        assert_eq!(area_to_pixels(&d, &d, &a, 1920, 1080).unwrap(), px(126, 63, 250, 125));
        // One physical pixel is 0.8 logical.
        let one = area(0.8, 0.8, 0.8, 0.8);
        assert_eq!(area_to_pixels(&d, &d, &one, 1920, 1080).unwrap(), px(1, 1, 1, 1));
    }

    #[test]
    fn areas_are_exact_at_scale_1_5() {
        // 1920x1080 at 1.5 is 1280x720 logical; physical pixel 31 is 20.666… logical.
        let d = rect(0, 0, 1280, 720);
        let a = area(31.0 / 1.5, 2.0 / 1.5, 300.0 / 1.5, 151.0 / 1.5);
        assert_eq!(area_to_pixels(&d, &d, &a, 1920, 1080).unwrap(), px(31, 2, 300, 151));
        let whole = area(0.0, 0.0, 1280.0, 720.0);
        assert_eq!(area_to_pixels(&d, &d, &whole, 1920, 1080).unwrap(), px(0, 0, 1920, 1080));
    }

    #[test]
    fn areas_on_a_second_display_are_offset_and_kept_inside_it() {
        // Two 100x100 monitors at scale 2, side by side: a 400x200 image.
        let bounds = rect(0, 0, 200, 100);
        let b = rect(100, 0, 100, 100);
        let a = area(10.5, 20.25, 30.0, 40.0);
        assert_eq!(area_to_pixels(&b, &bounds, &a, 400, 200).unwrap(), px(221, 41, 60, 80));
        // Dragging past the edge stops at the display's edge, not the next one.
        let past = area(-20.0, 90.0, 500.0, 50.0);
        assert_eq!(area_to_pixels(&b, &bounds, &past, 400, 200).unwrap(), px(200, 180, 200, 20));
    }

    #[test]
    fn empty_or_broken_areas_are_refused() {
        let d = rect(0, 0, 100, 100);
        for a in [area(0.0, 0.0, 0.0, 10.0), area(150.0, 0.0, 10.0, 10.0), area(f64::NAN, 0.0, 1.0, 1.0)] {
            let err = area_to_pixels(&d, &d, &a, 100, 100).unwrap_err();
            assert_eq!(err.code(), "invalid_region", "{a:?}");
        }
        // Under half a pixel rounds to nothing.
        let err = area_to_pixels(&d, &d, &area(10.1, 10.1, 0.2, 5.0), 100, 100).unwrap_err();
        assert_eq!(err.code(), "invalid_region");
    }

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
        let ds = [display("A", rect(0, 0, 1920, 1080), 1.0), display("B", rect(-1280, 200, 1280, 1024), 1.0)];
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
        let ds =
            [display("eDP-1", rect(0, 0, 1920, 1080), 1.0), display("DP-2", rect(1920, 0, 2560, 1440), 1.0)];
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
        assert_eq!(to_pixels(&crop, 100, 100).unwrap(), PixelRect { x: 10, y: 20, width: 30, height: 40 });
    }

    #[test]
    fn pixels_scale_with_image_size() {
        // A 2x image of a 100x50 logical desktop.
        let crop = Crop { target: rect(50, 0, 50, 50), bounds: rect(0, 0, 100, 50) };
        assert_eq!(to_pixels(&crop, 200, 100).unwrap(), PixelRect { x: 100, y: 0, width: 100, height: 100 });
    }

    #[test]
    fn pixels_account_for_negative_origin() {
        let crop = Crop { target: rect(-100, 0, 100, 100), bounds: rect(-100, 0, 300, 100) };
        assert_eq!(to_pixels(&crop, 300, 100).unwrap(), PixelRect { x: 0, y: 0, width: 100, height: 100 });
    }
}
