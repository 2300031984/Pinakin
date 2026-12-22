//! Keeps the window and tray in step with the daemon: polls its status
//! every second, and watches the output folders and the audit log, so the
//! gallery and activity pages update without a restart (M6).

use std::fs;
use std::time::{Duration, SystemTime};

use pinakin_app::gallery;
use pinakin_app::status::StatusView;
use pinakin_core::Config;
use tauri::{AppHandle, Emitter, Manager};

use crate::{AppState, lock};

const TICK: Duration = Duration::from_secs(1);
/// Folders and the log are checked every this many ticks.
const FILES_EVERY: u64 = 2;

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(run(app));
}

/// Wakes the loop now, after an action that changes the daemon's state.
pub fn poke(app: &AppHandle) {
    app.state::<AppState>().poke.notify_one();
}

/// Polls the daemon once; tells the window and tray if anything changed.
pub async fn refresh_status(app: &AppHandle) -> StatusView {
    let state = app.state::<AppState>();
    let view = StatusView::from(state.daemon.status().await);
    let changed = {
        let mut last = lock(&state.status);
        let changed = *last != view;
        *last = view.clone();
        changed
    };
    if changed {
        let _ = app.emit("status", &view);
        if let Some(tray) = lock(&state.tray).as_ref() {
            tray.update(&view);
        }
    }
    view
}

type FileSig = (Option<u64>, Option<(u64, Option<SystemTime>)>);

fn file_signatures(state: &AppState) -> FileSig {
    let recording = crate::commands::recording_paths(state);
    let captures = Config::load(&state.config_path).ok().map(|c| gallery::fingerprint(&c, &recording));
    let audit = state
        .audit_path
        .as_deref()
        .and_then(|p| fs::metadata(p).ok())
        .map(|m| (m.len(), m.modified().ok()));
    (captures, audit)
}

async fn run(app: AppHandle) {
    let mut files: Option<FileSig> = None;
    let mut tick: u64 = 0;
    loop {
        refresh_status(&app).await;
        if tick.is_multiple_of(FILES_EVERY) {
            let handle = app.clone();
            let now = tokio::task::spawn_blocking(move || file_signatures(&handle.state::<AppState>()))
                .await
                .unwrap_or_default();
            if let Some(before) = &files {
                if now.0 != before.0 {
                    let _ = app.emit("captures-changed", ());
                }
                if now.1 != before.1 {
                    let _ = app.emit("activity-changed", ());
                }
            }
            files = Some(now);
        }
        tick += 1;
        let state = app.state::<AppState>();
        tokio::select! {
            _ = tokio::time::sleep(TICK) => {}
            _ = state.poke.notified() => {}
        }
    }
}
