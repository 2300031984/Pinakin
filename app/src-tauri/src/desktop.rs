//! The desktop around the app: the window, opening files, the clipboard
//! (R7), the light or dark preference, and whether a tray is shown.

use std::path::Path;
use std::process::{Command, Stdio};

use futures_util::StreamExt;
use pinakin_app::{Result, UiError};
use tauri::{AppHandle, Emitter, Manager};
use zbus::zvariant::OwnedValue;

use crate::{AppState, lock};

pub fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// The main window, for [`pinakin_app::hiding`].
pub struct MainWindow(tauri::WebviewWindow);

pub fn main_window(app: &AppHandle) -> Option<MainWindow> {
    app.get_webview_window("main").map(MainWindow)
}

impl pinakin_app::hiding::Window for MainWindow {
    fn is_shown(&self) -> bool {
        self.0.is_visible().unwrap_or(false) && !self.0.is_minimized().unwrap_or(false)
    }
    fn hide(&self) {
        let _ = self.0.hide();
    }
    fn show(&self) {
        let _ = self.0.show();
        let _ = self.0.set_focus();
    }
}

/// Hides the window if it is shown and focused, and shows it otherwise.
pub fn toggle_window(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else { return };
    let shown = w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false);
    if shown && w.is_focused().unwrap_or(false) {
        let _ = w.hide();
    } else {
        show_window(app);
    }
}

/// Opens `path` in the user's default app.
pub fn open(path: &Path) -> Result<()> {
    let mut child = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| UiError::io("running xdg-open", e))?;
    // Reap it, so it doesn't linger as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Shows `path` selected in the file manager, or opens its folder.
pub async fn show_in_folder(path: &Path) -> Result<()> {
    let uri = url::Url::from_file_path(path).map_err(|()| UiError::invalid("not an absolute path"))?;
    let shown = async {
        let conn = zbus::Connection::session().await?;
        let proxy = zbus::Proxy::new(
            &conn,
            "org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1",
        )
        .await?;
        proxy.call_method("ShowItems", &(vec![uri.as_str()], "")).await?;
        Ok::<_, zbus::Error>(())
    }
    .await;
    match shown {
        Ok(()) => Ok(()),
        Err(e) => {
            tracing::debug!(error = %e, "no FileManager1; opening the folder");
            open(path.parent().unwrap_or(path))
        }
    }
}

/// Runs `f` on the GTK main thread and returns its result.
async fn on_main<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|e| UiError::new("internal", e.to_string()))?;
    rx.await.map_err(|_| UiError::new("internal", "the main thread dropped the request"))?
}

fn clipboard() -> gtk::Clipboard {
    gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD)
}

pub async fn copy_text(app: &AppHandle, text: String) -> Result<()> {
    on_main(app, move || {
        clipboard().set_text(&text);
        Ok(())
    })
    .await
}

/// Puts the image in the clipboard. It stays there while the app runs.
pub async fn copy_image(app: &AppHandle, path: &Path) -> Result<()> {
    let path = path.to_owned();
    on_main(app, move || {
        let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_file(&path)
            .map_err(|e| UiError::new("copy_failed", format!("{}: {e}", path.display())))?;
        clipboard().set_image(&pixbuf);
        Ok(())
    })
    .await
}

/// Tells the user how something they started from outside the window went:
/// in a toast when the window is on screen, otherwise in a desktop
/// notification. A failed notification is only logged.
pub async fn announce(app: &AppHandle, title: &str, detail: &str) {
    use pinakin_app::hiding::Window;
    if main_window(app).is_some_and(|w| w.is_shown()) {
        let _ = app.emit("announce", serde_json::json!({ "title": title, "detail": detail }));
        return;
    }
    let sent = async {
        let conn = zbus::Connection::session().await?;
        let proxy = zbus::Proxy::new(
            &conn,
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
        )
        .await?;
        let hints: std::collections::HashMap<&str, zbus::zvariant::Value<'_>> = Default::default();
        let actions: Vec<&str> = Vec::new();
        let _: u32 = proxy
            .call("Notify", &("Pinakin", 0u32, "pinakin", title, detail, actions, hints, 5000i32))
            .await?;
        Ok::<_, zbus::Error>(())
    };
    if let Err(e) = sent.await {
        tracing::warn!(error = %e, "couldn't show a notification");
    }
}

/// Whether a status notifier host (a tray) is running.
pub async fn has_tray_host() -> bool {
    async {
        let conn = zbus::Connection::session().await?;
        let dbus = zbus::fdo::DBusProxy::new(&conn).await?;
        let name = zbus::names::BusName::try_from("org.kde.StatusNotifierWatcher")?;
        Ok::<_, zbus::Error>(dbus.name_has_owner(name).await?)
    }
    .await
    .unwrap_or(false)
}

const SETTINGS_DEST: &str = "org.freedesktop.portal.Desktop";
const SETTINGS_PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS_IFACE: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";
const COLOR_SCHEME: &str = "color-scheme";

/// The portal's `color-scheme`: 1 prefers dark, 2 prefers light.
fn theme_of(value: &OwnedValue) -> Option<String> {
    let n = u32::try_from(value).ok().or_else(|| {
        // Some portals wrap the value in another variant.
        let inner: &zbus::zvariant::Value = value.downcast_ref().ok()?;
        u32::try_from(inner).ok()
    })?;
    match n {
        1 => Some("dark".into()),
        2 => Some("light".into()),
        _ => None,
    }
}

fn set_theme(app: &AppHandle, theme: Option<String>) {
    let state = app.state::<AppState>();
    let changed = {
        let mut current = lock(&state.theme);
        let changed = *current != theme;
        *current = theme.clone();
        changed
    };
    if changed {
        let _ = app.emit("theme", theme);
    }
}

/// Follows the desktop's light or dark preference (5.6).
pub fn watch_theme(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let watched = async {
            let conn = zbus::Connection::session().await?;
            let proxy = zbus::Proxy::new(&conn, SETTINGS_DEST, SETTINGS_PATH, SETTINGS_IFACE).await?;
            let mut changes = proxy.receive_signal("SettingChanged").await?;
            let now: OwnedValue = proxy.call("ReadOne", &(APPEARANCE, COLOR_SCHEME)).await?;
            set_theme(&app, theme_of(&now));
            while let Some(msg) = changes.next().await {
                if let Ok((namespace, key, value)) = msg.body().deserialize::<(String, String, OwnedValue)>()
                    && namespace == APPEARANCE
                    && key == COLOR_SCHEME
                {
                    set_theme(&app, theme_of(&value));
                }
            }
            Ok::<_, zbus::Error>(())
        };
        if let Err(e) = watched.await {
            tracing::debug!(error = %e, "no colour-scheme setting; the webview decides");
        }
    });
}
