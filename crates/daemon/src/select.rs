//! Drag-to-select (D98). The daemon takes one screenshot of the whole
//! desktop, the "frozen frame", for the app's overlay to show. The user
//! draws an area on it; the daemon crops that area into the screenshot
//! folder and drops the frame. The frame never leaves the daemon's private
//! folder (`$XDG_RUNTIME_DIR/pinakin/frozen`, mode 0700), and it is removed
//! on save, on discard, when private mode comes on, after
//! [`FROZEN_TTL_SECS`](crate::protocol::FROZEN_TTL_SECS) if the app goes
//! away, and when the daemon starts.

use std::fs::{self, DirBuilder, Permissions};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use pinakin_core::geometry::{area_to_pixels, check_uniform_scale, desktop_bounds};
use pinakin_core::{Capture, Config, Display};

use crate::consent;
use crate::protocol::{
    Activity, ActivityKind, Client, ErrorReply, Frozen, SelectDiscardArgs, SelectSaveArgs,
};
use crate::server::{Pending, Shooting, State, connect_bus};

/// The smallest side of a saved selection, in logical pixels. Anything
/// smaller is a click or a slip of the mouse, and saves nothing.
pub const MIN_SELECTION: f64 = 4.0;

/// The frame the overlay is showing, if any. One at a time.
pub(crate) type Slot = Arc<Mutex<Option<Frame>>>;

#[derive(Debug, Clone)]
pub(crate) struct Frame {
    id: String,
    path: PathBuf,
    width: u32,
    height: u32,
    displays: Vec<Display>,
}

pub(crate) fn frozen_dir(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("frozen")
}

/// Removes every frame a previous daemon left behind.
pub(crate) fn sweep(runtime_dir: &Path) {
    let Ok(entries) = fs::read_dir(frozen_dir(runtime_dir)) else { return };
    for entry in entries.flatten() {
        match fs::remove_file(entry.path()) {
            Ok(()) => tracing::info!(path = %entry.path().display(), "removed a stale frozen frame"),
            Err(e) => {
                tracing::warn!(path = %entry.path().display(), error = %e, "could not remove a frozen frame")
            }
        }
    }
}

fn gone() -> ErrorReply {
    ErrorReply::new(
        "selection_gone",
        "the selection was cancelled or timed out, or private mode came on; select again",
    )
}

/// Drops the frame, if there is one, and removes its file.
pub(crate) fn drop_frame(slot: &Slot) -> bool {
    let frame = slot.lock().unwrap().take();
    match frame {
        Some(frame) => {
            remove(&frame.path);
            true
        }
        None => false,
    }
}

fn remove(path: &Path) {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(path = %path.display(), error = %e, "could not remove a frozen frame");
    }
}

/// Takes the frozen frame. A frame still open from an earlier selection is
/// dropped first.
pub(crate) async fn freeze(client: &Client, state: &State) -> Result<Frozen, ErrorReply> {
    let _pending = Pending::new(&state.pending);
    let opts = &state.opts;
    let source = opts.displays.clone();
    let displays = tokio::task::spawn_blocking(move || source.displays())
        .await
        .map_err(|e| ErrorReply::new("internal", e.to_string()))??;
    if displays.is_empty() {
        return Err(ErrorReply::new("no_display", "the compositor reported no displays"));
    }
    // The overlay and the crop both map the frame with one scale, as scoped
    // screenshots do, so mixed or unknown scales are refused before the portal
    // is asked.
    check_uniform_scale(&displays).map_err(|_| {
        ErrorReply::new(
            "invalid_region",
            "selecting an area is unavailable when display scales differ or are unknown; \
             `pinakin shot` still takes the whole screen",
        )
    })?;
    let dir = frozen_dir(&opts.runtime_dir);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .and_then(|()| fs::set_permissions(&dir, Permissions::from_mode(0o700)))
        .map_err(|e| ErrorReply::new("io", format!("creating {}: {e}", dir.display())))?;
    drop_frame(&state.frozen);

    let _turn = state.capture_lock.lock().await;
    // Private mode may have come on while this request waited.
    if state.private_mode() {
        return Err(consent::private_mode_error());
    }
    let activity = Activity {
        kind: ActivityKind::Screenshot,
        client: client.clone(),
        target: "all displays, to select an area".to_owned(),
    };
    let _shooting = Shooting::new(state, activity);
    let conn = connect_bus(opts.bus_address.as_deref()).await?;
    let capture = pinakin_core::screenshot::freeze(&conn, &dir, opts.portal_timeout).await?;
    if state.private_mode() {
        remove(&capture.path);
        return Err(consent::private_mode_error());
    }
    let _ = fs::set_permissions(&capture.path, Permissions::from_mode(0o600));

    let id = format!("frozen-{}", state.next_frozen.fetch_add(1, Ordering::SeqCst) + 1);
    let frame = Frame {
        id: id.clone(),
        path: capture.path.clone(),
        width: capture.width,
        height: capture.height,
        displays: displays.clone(),
    };
    *state.frozen.lock().unwrap() = Some(frame);

    // If the app goes away without saving or discarding, the frame goes too.
    let (slot, ttl, timed) = (state.frozen.clone(), opts.frozen_ttl, id.clone());
    tokio::spawn(async move {
        tokio::time::sleep(ttl).await;
        let expired = {
            let mut frame = slot.lock().unwrap();
            if frame.as_ref().is_some_and(|f| f.id == timed) { frame.take() } else { None }
        };
        if let Some(frame) = expired {
            tracing::info!(id = %frame.id, "a frozen frame timed out");
            remove(&frame.path);
        }
    });
    tracing::info!(%id, client = %client.name, "froze the screen for a selection");
    Ok(Frozen { id, path: capture.path, width: capture.width, height: capture.height, displays })
}

/// Saves the area as a screenshot. A mistake in the area (too small, wrong
/// display) keeps the frame, so the user can draw again; anything else
/// drops it, saved or not.
pub(crate) async fn save(
    args: SelectSaveArgs,
    client: &Client,
    state: &State,
) -> Result<Capture, ErrorReply> {
    let frame = match state.frozen.lock().unwrap().as_ref() {
        Some(f) if f.id == args.id => f.clone(),
        _ => return Err(gone()),
    };
    let display = frame.displays.iter().find(|d| d.name == args.display).ok_or_else(|| {
        ErrorReply::new(
            "no_display",
            format!("no display named {:?} when the screen was frozen", args.display),
        )
    })?;
    let d = display.logical;
    let area = args.area.clamped(d.width, d.height).ok_or_else(|| {
        ErrorReply::new(
            "invalid_region",
            format!("the area {} is not on display {}", args.area, args.display),
        )
    })?;
    if area.width < MIN_SELECTION || area.height < MIN_SELECTION {
        return Err(ErrorReply::new(
            "invalid_region",
            format!(
                "the area must be at least {MIN_SELECTION}×{MIN_SELECTION} pixels; this one is {:.0}×{:.0}",
                area.width, area.height
            ),
        ));
    }
    let bounds = desktop_bounds(&frame.displays)
        .ok_or_else(|| ErrorReply::new("no_display", "the compositor reported no displays"))?;
    let px = area_to_pixels(&d, &bounds, &area, frame.width, frame.height)?;
    let config = Config::load(&state.opts.config_path)?;

    // From here on the selection ends, whatever happens.
    {
        let mut slot = state.frozen.lock().unwrap();
        if slot.as_ref().is_none_or(|f| f.id != frame.id) {
            return Err(gone());
        }
        *slot = None;
    }
    let (source, dir, format) =
        (frame.path.clone(), config.output.screenshot_dir, config.output.screenshot_format);
    let saved =
        tokio::task::spawn_blocking(move || pinakin_core::screenshot::save_area(&source, &dir, format, px))
            .await
            .map_err(|e| ErrorReply::new("internal", e.to_string()));
    remove(&frame.path);
    let capture = saved??;
    if state.private_mode() {
        remove(&capture.path);
        return Err(consent::private_mode_error());
    }
    tracing::info!(path = %capture.path.display(), client = %client.name, area = %area, "selection saved");
    Ok(capture)
}

/// Drops the frame without saving anything.
pub(crate) fn discard(args: &SelectDiscardArgs, state: &State) -> bool {
    let frame = {
        let mut slot = state.frozen.lock().unwrap();
        if slot.as_ref().is_some_and(|f| f.id == args.id) { slot.take() } else { None }
    };
    match frame {
        Some(frame) => {
            remove(&frame.path);
            true
        }
        None => false,
    }
}
