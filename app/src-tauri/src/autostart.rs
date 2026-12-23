//! Starting the app in the tray at login (D92), with an XDG autostart entry
//! in `~/.config/autostart`. Off by default; Settings switches it. niri runs
//! these entries (through systemd); Hyprland needs a start-up command (or uwsm).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::{Result, UiError};

/// The entry's file name: the app's id, as for the menu entry.
pub const FILE_NAME: &str = "io.github.youngoat911.pinakin.desktop";

/// `$XDG_CONFIG_HOME/autostart/<FILE_NAME>`.
pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("autostart").join(FILE_NAME))
}

/// Whether the entry is there and not switched off with `Hidden=true`.
pub fn is_on(path: &Path) -> bool {
    match fs::read_to_string(path) {
        Ok(text) => !text.lines().any(|l| l.trim() == "Hidden=true"),
        Err(_) => false,
    }
}

/// Writes the entry, which starts `app` hidden in the tray, or removes it.
pub fn set(path: &Path, on: bool, app: &Path) -> Result<bool> {
    if on {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| UiError::io(format!("creating {}", dir.display()), e))?;
        }
        fs::write(path, entry(app)).map_err(|e| UiError::io(format!("writing {}", path.display()), e))?;
    } else {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(UiError::io(format!("removing {}", path.display()), e)),
        }
    }
    Ok(is_on(path))
}

/// The desktop entry that starts `app --hidden`.
pub fn entry(app: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Pinakin\n\
         Comment=Start Pinakin in the tray\n\
         Exec={} --hidden\n\
         Icon=pinakin\n\
         Terminal=false\n\
         NoDisplay=true\n\
         X-GNOME-Autostart-enabled=true\n",
        exec_arg(&app.to_string_lossy())
    )
}

/// `arg` quoted for an `Exec` line, as the Desktop Entry spec asks.
fn exec_arg(arg: &str) -> String {
    let plain = !arg.is_empty() && arg.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+,:@".contains(c));
    if plain {
        return arg.to_owned();
    }
    let mut quoted = String::from('"');
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            // A literal percent sign is written twice, even in quotes.
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_on_and_off_writes_and_removes_the_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("autostart").join(FILE_NAME);
        assert!(!is_on(&path), "off by default");
        assert!(set(&path, true, Path::new("/usr/bin/pinakin-app")).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\nExec=/usr/bin/pinakin-app --hidden\n"), "{text}");
        assert!(!set(&path, false, Path::new("/usr/bin/pinakin-app")).unwrap());
        assert!(!path.exists());
        assert!(!set(&path, false, Path::new("/usr/bin/pinakin-app")).unwrap(), "removing twice is fine");
    }

    #[test]
    fn an_entry_hidden_by_the_desktop_counts_as_off() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE_NAME);
        fs::write(&path, entry(Path::new("/usr/bin/pinakin-app")) + "Hidden=true\n").unwrap();
        assert!(!is_on(&path));
    }

    #[test]
    fn odd_paths_are_quoted() {
        assert_eq!(exec_arg("/home/a/.local/bin/pinakin-app"), "/home/a/.local/bin/pinakin-app");
        assert_eq!(exec_arg("/home/a b/pinakin-app"), "\"/home/a b/pinakin-app\"");
        assert_eq!(exec_arg("/x/$y\"%"), "\"/x/\\$y\\\"%%\"");
    }
}
