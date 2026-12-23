//! The commands the window calls. Captures go through the daemon as the
//! user client `app`; the UI reads the output folders, the audit log and
//! the config file itself, so browsing doesn't fill the audit log.

use std::path::{Path, PathBuf};

use chrono::DateTime;
use pinakin_app::activity::{self, Row};
use pinakin_app::agents::{self, Agents};
use pinakin_app::gallery::{self, Item};
use pinakin_app::select::{self, Mode};
use pinakin_app::settings::{self, Settings};
use pinakin_app::shortcuts::{self, Bind, Compositor};
use pinakin_app::status::StatusView;
use pinakin_app::{Result, UiError, autostart, hiding, thumbs};
use pinakin_core::captures::CaptureKind;
use pinakin_core::{Area, Capture, Config, Display, Rect};
use pinakin_daemon::audit;
use pinakin_daemon::protocol::{
    ActiveRecording, Frozen, PrivateArgs, PrivateState, RecordArgs, Reply, Request, SavedRecording, ScreenshotArgs,
    SelectDiscardArgs, SelectSaveArgs, StopArgs,
};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Manager, State};

use crate::daemon::unexpected;
use crate::{AppState, desktop, live, lock};

type AppS<'a> = State<'a, AppState>;

/// Most audit rows the activity page shows.
const MAX_ACTIVITY: usize = 2000;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| UiError::new("internal", e.to_string()))?
}

fn config(state: &AppState) -> Result<Config> {
    Ok(Config::load(&state.config_path)?)
}

fn audit_entries(state: &AppState) -> Result<Vec<audit::Entry>> {
    match &state.audit_path {
        Some(path) => audit::read(path).map_err(|e| UiError::io(format!("reading {}", path.display()), e)),
        None => Ok(Vec::new()),
    }
}

async fn daemon(app: &AppHandle, request: Request) -> Result<Reply> {
    let result = app.state::<AppState>().daemon.request(request).await;
    live::poke(app);
    result
}

#[tauri::command]
pub async fn status(state: AppS<'_>) -> Result<StatusView> {
    Ok(StatusView::from(state.daemon.status().await))
}

#[tauri::command]
pub async fn start_daemon(app: AppHandle) -> Result<StatusView> {
    match daemon(&app, Request::Status).await? {
        Reply::Status(s) => Ok(StatusView::from(Some(s))),
        _ => Err(unexpected()),
    }
}

#[tauri::command]
pub async fn displays(app: AppHandle) -> Result<Vec<Display>> {
    match daemon(&app, Request::ListDisplays).await? {
        Reply::Displays(d) => Ok(d.displays),
        _ => Err(unexpected()),
    }
}

#[tauri::command]
pub async fn screenshot(app: AppHandle, display: Option<String>, region: Option<Rect>) -> Result<Capture> {
    take_screenshot(&app, ScreenshotArgs { display, region, ..ScreenshotArgs::default() }).await
}

/// Takes a screenshot with the window hidden, so it isn't in the picture
/// (O12, D91). The window comes back afterwards, also on errors.
pub async fn take_screenshot(app: &AppHandle, args: ScreenshotArgs) -> Result<Capture> {
    let window = desktop::main_window(app);
    let reply =
        hiding::without_window(window.as_ref(), hiding::SETTLE, daemon(app, Request::Screenshot(args)));
    match reply.await? {
        Reply::Screenshot(c) => Ok(c),
        _ => Err(unexpected()),
    }
}

#[tauri::command]
pub async fn record_start(app: AppHandle, display: Option<String>) -> Result<ActiveRecording> {
    let args = RecordArgs { display, ..RecordArgs::default() };
    match daemon(&app, Request::RecordStart(args)).await? {
        Reply::RecordingStarted(r) => Ok(r),
        _ => Err(unexpected()),
    }
}

#[tauri::command]
pub async fn record_stop(app: AppHandle, id: Option<String>) -> Result<SavedRecording> {
    match daemon(&app, Request::RecordStop(StopArgs { id })).await? {
        Reply::RecordingSaved(r) => Ok(r),
        _ => Err(unexpected()),
    }
}

#[tauri::command]
pub async fn set_private(app: AppHandle, on: Option<bool>) -> Result<PrivateState> {
    match daemon(&app, Request::SetPrivateMode(PrivateArgs { on })).await? {
        Reply::PrivateMode(p) => Ok(p),
        _ => Err(unexpected()),
    }
}

/// Files the daemon is recording into right now.
pub fn recording_paths(state: &AppState) -> Vec<PathBuf> {
    lock(&state.status).recordings.iter().map(|r| r.path.clone()).collect()
}

#[tauri::command]
pub async fn captures(app: AppHandle) -> Result<Vec<Item>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let recording = recording_paths(&state);
        gallery::items(&config(&state)?, &audit_entries(&state)?, &recording)
    })
    .await
}

/// A capture's thumbnail file, to show through the asset protocol.
#[tauri::command]
pub async fn thumbnail(app: AppHandle, path: PathBuf) -> Result<PathBuf> {
    let state = app.state::<AppState>();
    let _turn = state.thumbnail_jobs.acquire().await.map_err(|e| UiError::new("internal", e.to_string()))?;
    let handle = app.clone();
    blocking(move || {
        let state = handle.state::<AppState>();
        let file = gallery::owned(&path, &config(&state)?)?;
        let dir =
            state.thumbs_dir.as_deref().ok_or_else(|| UiError::new("no_cache_dir", "no cache folder"))?;
        thumbs::thumbnail(dir, &file)
    })
    .await
}

#[tauri::command]
pub async fn delete_capture(app: AppHandle, path: PathBuf) -> Result<()> {
    blocking(move || {
        let state = app.state::<AppState>();
        let config = config(&state)?;
        let file = gallery::owned(&path, &config)?;
        if let Some(dir) = &state.thumbs_dir {
            thumbs::forget(dir, &file);
        }
        gallery::delete(&file, &config)
    })
    .await
}

#[tauri::command]
pub fn open_capture(state: AppS<'_>, path: PathBuf) -> Result<()> {
    desktop::open(&gallery::owned(&path, &config(&state)?)?)
}

#[tauri::command]
pub async fn show_capture(state: AppS<'_>, path: PathBuf) -> Result<()> {
    let file = gallery::owned(&path, &config(&state)?)?;
    desktop::show_in_folder(&file).await
}

/// Opens one of Pinakin's places: `screenshots`, `recordings`, `config`
/// or `audit`.
#[tauri::command]
pub fn open_place(state: AppS<'_>, place: String) -> Result<()> {
    let folder = |dir: &Path| -> Result<()> {
        std::fs::create_dir_all(dir).map_err(|e| UiError::io(format!("creating {}", dir.display()), e))?;
        desktop::open(dir)
    };
    let file_or_folder = |file: &Path| -> Result<()> {
        if file.is_file() { desktop::open(file) } else { folder(file.parent().unwrap_or(file)) }
    };
    match place.as_str() {
        "screenshots" => folder(&config(&state)?.output.screenshot_dir),
        "recordings" => folder(&config(&state)?.output.video_dir),
        "config" => file_or_folder(&state.config_path),
        "audit" => match &state.audit_path {
            Some(path) => file_or_folder(path),
            None => Err(UiError::new("no_state_dir", "no state folder for the audit log")),
        },
        _ => Err(UiError::invalid(format!("unknown place {place:?}"))),
    }
}

#[tauri::command]
pub async fn copy_text(app: AppHandle, text: String) -> Result<()> {
    desktop::copy_text(&app, text).await
}

#[tauri::command]
pub async fn copy_image(app: AppHandle, path: PathBuf) -> Result<()> {
    let file = gallery::owned(&path, &config(&app.state::<AppState>())?)?;
    if gallery::kind(&file) != Some(CaptureKind::Screenshot) {
        return Err(UiError::invalid("only screenshots can be copied as images"));
    }
    desktop::copy_image(&app, &file).await
}

#[tauri::command]
pub async fn activity(app: AppHandle, limit: Option<usize>) -> Result<Vec<Row>> {
    let limit = limit.unwrap_or(500).clamp(1, MAX_ACTIVITY);
    blocking(move || Ok(activity::rows(&audit_entries(&app.state::<AppState>())?, limit))).await
}

#[tauri::command]
pub fn settings(state: AppS<'_>) -> Result<Settings> {
    settings::load(&state.config_path)
}

#[tauri::command]
pub fn set_setting(app: AppHandle, key: String, value: Value) -> Result<Settings> {
    let result = settings::set(&app.state::<AppState>().config_path, &key, &value);
    live::poke(&app);
    result
}

/// An agent allowed under "ask once".
#[derive(Debug, Serialize)]
pub struct Approval {
    client: String,
    /// When, in words: `21 Dec 2026 at 14:02`.
    since: String,
}

#[tauri::command]
pub fn approvals(state: AppS<'_>) -> Vec<Approval> {
    let Some(path) = &state.approvals_path else { return Vec::new() };
    pinakin_daemon::approval::remembered(path)
        .into_iter()
        .map(|(client, time)| Approval {
            client,
            since: DateTime::parse_from_rfc3339(&time)
                .map_or(time, |t| t.format("%-d %b %Y at %H:%M").to_string()),
        })
        .collect()
}

/// Forgets an agent's approval, so Pinakin asks again next time.
#[tauri::command]
pub fn revoke(state: AppS<'_>, client: String) -> Result<Vec<Approval>> {
    let path =
        state.approvals_path.as_deref().ok_or_else(|| UiError::new("no_state_dir", "no state folder"))?;
    pinakin_daemon::approval::forget(path, &client)
        .map_err(|e| UiError::io(format!("saving {}", path.display()), e))?;
    Ok(approvals(state))
}

#[tauri::command]
pub async fn agents(state: AppS<'_>) -> Result<Agents> {
    Ok(agents::agents(&state.pinakin_cmd, agents::search_path().as_deref()).await)
}

/// Connects (`connect = true`) or disconnects `claude` or `codex`.
#[tauri::command]
pub async fn connect_agent(state: AppS<'_>, agent: String, connect: bool) -> Result<Agents> {
    let search = agents::search_path();
    match agent.as_str() {
        "claude" => {
            let claude = agents::find_on_path("claude", search.as_deref())
                .ok_or_else(|| UiError::new("agent_not_installed", "the claude command is not on PATH"))?;
            agents::set_claude(&claude, &state.pinakin_cmd, connect).await?;
        }
        "codex" => {
            let path = agents::codex_config_path()
                .ok_or_else(|| UiError::new("no_home", "no home folder for Codex's config"))?;
            agents::set_codex(&path, &state.pinakin_cmd, connect)?;
        }
        other => return Err(UiError::invalid(format!("unknown agent {other:?}"))),
    }
    Ok(agents::agents(&state.pinakin_cmd, search.as_deref()).await)
}

#[derive(Debug, Serialize)]
pub struct Snippet {
    compositor: Compositor,
    /// Where it goes.
    target: &'static str,
    text: String,
}

#[derive(Debug, Serialize)]
pub struct Shortcuts {
    detected: Option<Compositor>,
    binds: Vec<Bind>,
    snippets: Vec<Snippet>,
    /// On niri: whether `pinakin.kdl` exists, and the line that includes it.
    niri: Option<NiriSetup>,
}

#[derive(Debug, Serialize)]
pub struct NiriSetup {
    file: String,
    saved: bool,
    included: bool,
    include_line: String,
}

/// `pinakin.kdl`, beside niri's `config.kdl`.
fn niri_file() -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let config = shortcuts::niri_config_path()?;
    let file = config.parent()?.join(shortcuts::NIRI_FILE);
    Some((config, file))
}

#[tauri::command]
pub fn shortcuts(state: AppS<'_>) -> Result<Shortcuts> {
    let mut binds = shortcuts::binds(&config(&state)?.hotkeys);
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let detected = shortcuts::detect(
        env("XDG_CURRENT_DESKTOP").as_deref(),
        env("NIRI_SOCKET").is_some(),
        env("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
    );
    let snippets = [Compositor::Niri, Compositor::Hyprland, Compositor::Cosmic]
        .into_iter()
        .map(|c| Snippet { compositor: c, target: shortcuts::target(c), text: shortcuts::snippet(c, &binds) })
        .collect();
    let mut niri = None;
    if detected == Some(Compositor::Niri)
        && let Some((config_path, file)) = niri_file()
    {
        let found = shortcuts::scan_niri(&config_path);
        shortcuts::annotate(&mut binds, &found);
        let included = std::fs::read_to_string(&config_path)
            .map(|t| {
                t.lines().any(|l| l.trim_start().starts_with("include") && l.contains(shortcuts::NIRI_FILE))
            })
            .unwrap_or(false);
        niri = Some(NiriSetup {
            file: pinakin_app::contract_home(&file),
            saved: file.exists(),
            included,
            include_line: format!("include \"{}\"", shortcuts::NIRI_FILE),
        });
    }
    Ok(Shortcuts { detected, binds, snippets, niri })
}

/// Writes Pinakin's binds to `pinakin.kdl` beside niri's config. Refuses to
/// replace a file Pinakin didn't write. Never touches `config.kdl` itself.
#[tauri::command]
pub fn save_niri_binds(state: AppS<'_>) -> Result<String> {
    let binds = shortcuts::binds(&config(&state)?.hotkeys);
    let (_, file) =
        niri_file().ok_or_else(|| UiError::new("shortcuts", "couldn't find niri's config folder"))?;
    if let Ok(old) = std::fs::read_to_string(&file)
        && !old.starts_with(shortcuts::NIRI_HEADER)
    {
        return Err(UiError::new(
            "shortcuts",
            format!(
                "{} exists and wasn't written by Pinakin, so it was left alone",
                pinakin_app::contract_home(&file)
            ),
        ));
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| UiError::new("io", e.to_string()))?;
    }
    std::fs::write(&file, shortcuts::snippet(Compositor::Niri, &binds) + "\n")
        .map_err(|e| UiError::new("shortcuts", format!("couldn't write {}: {e}", file.display())))?;
    Ok(pinakin_app::contract_home(&file))
}

/// `dark` or `light` from the desktop, or `None` to follow the webview.
#[tauri::command]
pub fn theme(state: AppS<'_>) -> Option<String> {
    lock(&state.theme).clone()
}

fn autostart_path(state: &AppState) -> Result<&Path> {
    state
        .autostart_path
        .as_deref()
        .ok_or_else(|| UiError::new("no_config_dir", "no config folder; set HOME or XDG_CONFIG_HOME"))
}

/// Whether the app starts in the tray at login (D92).
#[tauri::command]
pub fn autostart(state: AppS<'_>) -> bool {
    state.autostart_path.as_deref().is_some_and(autostart::is_on)
}

#[tauri::command]
pub fn set_autostart(state: AppS<'_>, on: bool) -> Result<bool> {
    let app = std::env::current_exe().map_err(|e| UiError::io("finding pinakin-app", e))?;
    autostart::set(autostart_path(&state)?, on, &app)
}

// ---------- Drag-to-select (D98) ----------

/// A selection in progress. The frozen frame is the daemon's: the app only
/// shows it, and asks the daemon to save or drop it.
pub struct Selecting {
    mode: Mode,
    frozen: Frozen,
    /// Show the main window again when done.
    restore: bool,
}

/// What the overlay draws.
#[derive(Debug, Serialize)]
pub struct SelectView {
    mode: Mode,
    /// The frozen frame of the whole desktop.
    path: PathBuf,
    image_width: u32,
    image_height: u32,
    /// The overlay's monitor, in logical pixels, and its part of the image.
    display: Display,
    view: pinakin_core::geometry::PixelRect,
}

const OVERLAY: &str = "select";

/// Opens the overlay: hides the main window, has the daemon freeze the
/// screen, then shows the frozen frame full screen on the focused monitor.
/// A second call while one is open brings that one forward.
pub async fn select_open(app: &AppHandle, mode: Mode) -> Result<()> {
    if let Some(w) = app.get_webview_window(OVERLAY) {
        let _ = w.set_focus();
        return Ok(());
    }
    let state = app.state::<AppState>();
    // The daemon refuses too; this saves hiding the window for nothing.
    if lock(&state.status).private_mode {
        return Err(UiError::new("private_mode", "private mode is on, so Pinakin captures nothing"));
    }
    let main = desktop::main_window(app);
    let shown = main.as_ref().is_some_and(hiding::Window::is_shown);
    if let Some(w) = main.as_ref().filter(|_| shown) {
        hiding::Window::hide(w);
        tokio::time::sleep(hiding::SETTLE).await;
    }
    let restore = shown || !state.keep_in_tray.load(std::sync::atomic::Ordering::Relaxed);
    let result = freeze(app, mode, restore).await;
    if result.is_err() && restore {
        desktop::show_window(app);
    }
    result
}

async fn freeze(app: &AppHandle, mode: Mode, restore: bool) -> Result<()> {
    let Reply::Frozen(frozen) = daemon(app, Request::SelectFreeze).await? else { return Err(unexpected()) };
    let _ = app.asset_protocol_scope().allow_file(&frozen.path);
    let state = app.state::<AppState>();
    let id = frozen.id.clone();
    *lock(&state.selecting) = Some(Selecting { mode, frozen, restore });
    let title = match mode {
        Mode::Shot => "Pinakin: select an area",
        Mode::Record => "Pinakin: select an area to record",
    };
    let built = tauri::WebviewWindowBuilder::new(app, OVERLAY, tauri::WebviewUrl::App("select.html".into()))
        .title(title)
        .fullscreen(true)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(true)
        .build();
    if let Err(e) = built {
        lock(&state.selecting).take();
        discard(app, id).await;
        return Err(UiError::new("internal", format!("opening the overlay: {e}")));
    }
    Ok(())
}

/// Asks the daemon to drop a frozen frame. Failure is only logged: the
/// daemon drops it anyway after a few minutes.
async fn discard(app: &AppHandle, id: String) {
    let result = app.state::<AppState>().daemon.request(Request::SelectDiscard(SelectDiscardArgs { id })).await;
    if let Err(e) = result {
        tracing::warn!(code = %e.code, "couldn't drop the frozen frame: {e}");
    }
}

/// Ends the selection: drops the frozen frame unless the daemon already
/// did, closes the overlay, and shows the main window again if it was
/// hidden, unless `keep_hidden`.
async fn finish_selecting(app: &AppHandle, keep_hidden: bool, drop_frame: bool) {
    let Some(sel) = lock(&app.state::<AppState>().selecting).take() else { return };
    if let Some(w) = app.get_webview_window(OVERLAY) {
        let _ = w.destroy();
    }
    if drop_frame {
        discard(app, sel.frozen.id).await;
    }
    if sel.restore && !keep_hidden {
        desktop::show_window(app);
    }
}

/// The overlay went away without finishing: the compositor closed it, or
/// it crashed. Drops the frame and brings the window back.
pub fn overlay_gone(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move { finish_selecting(&app, false, true).await });
}

#[tauri::command]
pub async fn select_start(app: AppHandle, mode: Mode) -> Result<()> {
    select_open(&app, mode).await
}

/// What the overlay should show, for the monitor it is on.
#[tauri::command]
pub fn select_view(window: tauri::WebviewWindow, state: AppS<'_>) -> Result<SelectView> {
    let guard = lock(&state.selecting);
    let sel = guard.as_ref().ok_or_else(|| UiError::new("not_selecting", "no selection is open"))?;
    let displays = &sel.frozen.displays;
    let display = match window.current_monitor() {
        Ok(Some(m)) => select::display_at(displays, m.position().x, m.position().y, m.scale_factor()),
        _ => displays.first(),
    }
    .ok_or_else(|| UiError::new("no_display", "the compositor reported no displays"))?
    .clone();
    let view = select::view(&display, displays, sel.frozen.width, sel.frozen.height)?;
    Ok(SelectView {
        mode: sel.mode,
        path: sel.frozen.path.clone(),
        image_width: sel.frozen.width,
        image_height: sel.frozen.height,
        display,
        view,
    })
}

/// What a finished selection made.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Selected {
    Shot(Capture),
    Record(ActiveRecording),
}

/// Finishes the selection. `display` is the overlay's monitor; `drawn` is
/// the area, or `None` for the whole monitor. An area that is too small
/// leaves the overlay open, so the user can draw again.
#[tauri::command]
pub async fn select_done(app: AppHandle, display: String, drawn: Option<Area>) -> Result<Selected> {
    let (mode, id, area, region) = {
        let state = app.state::<AppState>();
        let guard = lock(&state.selecting);
        let sel = guard.as_ref().ok_or_else(|| UiError::new("not_selecting", "no selection is open"))?;
        let d = sel
            .frozen
            .displays
            .iter()
            .find(|d| d.name == display)
            .ok_or_else(|| UiError::new("no_display", format!("no display named {display:?}")))?;
        let area = drawn.unwrap_or(Area {
            x: 0.0,
            y: 0.0,
            width: f64::from(d.logical.width),
            height: f64::from(d.logical.height),
        });
        // Recordings take whole logical pixels, and at least 32 of them.
        let region = match sel.mode {
            Mode::Record => Some(select::region(d, drawn)?),
            Mode::Shot => None,
        };
        (sel.mode, sel.frozen.id.clone(), area, region)
    };
    let result = match mode {
        Mode::Shot => save_selection(&app, id, display, area).await,
        Mode::Record => {
            // The overlay mustn't be in the recording, nor the window, unless
            // there is no tray to stop the recording from.
            let tray = app.state::<AppState>().keep_in_tray.load(std::sync::atomic::Ordering::Relaxed);
            finish_selecting(&app, tray, true).await;
            let args = RecordArgs { region, ..RecordArgs::default() };
            match daemon(&app, Request::RecordStart(args)).await {
                Ok(Reply::RecordingStarted(r)) => Ok(Selected::Record(r)),
                Ok(_) => Err(unexpected()),
                Err(e) => {
                    // Nothing records, so the window may come back.
                    desktop::show_window(&app);
                    Err(e)
                }
            }
        }
    };
    // Too small: keep drawing.
    if let Err(e) = &result
        && e.code == "invalid_region"
        && mode == Mode::Shot
    {
        return result;
    }
    live::poke(&app);
    match &result {
        Ok(Selected::Shot(c)) => {
            let detail = format!("{} · {}×{}, copied to the clipboard", c.path.display(), c.width, c.height);
            desktop::announce(&app, "Screenshot saved", &detail).await;
        }
        Ok(Selected::Record(_)) => {
            let detail = "Stop it from the tray, the window, or pinakin toggle.";
            desktop::announce(&app, "Recording the area", detail).await;
        }
        Err(e) => desktop::announce(&app, "Nothing captured", &e.message).await,
    }
    result
}

/// Has the daemon save the area, copies it to the clipboard while the
/// overlay still has the keyboard (Wayland lets only a focused app set it),
/// then closes the overlay. The daemon drops the frame on success and on
/// failure; only an area too small keeps it, and the overlay.
async fn save_selection(app: &AppHandle, id: String, display: String, area: Area) -> Result<Selected> {
    let args = SelectSaveArgs { id, display, area };
    let saved = match daemon(app, Request::SelectSave(args)).await {
        Ok(Reply::Screenshot(c)) => Ok(c),
        Ok(_) => Err(unexpected()),
        Err(e) => Err(e),
    };
    if let Err(e) = &saved
        && e.code == "invalid_region"
    {
        return Err(e.clone());
    }
    if let Ok(capture) = &saved
        && let Err(e) = desktop::copy_image(app, &capture.path).await
    {
        tracing::warn!(error = %e, "couldn't copy the screenshot");
    }
    finish_selecting(app, false, saved.is_err()).await;
    saved.map(Selected::Shot)
}

/// Closes the overlay without capturing.
#[tauri::command]
pub async fn select_cancel(app: AppHandle) {
    finish_selecting(&app, false, true).await;
}
