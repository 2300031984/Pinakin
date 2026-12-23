//! Monitor layout from the Wayland compositor (`wl_output` + `xdg-output`).
//!
//! This is a short-lived client: it connects, collects every output's name,
//! logical position and size, and current mode, then disconnects.

use wayland_client::protocol::{wl_output, wl_registry};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::xdg_output::zv1::client::{zxdg_output_manager_v1, zxdg_output_v1};

use crate::error::{Error, Result};
use crate::geometry::{Display, Rect};

#[derive(Default)]
struct Output {
    wl: Option<wl_output::WlOutput>,
    name: Option<String>,
    mode: Option<(i32, i32)>,
    rotated: bool,
    position: Option<(i32, i32)>,
    size: Option<(i32, i32)>,
}

#[derive(Default)]
struct State {
    outputs: Vec<Output>,
    manager: Option<zxdg_output_manager_v1::ZxdgOutputManagerV1>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_output" => {
                    let index = state.outputs.len();
                    let wl = registry.bind(name, version.min(4), qh, index);
                    state.outputs.push(Output { wl: Some(wl), ..Default::default() });
                }
                "zxdg_output_manager_v1" => {
                    state.manager = Some(registry.bind(name, version.min(3), qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_output::WlOutput, usize> for State {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let out = &mut state.outputs[*index];
        match event {
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. }
                if flags.contains(wl_output::Mode::Current) =>
            {
                out.mode = Some((width, height));
            }
            wl_output::Event::Geometry { transform: WEnum::Value(t), .. } => {
                use wl_output::Transform;
                out.rotated = matches!(
                    t,
                    Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
                );
            }
            wl_output::Event::Name { name } => out.name = Some(name),
            _ => {}
        }
    }
}

impl Dispatch<zxdg_output_v1::ZxdgOutputV1, usize> for State {
    fn event(
        state: &mut Self,
        _: &zxdg_output_v1::ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let out = &mut state.outputs[*index];
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => out.position = Some((x, y)),
            zxdg_output_v1::Event::LogicalSize { width, height } => out.size = Some((width, height)),
            zxdg_output_v1::Event::Name { name } if out.name.is_none() => out.name = Some(name),
            _ => {}
        }
    }
}

delegate_noop!(State: ignore zxdg_output_manager_v1::ZxdgOutputManagerV1);

/// Lists the compositor's monitors. Blocking: call from a blocking context.
pub fn query() -> Result<Vec<Display>> {
    let conn = Connection::connect_to_env()
        .map_err(|e| Error::NoDisplay(format!("cannot connect to the Wayland compositor: {e}")))?;
    let wayland_err = |e: wayland_client::DispatchError| {
        Error::NoDisplay(format!("Wayland protocol error: {e}"))
    };

    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State::default();
    queue.roundtrip(&mut state).map_err(wayland_err)?;

    let manager = state.manager.clone().ok_or_else(|| {
        Error::NoDisplay("the compositor does not support xdg-output".into())
    })?;
    for (index, out) in state.outputs.iter().enumerate() {
        if let Some(wl) = &out.wl {
            manager.get_xdg_output(wl, &qh, index);
        }
    }
    queue.roundtrip(&mut state).map_err(wayland_err)?;

    let displays = state
        .outputs
        .iter()
        .enumerate()
        .filter_map(|(i, out)| to_display(i, out))
        .collect();
    Ok(displays)
}

fn to_display(index: usize, out: &Output) -> Option<Display> {
    let (x, y) = out.position?;
    let (w, h) = out.size?;
    if w <= 0 || h <= 0 {
        return None;
    }
    let scale = match out.mode {
        Some((mw, mh)) => {
            let physical_w = if out.rotated { mh } else { mw };
            f64::from(physical_w) / f64::from(w)
        }
        None => 0.0, // Unknown, so scoped screenshots can fail closed.
    };
    Some(Display {
        name: out.name.clone().unwrap_or_else(|| format!("output-{index}")),
        logical: Rect { x, y, width: w as u32, height: h as u32 },
        scale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(mode: Option<(i32, i32)>, rotated: bool) -> Output {
        Output {
            name: Some("DP-1".into()),
            mode,
            rotated,
            position: Some((1920, 0)),
            size: Some((1280, 720)),
            ..Default::default()
        }
    }

    #[test]
    fn scale_is_physical_over_logical() {
        let d = to_display(0, &output(Some((2560, 1440)), false)).unwrap();
        assert_eq!(d.name, "DP-1");
        assert_eq!(d.logical, Rect { x: 1920, y: 0, width: 1280, height: 720 });
        assert_eq!(d.scale, 2.0);
    }

    #[test]
    fn rotated_output_uses_mode_height() {
        let mut out = output(Some((2560, 1440)), true); // native mode, panel rotated
        out.size = Some((720, 1280));
        assert_eq!(to_display(0, &out).unwrap().scale, 2.0);
    }

    #[test]
    fn output_without_logical_geometry_is_skipped() {
        let mut out = output(None, false);
        out.position = None;
        assert!(to_display(0, &out).is_none());
    }

    #[test]
    fn unnamed_output_gets_index_name() {
        let mut out = output(None, false);
        out.name = None;
        let d = to_display(3, &out).unwrap();
        assert_eq!(d.name, "output-3");
        assert_eq!(d.scale, 0.0);
    }
}
