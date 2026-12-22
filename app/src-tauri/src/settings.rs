//! Reading and editing `config.toml` (5.5). The UI edits the same file as
//! people do: an edit keeps the file's comments and layout, is checked by
//! parsing the result as a [`Config`], and is written atomically. The daemon
//! reads the file on every request, so changes apply without a restart.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use pinakin_core::config::{AgentApproval, Config};
use pinakin_core::ImageFormat;
use serde::Serialize;
use serde_json::Value;
use toml_edit::{DocumentMut, Item, Table};

use crate::error::{Result, UiError};
use crate::{contract_home, shortcuts};

/// The settings, as the UI shows them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Settings {
    pub config_path: String,
    /// As written in the file, e.g. `~/Pictures/Pinakin`.
    pub screenshot_dir: String,
    pub video_dir: String,
    /// The same folders, expanded.
    pub screenshot_dir_path: PathBuf,
    pub video_dir_path: PathBuf,
    /// `png` or `jpeg`.
    pub screenshot_format: &'static str,
    pub fps: u32,
    pub private_mode: bool,
    /// `always`, `ask-once` or `never`.
    pub agent_approval: &'static str,
    pub agent_full_display: bool,
    pub audit_log_days: u32,
    /// Every action in [`shortcuts::ACTIONS`], with its keys.
    pub hotkeys: BTreeMap<String, String>,
}

/// Reads the settings. A missing file gives the defaults.
pub fn load(path: &Path) -> Result<Settings> {
    let text = read(path)?;
    let config = Config::parse(&text, path)?;
    let doc = parse_doc(&text, path)?;
    Ok(view(path, &config, &doc))
}

/// Changes one setting, then returns all of them. `key` is a field name
/// such as `fps`, or `hotkeys.<action>`. Nothing is written if the new
/// value is invalid.
pub fn set(path: &Path, key: &str, value: &Value) -> Result<Settings> {
    let text = read(path)?;
    let mut doc = parse_doc(&text, path)?;
    let (table, field, value) = item_for(key, value)?;
    set_value(&mut doc, table, &field, value)?;
    let text = doc.to_string();
    let config = Config::parse(&text, path)?;
    write(path, &text)?;
    Ok(view(path, &config, &doc))
}

fn read(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(UiError::io(format!("reading {}", path.display()), e)),
    }
}

fn parse_doc(text: &str, path: &Path) -> Result<DocumentMut> {
    text.parse().map_err(|e| {
        UiError::new("config_invalid", format!("{} is not valid TOML: {e}", path.display()))
    })
}

fn string(key: &str, value: &Value) -> Result<String> {
    match value.as_str().map(str::trim) {
        Some(s) if !s.is_empty() => Ok(s.to_owned()),
        _ => Err(UiError::invalid(format!("{key} needs some text"))),
    }
}

fn integer(key: &str, value: &Value) -> Result<i64> {
    value
        .as_i64()
        .filter(|n| *n >= 0)
        .ok_or_else(|| UiError::invalid(format!("{key} needs a whole number of 0 or more")))
}

fn boolean(key: &str, value: &Value) -> Result<bool> {
    value.as_bool().ok_or_else(|| UiError::invalid(format!("{key} must be on or off")))
}

fn one_of(key: &str, value: &Value, allowed: &[&str]) -> Result<String> {
    let s = string(key, value)?;
    if allowed.contains(&s.as_str()) {
        Ok(s)
    } else {
        Err(UiError::invalid(format!("{key} must be one of: {}", allowed.join(", "))))
    }
}

/// Where `key` lives in the file, and its new TOML value.
fn item_for(key: &str, value: &Value) -> Result<(&'static str, String, toml_edit::Value)> {
    let v: toml_edit::Value = match key {
        "screenshot_dir" | "video_dir" => string(key, value)?.into(),
        "screenshot_format" => one_of(key, value, &["png", "jpeg"])?.into(),
        "fps" | "audit_log_days" => integer(key, value)?.into(),
        "private_mode" | "agent_full_display" => boolean(key, value)?.into(),
        "agent_approval" => one_of(key, value, &["always", "ask-once", "never"])?.into(),
        _ => {
            let Some(action) = key.strip_prefix("hotkeys.") else {
                return Err(UiError::invalid(format!("unknown setting {key:?}")));
            };
            if shortcuts::action(action).is_none() {
                return Err(UiError::invalid(format!("unknown shortcut {action:?}")));
            }
            let keys = string("the shortcut", value)?;
            shortcuts::check_keys(&keys).map_err(UiError::invalid)?;
            return Ok(("hotkeys", action.to_owned(), keys.into()));
        }
    };
    let table = match key {
        "screenshot_dir" | "video_dir" | "screenshot_format" => "output",
        "fps" => "recording",
        _ => "privacy",
    };
    Ok((table, key.to_owned(), v))
}

/// Sets `[table] key = value`, keeping a comment after an old value.
fn set_value(doc: &mut DocumentMut, table: &str, key: &str, value: toml_edit::Value) -> Result<()> {
    let item = doc.as_table_mut().entry(table).or_insert(Item::Table(Table::new()));
    let Some(table_like) = item.as_table_like_mut() else {
        return Err(UiError::new(
            "config_invalid",
            format!("{table} in the config file must be a table, like [{table}]"),
        ));
    };
    match table_like.get_mut(key) {
        Some(Item::Value(old)) => {
            let decor = old.decor().clone();
            *old = value;
            *old.decor_mut() = decor;
        }
        _ => {
            table_like.insert(key, Item::Value(value));
        }
    }
    Ok(())
}

/// Writes through a symlink, so a config kept in a dotfiles repository
/// stays a link.
fn write(path: &Path, text: &str) -> Result<()> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir).map_err(|e| UiError::io(format!("creating {}", dir.display()), e))?;
    }
    let tmp = target.with_extension("toml.tmp");
    fs::write(&tmp, text).map_err(|e| UiError::io(format!("writing {}", tmp.display()), e))?;
    fs::rename(&tmp, &target).map_err(|e| UiError::io(format!("saving {}", target.display()), e))
}

fn view(path: &Path, config: &Config, doc: &DocumentMut) -> Settings {
    let raw = |table: &str, key: &str| {
        doc.get(table).and_then(|t| t.get(key)).and_then(Item::as_str).map(str::to_owned)
    };
    Settings {
        config_path: contract_home(path),
        screenshot_dir: raw("output", "screenshot_dir")
            .unwrap_or_else(|| contract_home(&config.output.screenshot_dir)),
        video_dir: raw("output", "video_dir").unwrap_or_else(|| contract_home(&config.output.video_dir)),
        screenshot_dir_path: config.output.screenshot_dir.clone(),
        video_dir_path: config.output.video_dir.clone(),
        screenshot_format: match config.output.screenshot_format {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpeg",
        },
        fps: config.recording.fps,
        private_mode: config.privacy.private_mode,
        agent_approval: match config.privacy.agent_approval {
            AgentApproval::Always => "always",
            AgentApproval::AskOnce => "ask-once",
            AgentApproval::Never => "never",
        },
        agent_full_display: config.privacy.agent_full_display,
        audit_log_days: config.privacy.audit_log_days,
        hotkeys: shortcuts::with_defaults(&config.hotkeys),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn config_in(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("pinakin/config.toml")
    }

    /// M6 exit criterion: every setting persists.
    #[test]
    fn every_setting_persists() {
        let tmp = tempfile::tempdir().unwrap();
        let path = config_in(&tmp);
        let shots = tmp.path().join("shots");
        let videos = tmp.path().join("videos");
        let changes = [
            ("screenshot_dir", json!(shots.to_str().unwrap())),
            ("video_dir", json!(videos.to_str().unwrap())),
            ("screenshot_format", json!("jpeg")),
            ("fps", json!(60)),
            ("private_mode", json!(true)),
            ("agent_approval", json!("always")),
            ("agent_full_display", json!(true)),
            ("audit_log_days", json!(7)),
            ("hotkeys.screenshot", json!("Super+Alt+S")),
            ("hotkeys.window", json!("Super+P")),
        ];
        for (key, value) in &changes {
            set(&path, key, value).unwrap_or_else(|e| panic!("{key}: {e}"));
        }

        // What the daemon will read.
        let config = Config::load(&path).unwrap();
        assert_eq!(config.output.screenshot_dir, shots);
        assert_eq!(config.output.video_dir, videos);
        assert_eq!(config.output.screenshot_format, ImageFormat::Jpeg);
        assert_eq!(config.recording.fps, 60);
        assert!(config.privacy.private_mode);
        assert_eq!(config.privacy.agent_approval, AgentApproval::Always);
        assert!(config.privacy.agent_full_display);
        assert_eq!(config.privacy.audit_log_days, 7);
        assert_eq!(config.hotkeys["screenshot"], "Super+Alt+S");

        // What the UI will show after a restart.
        let s = load(&path).unwrap();
        assert_eq!(s.screenshot_format, "jpeg");
        assert_eq!(s.fps, 60);
        assert_eq!(s.agent_approval, "always");
        assert_eq!(s.audit_log_days, 7);
        assert_eq!(s.hotkeys["window"], "Super+P");
        assert_eq!(s.hotkeys["record"], "Super+Shift+R", "unset shortcuts show their defaults");
    }

    #[test]
    fn edits_keep_comments_layout_and_unknown_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let path = config_in(&tmp);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = "# My Pinakin settings\n[output]\nscreenshot_dir = \"~/Pictures/Pinakin\"\n\n\
                      [recording]\nfps       = 30   # smooth enough\ncontainer = \"mp4\"\n";
        fs::write(&path, before).unwrap();

        let s = set(&path, "fps", &json!(24)).unwrap();
        assert_eq!(s.fps, 24);
        assert_eq!(s.screenshot_dir, "~/Pictures/Pinakin", "folders show as written");
        let after = fs::read_to_string(&path).unwrap();
        assert_eq!(after, before.replace("30   #", "24   #"));
    }

    #[test]
    fn invalid_values_leave_the_file_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let path = config_in(&tmp);
        set(&path, "fps", &json!(30)).unwrap();
        let before = fs::read_to_string(&path).unwrap();

        let bad = [
            ("fps", json!(0)),
            ("fps", json!(500)),
            ("fps", json!("fast")),
            ("screenshot_dir", json!("relative/folder")),
            ("screenshot_dir", json!("  ")),
            ("screenshot_format", json!("gif")),
            ("agent_approval", json!("sometimes")),
            ("private_mode", json!("yes")),
            ("audit_log_days", json!(-1)),
            ("container", json!("webm")),
            ("hotkeys.reboot", json!("Super+B")),
            ("hotkeys.screenshot", json!("Super+")),
        ];
        for (key, value) in bad {
            assert!(set(&path, key, &value).is_err(), "{key} = {value} must be refused");
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn a_symlinked_config_stays_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("dotfiles/pinakin.toml");
        fs::create_dir_all(real.parent().unwrap()).unwrap();
        fs::write(&real, "").unwrap();
        let link = config_in(&tmp);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        set(&link, "fps", &json!(15)).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert!(fs::read_to_string(&real).unwrap().contains("fps = 15"));
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let s = load(&config_in(&tmp)).unwrap();
        assert_eq!((s.fps, s.agent_approval, s.audit_log_days), (30, "ask-once", 30));
        assert_eq!(s.hotkeys.len(), shortcuts::ACTIONS.len());
    }
}
