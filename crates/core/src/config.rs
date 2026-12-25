//! `~/.config/pinakin/config.toml`.
//!
//! Every key is optional. A missing file means all defaults. Unknown keys are
//! ignored, so a config written for a later version still loads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

use crate::error::{Error, Result};
use crate::paths;

/// Image format for screenshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    #[default]
    Png,
    #[serde(alias = "jpg")]
    Jpeg,
}

impl ImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
        }
    }
}

impl std::str::FromStr for ImageFormat {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "png" => Ok(ImageFormat::Png),
            "jpeg" | "jpg" => Ok(ImageFormat::Jpeg),
            other => Err(format!("unknown format {other:?}; use png or jpeg")),
        }
    }
}

/// Agent approval policy (5.4, R3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentApproval {
    Always,
    #[default]
    AskOnce,
    Never,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub output: Output,
    pub recording: Recording,
    pub privacy: Privacy,
    /// Reference only: binds live in the compositor (5.5).
    pub hotkeys: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Output {
    #[serde(deserialize_with = "de_dir")]
    pub screenshot_dir: PathBuf,
    #[serde(deserialize_with = "de_dir")]
    pub video_dir: PathBuf,
    pub screenshot_format: ImageFormat,
}

impl Default for Output {
    fn default() -> Self {
        Output {
            screenshot_dir: paths::default_screenshot_dir().unwrap_or_else(|_| PathBuf::from("Pinakin")),
            video_dir: paths::default_video_dir().unwrap_or_else(|_| PathBuf::from("Pinakin")),
            screenshot_format: ImageFormat::Png,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Recording {
    #[serde(deserialize_with = "de_fps")]
    pub fps: u32,
}

impl Default for Recording {
    fn default() -> Self {
        Recording { fps: 30 }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Privacy {
    /// Private mode when the daemon starts; it can be switched at runtime.
    pub private_mode: bool,
    pub agent_approval: AgentApproval,
    /// Let agents capture everything (all displays, or the monitor picked in
    /// the dialog) without passing a display or region (R4).
    pub agent_full_display: bool,
    /// Days of audit log kept; 0 keeps everything.
    pub audit_log_days: u32,
}

impl Default for Privacy {
    fn default() -> Self {
        Privacy {
            private_mode: false,
            agent_approval: AgentApproval::AskOnce,
            agent_full_display: false,
            audit_log_days: 30,
        }
    }
}

fn de_dir<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<PathBuf, D::Error> {
    let raw = String::deserialize(d)?;
    let path = paths::expand_tilde(&raw).map_err(serde::de::Error::custom)?;
    if !path.is_absolute() {
        return Err(serde::de::Error::custom(format!(
            "folder must be an absolute path or start with ~/, got {raw:?}"
        )));
    }
    Ok(path)
}

/// Highest recording frame rate accepted.
pub const MAX_FPS: u32 = 120;

/// Checks a recording frame rate: 1 to [`MAX_FPS`].
pub fn check_fps(fps: u32) -> std::result::Result<u32, String> {
    if (1..=MAX_FPS).contains(&fps) {
        Ok(fps)
    } else {
        Err(format!("fps must be between 1 and {MAX_FPS}, got {fps}"))
    }
}

fn de_fps<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<u32, D::Error> {
    check_fps(u32::deserialize(d)?).map_err(serde::de::Error::custom)
}

impl Config {
    /// Default location: `$XDG_CONFIG_HOME/pinakin/config.toml`.
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("pinakin").join("config.toml"))
    }

    pub fn parse(text: &str, path: &Path) -> Result<Config> {
        toml::from_str(text)
            .map_err(|e| Error::ConfigInvalid { path: path.to_owned(), message: e.message().to_owned() })
    }

    /// Loads `path`. A missing file gives the defaults.
    pub fn load(path: &Path) -> Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::parse(&text, path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(Error::io(format!("reading {}", path.display()), e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Config> {
        Config::parse(text, Path::new("config.toml"))
    }

    #[test]
    fn empty_file_gives_defaults() {
        let c = parse("").unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.output.screenshot_format, ImageFormat::Png);
        assert_eq!(c.recording.fps, 30);
        assert_eq!(c.privacy.agent_approval, AgentApproval::AskOnce);
        assert_eq!(c.privacy.audit_log_days, 30);
        assert!(!c.privacy.private_mode);
        assert!(!c.privacy.agent_full_display);
    }

    #[test]
    fn readme_example_parses() {
        let c = parse(
            r#"
[output]
screenshot_dir = "~/Pictures/Pinakin"
video_dir      = "~/Videos/Pinakin"
screenshot_format = "png"

[recording]
fps       = 30
container = "mp4"

[privacy]
private_mode   = false
agent_approval = "ask-once"   # "always" | "ask-once" | "never"
audit_log_days = 30
"#,
        )
        .unwrap();
        let home = dirs::home_dir().unwrap();
        assert_eq!(c.output.screenshot_dir, home.join("Pictures/Pinakin"));
        assert_eq!(c.output.video_dir, home.join("Videos/Pinakin"));
    }

    #[test]
    fn all_fields_are_read() {
        // An absolute folder on this system; Windows needs a drive.
        let shots = if cfg!(windows) { r"C:\srv\shots" } else { "/srv/shots" };
        let c = parse(&format!(
            r#"
hotkeys = {{ select = "Super+Shift+S", record = "Super+Shift+R" }}
[output]
screenshot_dir = '{shots}'
screenshot_format = "jpg"
[recording]
fps = 60
[privacy]
private_mode = true
agent_approval = "always"
agent_full_display = true
audit_log_days = 7
"#,
        ))
        .unwrap();
        assert_eq!(c.output.screenshot_dir, PathBuf::from(shots));
        assert_eq!(c.output.screenshot_format, ImageFormat::Jpeg);
        assert_eq!(c.recording.fps, 60);
        assert!(c.privacy.private_mode);
        assert_eq!(c.privacy.agent_approval, AgentApproval::Always);
        assert_eq!(c.privacy.audit_log_days, 7);
        assert!(c.privacy.agent_full_display);
        assert_eq!(c.hotkeys["select"], "Super+Shift+S");
    }

    #[test]
    fn invalid_values_are_reported_with_code() {
        for text in [
            "[output]\nscreenshot_format = \"gif\"",
            "[output]\nscreenshot_dir = \"relative/dir\"",
            "[recording]\nfps = 0",
            "[recording]\nfps = 121",
            "[privacy]\nagent_approval = \"sometimes\"",
            "not toml",
        ] {
            let err = parse(text).unwrap_err();
            assert_eq!(err.code(), "config_invalid", "{text}");
        }
    }

    #[test]
    fn missing_file_gives_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let c = Config::load(&tmp.path().join("nope.toml")).unwrap();
        assert_eq!(c, Config::default());
    }

    #[test]
    fn format_parses_from_cli_text() {
        assert_eq!("PNG".parse::<ImageFormat>().unwrap(), ImageFormat::Png);
        assert_eq!("jpg".parse::<ImageFormat>().unwrap(), ImageFormat::Jpeg);
        assert!("webp".parse::<ImageFormat>().is_err());
        assert_eq!(ImageFormat::Jpeg.extension(), "jpg");
    }
}
