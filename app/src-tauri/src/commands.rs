//! The commands the window calls. Captures go through the daemon as the
//! user client `app`; the UI reads the output folders, the audit log and
//! the config file itself, so browsing doesn't fill the audit log.

use std::path::{Path, PathBuf};

use chrono::DateTime;
use pinakin_app::activity::{self, Row};
use pinakin_app::agents::{self, Agents};
use pinakin_app::gallery::{self, Item};
use pinakin_app::settings::{self, Settings};
use pinakin_app::shortcuts::{self, Bind, Compositor};
use pinakin_app::status::StatusView;
use pinakin_app::{Result, UiError, autostart, hiding, thumbs};
use pinakin_core::captures::CaptureKind;
use pinakin_core::{Capture, Config, Display, Rect};
use pinakin_daemon::audit;
use pinakin_daemon::protocol::{
    ActiveRecording, PrivateArgs, PrivateState, RecordArgs, Reply, Request, SavedRecording, ScreenshotArgs,
    StopArgs,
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
