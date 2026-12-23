//! The tray icon (5.6): its colour follows the daemon (grey idle, red
//! recording, violet private mode), and its menu has the quick actions.

use std::sync::Mutex;

use pinakin_app::select::Mode;
use pinakin_app::status::{StatusView, TrayState};
use pinakin_daemon::protocol::{PrivateArgs, RecordArgs, Request, ScreenshotArgs, StopArgs};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Emitter, Manager, Wry};

use crate::{AppState, commands, desktop, live, lock};

const IDLE: &[u8] = include_bytes!("../icons/tray-idle.png");
const RECORDING: &[u8] = include_bytes!("../icons/tray-recording.png");
const PRIVATE: &[u8] = include_bytes!("../icons/tray-private.png");

pub struct Tray {
    icon: TrayIcon<Wry>,
    status: MenuItem<Wry>,
    record: MenuItem<Wry>,
    private: CheckMenuItem<Wry>,
    /// What the tray shows now, to change only what differs.
    shown: Mutex<Option<(TrayState, String, bool)>>,
}

fn icon_for(state: TrayState) -> &'static [u8] {
    match state {
        TrayState::Stopped | TrayState::Idle => IDLE,
        TrayState::Recording => RECORDING,
        TrayState::Private => PRIVATE,
    }
}

pub fn create(app: &AppHandle) -> tauri::Result<Tray> {
    let none = None::<&str>;
    let status = MenuItem::with_id(app, "status", "Connecting to the daemon…", false, none)?;
    let select = MenuItem::with_id(app, "select", "Screenshot of an area…", true, none)?;
    let shot = MenuItem::with_id(app, "shot", "Screenshot of the whole screen", true, none)?;
    let select_record = MenuItem::with_id(app, "select_record", "Record an area…", true, none)?;
    let record = MenuItem::with_id(app, "record", "Start recording", true, none)?;
    let private = CheckMenuItem::with_id(app, "private", "Private mode", true, false, none)?;
    let open = MenuItem::with_id(app, "open", "Open Pinakin", true, none)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, none)?;
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &PredefinedMenuItem::separator(app)?,
            &select,
            &shot,
            &select_record,
            &record,
            &private,
            &PredefinedMenuItem::separator(app)?,
            &open,
            &quit,
        ],
    )?;
    let icon = TrayIconBuilder::with_id("pinakin")
        .icon(Image::from_bytes(IDLE)?)
        .tooltip("Pinakin")
        .menu(&menu)
        .on_menu_event(on_menu)
        .build(app)?;
    Ok(Tray { icon, status, record, private, shown: Mutex::new(None) })
}

impl Tray {
    pub fn update(&self, view: &StatusView) {
        let next = (view.tray_state(), view.summary(), view.is_recording());
        let mut shown = lock(&self.shown);
        if shown.as_ref() == Some(&next) {
            // Keep the check mark right even if a click toggled it.
            let _ = self.private.set_checked(view.private_mode);
            return;
        }
        let (state, summary, recording) = &next;
        if shown.as_ref().map(|s| s.0) != Some(*state)
            && let Ok(image) = Image::from_bytes(icon_for(*state))
        {
            let _ = self.icon.set_icon(Some(image));
        }
        let _ = self.status.set_text(summary);
        let _ = self.icon.set_tooltip(Some(format!("Pinakin: {summary}")));
        let _ = self.record.set_text(if *recording { "Stop recording" } else { "Start recording" });
        let _ = self.private.set_checked(view.private_mode);
        *shown = Some(next);
    }
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    let request = match event.id().as_ref() {
        id @ ("select" | "select_record") => {
            let mode = if id == "select" { Mode::Shot } else { Mode::Record };
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = commands::select_open(&app, mode).await {
                    tracing::warn!(code = %e.code, "tray selection failed: {e}");
                    desktop::announce(&app, "Couldn't select an area", &e.message).await;
                }
            });
            return;
        }
        "shot" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = commands::take_screenshot(&app, ScreenshotArgs::default()).await {
                    tracing::warn!(code = %e.code, "tray screenshot failed: {e}");
                    let _ = app.emit("toast", &e);
                }
            });
            return;
        }
        "record" => {
            let recording = lock(&app.state::<AppState>().status).is_recording();
            if recording {
                Request::RecordStop(StopArgs::default())
            } else {
                Request::RecordStart(RecordArgs::default())
            }
        }
        "private" => Request::SetPrivateMode(PrivateArgs { on: None }),
        "open" => return desktop::show_window(app),
        "quit" => return app.exit(0),
        _ => return,
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = app.state::<AppState>().daemon.request(request).await;
        live::poke(&app);
        if let Err(e) = result {
            tracing::warn!(code = %e.code, "tray action failed: {e}");
            let _ = app.emit("toast", &e);
        }
    });
}
