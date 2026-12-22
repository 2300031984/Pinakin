//! Keybinds (5.5, 5.7). Wayland apps can't grab global keys, so binds live
//! in the compositor's config. Pinakin keeps the keys in `[hotkeys]` for
//! reference only, and shows the lines to paste. It never edits a
//! compositor's config.

use std::collections::BTreeMap;

use serde::Serialize;

/// Something a keybind can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    /// The key in `[hotkeys]`.
    pub id: &'static str,
    pub label: &'static str,
    pub program: &'static str,
    pub args: &'static [&'static str],
    pub default_keys: &'static str,
}

pub const ACTIONS: [Action; 4] = [
    Action {
        id: "screenshot",
        label: "Take a screenshot",
        program: "pinakin",
        args: &["shot"],
        default_keys: "Super+Shift+S",
    },
    Action {
        id: "record",
        label: "Start or stop recording",
        program: "pinakin",
        args: &["toggle"],
        default_keys: "Super+Shift+R",
    },
    Action {
        id: "private",
        label: "Switch private mode",
        program: "pinakin",
        args: &["private"],
        default_keys: "Super+Shift+X",
    },
    Action {
        id: "window",
        label: "Show or hide Pinakin",
        program: "pinakin-app",
        args: &["--toggle"],
        default_keys: "Super+Shift+O",
    },
];

pub fn action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Compositor {
    Niri,
    Hyprland,
    Cosmic,
}

/// One bind, ready to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Bind {
    pub id: &'static str,
    pub label: &'static str,
    pub keys: String,
    pub command: String,
}

/// The keys for every action: from the config, or the defaults.
pub fn with_defaults(hotkeys: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    ACTIONS
        .iter()
        .map(|a| {
            let keys = hotkeys.get(a.id).filter(|k| check_keys(k).is_ok());
            (a.id.to_owned(), keys.map_or(a.default_keys, String::as_str).to_owned())
        })
        .collect()
}

pub fn binds(hotkeys: &BTreeMap<String, String>) -> Vec<Bind> {
    let keys = with_defaults(hotkeys);
    ACTIONS
        .iter()
        .map(|a| Bind {
            id: a.id,
            label: a.label,
            keys: keys[a.id].clone(),
            command: std::iter::once(a.program).chain(a.args.iter().copied()).collect::<Vec<_>>().join(" "),
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Modifier {
    Super,
    Shift,
    Ctrl,
    Alt,
}

fn modifier(part: &str) -> Option<Modifier> {
    match part.to_ascii_lowercase().as_str() {
        "super" | "mod" | "win" | "logo" => Some(Modifier::Super),
        "shift" => Some(Modifier::Shift),
        "ctrl" | "control" => Some(Modifier::Ctrl),
        "alt" => Some(Modifier::Alt),
        _ => None,
    }
}

/// Splits `Super+Shift+S` into its modifiers and key.
fn split(keys: &str) -> Result<(Vec<Modifier>, &str), String> {
    let parts: Vec<&str> = keys.split('+').map(str::trim).collect();
    let (key, mods) = parts.split_last().ok_or("type a shortcut such as Super+Shift+S")?;
    if key.is_empty() || mods.iter().any(|m| m.is_empty()) {
        return Err(format!("{keys:?} is not a shortcut; write it like Super+Shift+S"));
    }
    if modifier(key).is_some() {
        return Err(format!("{keys:?} ends with a modifier; add a key, like Super+Shift+S"));
    }
    let mods = mods
        .iter()
        .map(|m| modifier(m).ok_or_else(|| format!("{m:?} is not a modifier; use Super, Shift, Ctrl or Alt")))
        .collect::<Result<Vec<_>, _>>()?;
    if key.contains(char::is_whitespace) {
        return Err(format!("{key:?} is not a key name"));
    }
    Ok((mods, key))
}

/// Checks that `keys` reads like `Super+Shift+S`.
pub fn check_keys(keys: &str) -> Result<(), String> {
    split(keys).map(drop)
}

/// The compositor this session runs, from the environment.
pub fn detect(current_desktop: Option<&str>, niri_socket: bool, hyprland_signature: bool) -> Option<Compositor> {
    for name in current_desktop.unwrap_or("").split(':') {
        match name.to_ascii_lowercase().as_str() {
            "niri" => return Some(Compositor::Niri),
            "hyprland" => return Some(Compositor::Hyprland),
            "cosmic" => return Some(Compositor::Cosmic),
            _ => {}
        }
    }
    if niri_socket {
        Some(Compositor::Niri)
    } else if hyprland_signature {
        Some(Compositor::Hyprland)
    } else {
        None
    }
}

/// Where the snippet goes, in words.
pub fn target(c: Compositor) -> &'static str {
    match c {
        Compositor::Niri => "~/.config/niri/config.kdl",
        Compositor::Hyprland => "~/.config/hypr/hyprland.conf",
        Compositor::Cosmic => "COSMIC Settings",
    }
}

fn kdl_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The lines to paste, or for COSMIC the steps to follow.
pub fn snippet(c: Compositor, binds: &[Bind]) -> String {
    let actions = binds.iter().filter_map(|b| action(b.id).map(|a| (b, a)));
    match c {
        Compositor::Niri => {
            let mut out = String::from("binds {\n");
            for (bind, a) in actions {
                let (mods, key) = split(&bind.keys).unwrap_or_default();
                let mut combo: Vec<&str> = mods
                    .iter()
                    .map(|m| match m {
                        Modifier::Super => "Super",
                        Modifier::Shift => "Shift",
                        Modifier::Ctrl => "Ctrl",
                        Modifier::Alt => "Alt",
                    })
                    .collect();
                combo.push(key);
                let spawn: Vec<String> =
                    std::iter::once(a.program).chain(a.args.iter().copied()).map(kdl_string).collect();
                out += &format!("    {} {{ spawn {}; }}\n", combo.join("+"), spawn.join(" "));
            }
            out + "}"
        }
        Compositor::Hyprland => actions
            .map(|(bind, _)| {
                let (mods, key) = split(&bind.keys).unwrap_or_default();
                let mods: Vec<&str> = mods
                    .iter()
                    .map(|m| match m {
                        Modifier::Super => "SUPER",
                        Modifier::Shift => "SHIFT",
                        Modifier::Ctrl => "CTRL",
                        Modifier::Alt => "ALT",
                    })
                    .collect();
                format!("bind = {}, {key}, exec, {}", mods.join(" "), bind.command)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Compositor::Cosmic => {
            let mut out = String::from(
                "1. Open COSMIC Settings, then Input Devices > Keyboard > Keyboard shortcuts.\n\
                 2. Choose Custom shortcuts, then Add shortcut, once for each line:\n",
            );
            for (bind, _) in actions {
                out += &format!("   {}: command \"{}\", keys {}\n", bind.label, bind.command, bind.keys);
            }
            out.trim_end().to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> Vec<Bind> {
        binds(&BTreeMap::new())
    }

    #[test]
    fn niri_binds_spawn_each_command() {
        assert_eq!(
            snippet(Compositor::Niri, &defaults()),
            "binds {\n    Super+Shift+S { spawn \"pinakin\" \"shot\"; }\n    \
             Super+Shift+R { spawn \"pinakin\" \"toggle\"; }\n    \
             Super+Shift+X { spawn \"pinakin\" \"private\"; }\n    \
             Super+Shift+O { spawn \"pinakin-app\" \"--toggle\"; }\n}"
        );
    }

    #[test]
    fn hyprland_binds_use_its_modifier_names() {
        let mut keys = BTreeMap::new();
        keys.insert("screenshot".to_owned(), "ctrl+alt+Print".to_owned());
        let text = snippet(Compositor::Hyprland, &binds(&keys));
        assert!(text.starts_with("bind = CTRL ALT, Print, exec, pinakin shot\n"), "{text}");
        assert!(text.ends_with("bind = SUPER SHIFT, O, exec, pinakin-app --toggle"), "{text}");
    }

    #[test]
    fn cosmic_gets_steps() {
        let text = snippet(Compositor::Cosmic, &defaults());
        assert!(text.contains("Switch private mode: command \"pinakin private\", keys Super+Shift+X"), "{text}");
    }

    #[test]
    fn shortcuts_are_checked() {
        for good in ["Super+Shift+S", "mod+r", "Print", "Ctrl+Alt+F12"] {
            assert!(check_keys(good).is_ok(), "{good}");
        }
        for bad in ["", "Super+", "+S", "Super+Shift", "Hyper+S", "Super+Page Up"] {
            assert!(check_keys(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn bad_keys_in_the_config_fall_back_to_defaults() {
        let mut keys = BTreeMap::new();
        keys.insert("record".to_owned(), "Super+".to_owned());
        keys.insert("unknown".to_owned(), "Super+U".to_owned());
        let all = with_defaults(&keys);
        assert_eq!(all["record"], "Super+Shift+R");
        assert!(!all.contains_key("unknown"));
    }

    #[test]
    fn the_compositor_comes_from_the_environment() {
        assert_eq!(detect(Some("niri"), false, false), Some(Compositor::Niri));
        assert_eq!(detect(Some("Hyprland"), false, false), Some(Compositor::Hyprland));
        assert_eq!(detect(Some("COSMIC"), false, false), Some(Compositor::Cosmic));
        assert_eq!(detect(Some("GNOME"), true, false), Some(Compositor::Niri));
        assert_eq!(detect(None, false, true), Some(Compositor::Hyprland));
        assert_eq!(detect(Some("KDE"), false, false), None);
    }
}
