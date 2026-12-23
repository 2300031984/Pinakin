//! Keybinds (5.5, 5.7). Wayland apps can't grab global keys, so binds live
//! in the compositor's config. Pinakin keeps the keys in `[hotkeys]` for
//! reference only, and shows the lines to paste. It never edits a
//! compositor's config. On niri it reads the config, to show which binds are
//! set up and which keys something else already uses.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

pub const ACTIONS: [Action; 6] = [
    // Super+Shift+S selects an area, as on Windows (D98).
    Action {
        id: "select",
        label: "Screenshot of an area",
        program: "pinakin-app",
        args: &["--select"],
        default_keys: "Super+Shift+S",
    },
    Action {
        id: "screenshot",
        label: "Screenshot of the whole screen",
        program: "pinakin",
        args: &["shot"],
        default_keys: "Super+Shift+A",
    },
    Action {
        id: "select_record",
        label: "Record an area",
        program: "pinakin-app",
        args: &["--select-record"],
        // Not Super+Alt+R: people bind that to other recorders.
        default_keys: "Super+Alt+A",
    },
    Action {
        id: "record",
        label: "Start or stop recording",
        program: "pinakin",
        args: &["toggle"],
        // niri's default config already uses Super+Shift+R.
        default_keys: "Super+Alt+V",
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
    /// Hyprland 0.57 and newer, which read only Lua (`hyprland.lua`).
    Hyprland,
    /// Hyprland 0.56 and older, which read `hyprland.conf`.
    #[serde(rename = "hyprland_conf")]
    HyprlandConf,
    Cosmic,
    Gnome,
}

/// Every compositor a snippet is made for, in the order Settings lists them.
pub const SNIPPETS: [Compositor; 5] =
    [Compositor::Niri, Compositor::Hyprland, Compositor::HyprlandConf, Compositor::Cosmic, Compositor::Gnome];

/// One bind, ready to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Bind {
    pub id: &'static str,
    pub label: &'static str,
    pub keys: String,
    pub command: String,
    /// The keys the compositor's config binds to this command, if it does.
    pub bound: Option<String>,
    /// What the compositor's config already does with `keys`, if anything.
    pub conflict: Option<String>,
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
    let mut binds = ACTIONS
        .iter()
        .map(|a| Bind {
            id: a.id,
            label: a.label,
            keys: keys[a.id].clone(),
            command: std::iter::once(a.program).chain(a.args.iter().copied()).collect::<Vec<_>>().join(" "),
            bound: None,
            conflict: None,
        })
        .collect::<Vec<_>>();
    mark_duplicates(&mut binds);
    binds
}

/// Two actions on one key: the later one is marked, and left out of the
/// snippets, since niri refuses a config that binds a key twice.
fn mark_duplicates(binds: &mut [Bind]) {
    for i in 1..binds.len() {
        let key = normalize(&binds[i].keys);
        if let Some(first) = binds[..i].iter().find(|b| normalize(&b.keys) == key) {
            binds[i].conflict = Some(format!("Pinakin's “{}” uses the same keys", first.label));
        }
    }
}

/// Whether the bind is left out because an earlier one has its keys.
fn is_duplicate(binds: &[Bind], i: usize) -> bool {
    let key = normalize(&binds[i].keys);
    binds[..i].iter().any(|b| normalize(&b.keys) == key)
}

/// What a compositor config binds.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bound {
    /// Action id to the keys, as written, for Pinakin's own binds.
    pub ours: BTreeMap<&'static str, String>,
    /// Normalized keys to what the bind does, for every other bind.
    pub taken: BTreeMap<String, String>,
}

/// Fills in `bound` and `conflict` from what the config binds. A key that
/// an older `pinakin.kdl` gives to another of Pinakin's actions (as before
/// D98 moved the whole-screen shot off Super+Shift+S) says so.
pub fn annotate(binds: &mut [Bind], found: &Bound) {
    let older: BTreeMap<String, &'static str> =
        found.ours.iter().filter_map(|(id, keys)| action(id).map(|a| (normalize(keys), a.label))).collect();
    for i in 0..binds.len() {
        let duplicate = is_duplicate(binds, i);
        let b = &mut binds[i];
        b.bound = found.ours.get(b.id).cloned();
        if b.bound.is_some() || duplicate {
            if !duplicate {
                b.conflict = None;
            }
            continue;
        }
        let key = normalize(&b.keys);
        b.conflict = match older.get(&key) {
            Some(label) => Some(format!("Pinakin's older bind for “{label}”; save the file again")),
            None => found.taken.get(&key).cloned(),
        };
    }
}

/// `Mod+shift+s` and `Super+Shift+S` both become `shift+super+s`.
pub fn normalize(keys: &str) -> String {
    let parts: Vec<String> = keys.split('+').map(|p| p.trim().to_ascii_lowercase()).collect();
    let Some((key, mods)) = parts.split_last() else { return String::new() };
    let mut mods: Vec<&str> = mods
        .iter()
        .map(|m| match m.as_str() {
            "mod" | "super" | "win" | "logo" => "super",
            "control" | "ctrl" => "ctrl",
            other => other,
        })
        .collect();
    mods.sort_unstable();
    mods.dedup();
    mods.push(key);
    mods.join("+")
}

/// niri's config file: `$NIRI_CONFIG`, else `~/.config/niri/config.kdl`.
pub fn niri_config_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("NIRI_CONFIG").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("niri").join("config.kdl"))
}

/// Reads niri's config and the files it includes.
pub fn scan_niri(path: &Path) -> Bound {
    let mut found = Bound::default();
    let mut queue = vec![path.to_path_buf()];
    let mut seen = Vec::new();
    while let Some(file) = queue.pop() {
        if seen.contains(&file) || seen.len() > 32 {
            continue;
        }
        seen.push(file.clone());
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        for inc in parse_niri(&text, &mut found) {
            let p = PathBuf::from(&inc);
            let p = if let Some(rest) = inc.strip_prefix("~/") {
                std::env::var_os("HOME").map(|h| PathBuf::from(h).join(rest)).unwrap_or(p)
            } else if p.is_relative() {
                dir.join(p)
            } else {
                p
            };
            queue.push(p);
        }
    }
    found
}

/// Removes a `//` comment, leaving `//` inside strings alone.
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    let mut escaped = false;
    let bytes = line.as_bytes();
    for (i, &c) in bytes.iter().enumerate() {
        match c {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'/' if !quoted && bytes.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
    }
    line
}

/// The quoted strings in `text`, unescaped.
fn quoted(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    let mut escaped = false;
    for c in text.chars() {
        match (&mut cur, c) {
            (Some(s), _) if escaped => {
                s.push(c);
                escaped = false;
            }
            (Some(_), '\\') => escaped = true,
            (Some(_), '"') => out.push(cur.take().unwrap_or_default()),
            (Some(s), _) => s.push(c),
            (None, '"') => cur = Some(String::new()),
            (None, _) => {}
        }
    }
    out
}

/// The net change in `{` depth on a line, outside strings.
fn brace_delta(line: &str) -> i32 {
    let mut d = 0;
    let mut quoted = false;
    let mut escaped = false;
    for c in line.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '{' if !quoted => d += 1,
            '}' if !quoted => d -= 1,
            _ => {}
        }
    }
    d
}

/// Which action, if any, a bind's body runs.
fn our_action(body: &str) -> Option<&'static Action> {
    let words = if body.contains("spawn-sh") {
        quoted(body).first().map(|s| s.split_whitespace().map(str::to_owned).collect()).unwrap_or_default()
    } else if body.contains("spawn") {
        quoted(body)
    } else {
        return None;
    };
    let (program, args) = words.split_first()?;
    let program = Path::new(program).file_name()?.to_str()?;
    ACTIONS
        .iter()
        .find(|a| a.program == program && a.args.iter().copied().eq(args.iter().map(String::as_str)))
}

/// Adds one file's binds to `found`, and returns the files it includes.
pub fn parse_niri(text: &str, found: &mut Bound) -> Vec<String> {
    let mut includes = Vec::new();
    let mut depth: i32 = 0;
    let mut in_binds = false;
    let mut pending: Option<(String, String)> = None;
    for raw in text.lines() {
        let line = strip_comment(raw);
        let t = line.trim();
        let start = depth;
        if start == 0 && t.starts_with("include") {
            includes.extend(quoted(t).into_iter().take(1));
        }
        if in_binds && start == 1 && pending.is_none() && !t.is_empty() && !t.starts_with('}') {
            let key = t.split(|c: char| c.is_whitespace() || c == '{').next().unwrap_or("").to_owned();
            pending = Some((key, String::new()));
        }
        if let Some((_, body)) = &mut pending {
            body.push_str(t);
            body.push('\n');
        }
        depth += brace_delta(line);
        if start == 0 && depth > 0 && (t == "binds" || t.starts_with("binds ") || t.starts_with("binds{")) {
            in_binds = true;
        }
        if depth <= 0 {
            depth = 0;
            in_binds = false;
        }
        if in_binds && depth == 1 && pending.is_some() {
            let (key, body) = pending.take().unwrap_or_default();
            // `/-` comments out a whole node in KDL.
            if key.starts_with("/-") || key.is_empty() {
                continue;
            }
            let inner = body.find('{').map_or("", |i| &body[i + 1..]);
            let inner = inner.rfind('}').map_or(inner, |j| &inner[..j]).trim();
            match our_action(inner) {
                Some(a) => {
                    found.ours.entry(a.id).or_insert(key);
                }
                None => {
                    let what = inner.trim_end_matches(';').split_whitespace().collect::<Vec<_>>().join(" ");
                    found.taken.entry(normalize(&key)).or_insert(what);
                }
            }
        }
    }
    includes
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
pub fn detect(
    current_desktop: Option<&str>,
    niri_socket: bool,
    hyprland_signature: bool,
) -> Option<Compositor> {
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
    } else if current_desktop.unwrap_or("").split(':').any(|name| name.eq_ignore_ascii_case("gnome")) {
        Some(Compositor::Gnome)
    } else {
        None
    }
}

/// The file Pinakin's niri binds go in, beside `config.kdl`.
pub const NIRI_FILE: &str = "pinakin.kdl";
/// The first line of that file, so Pinakin only ever replaces its own.
pub const NIRI_HEADER: &str =
    "// Pinakin's keybinds. Pinakin rewrites this file; change keys in Pinakin's Settings.";

/// Where the snippet goes, in words.
pub fn target(c: Compositor) -> &'static str {
    match c {
        Compositor::Niri => "~/.config/niri/pinakin.kdl",
        Compositor::Hyprland => "~/.config/hypr/pinakin.lua",
        Compositor::HyprlandConf => "~/.config/hypr/hyprland.conf",
        Compositor::Cosmic => "COSMIC Settings",
        Compositor::Gnome => "GNOME Settings",
    }
}

/// The first line of the Lua snippet.
pub const HYPRLAND_HEADER: &str =
    "-- Pinakin's keybinds for Hyprland 0.57 and newer. Load them with require(\"pinakin\") in hyprland.lua.";

fn lua_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Hyprland's names for the modifiers.
fn hyprland_mods(mods: &[Modifier]) -> Vec<&'static str> {
    mods.iter()
        .map(|m| match m {
            Modifier::Super => "SUPER",
            Modifier::Shift => "SHIFT",
            Modifier::Ctrl => "CTRL",
            Modifier::Alt => "ALT",
        })
        .collect()
}

fn kdl_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The lines to paste, or for COSMIC the steps to follow.
pub fn snippet(c: Compositor, binds: &[Bind]) -> String {
    let actions = binds
        .iter()
        .enumerate()
        .filter(|(i, _)| !is_duplicate(binds, *i))
        .filter_map(|(_, b)| action(b.id).map(|a| (b, a)));
    match c {
        Compositor::Niri => {
            let mut out = format!("{NIRI_HEADER}\nbinds {{\n");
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
        Compositor::Hyprland => {
            let mut out = format!("{HYPRLAND_HEADER}\n");
            for (bind, _) in actions {
                let (mods, key) = split(&bind.keys).unwrap_or_default();
                let mut combo = hyprland_mods(&mods);
                combo.push(key);
                out += &format!(
                    "hl.bind({}, hl.dsp.exec_cmd({}))\n",
                    lua_string(&combo.join(" + ")),
                    lua_string(&bind.command)
                );
            }
            out.trim_end().to_owned()
        }
        Compositor::HyprlandConf => actions
            .map(|(bind, _)| {
                let (mods, key) = split(&bind.keys).unwrap_or_default();
                format!("bind = {}, {key}, exec, {}", hyprland_mods(&mods).join(" "), bind.command)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Compositor::Cosmic | Compositor::Gnome => {
            let mut out = String::from(if c == Compositor::Gnome {
                "1. Open GNOME Settings > Keyboard > View and Customize Shortcuts.\n\
                 2. Choose Custom Shortcuts, then Add Shortcut, once for each line:\n"
            } else {
                "1. Open COSMIC Settings, then Input Devices > Keyboard > Keyboard shortcuts.\n\
                 2. Choose Custom shortcuts, then Add shortcut, once for each line:\n"
            });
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
    fn config_examples_match_the_default_binds() {
        let niri = include_str!("../../../config/niri.kdl");
        let hyprland = include_str!("../../../config/hyprland.lua");
        let hyprland_conf = include_str!("../../../config/hyprland.conf");
        for (compositor, example) in [
            (Compositor::Niri, niri),
            (Compositor::Hyprland, hyprland),
            (Compositor::HyprlandConf, hyprland_conf),
        ] {
            let text = snippet(compositor, &defaults());
            for line in text.lines().filter(|l| l.contains("pinakin")) {
                assert!(example.lines().any(|l| l == line), "config example lacks {line:?}");
            }
        }
    }

    #[test]
    fn niri_binds_spawn_each_command() {
        assert_eq!(
            snippet(Compositor::Niri, &defaults()),
            format!("{NIRI_HEADER}\n")
                + "binds {\n    Super+Shift+S { spawn \"pinakin-app\" \"--select\"; }\n    \
             Super+Shift+A { spawn \"pinakin\" \"shot\"; }\n    \
             Super+Alt+A { spawn \"pinakin-app\" \"--select-record\"; }\n    \
             Super+Alt+V { spawn \"pinakin\" \"toggle\"; }\n    \
             Super+Shift+X { spawn \"pinakin\" \"private\"; }\n    \
             Super+Shift+O { spawn \"pinakin-app\" \"--toggle\"; }\n}"
        );
    }

    #[test]
    fn hyprland_gets_lua() {
        let mut keys = BTreeMap::new();
        keys.insert("select".to_owned(), "ctrl+alt+Print".to_owned());
        let text = snippet(Compositor::Hyprland, &binds(&keys));
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some(HYPRLAND_HEADER));
        assert_eq!(
            lines.next(),
            Some(r#"hl.bind("CTRL + ALT + Print", hl.dsp.exec_cmd("pinakin-app --select"))"#)
        );
        assert!(
            text.ends_with(r#"hl.bind("SUPER + SHIFT + O", hl.dsp.exec_cmd("pinakin-app --toggle"))"#),
            "{text}"
        );
        assert_eq!(lua_string(r#"a "b" \c"#), r#""a \"b\" \\c""#);
    }

    #[test]
    fn older_hyprland_binds_use_its_modifier_names() {
        let mut keys = BTreeMap::new();
        keys.insert("select".to_owned(), "ctrl+alt+Print".to_owned());
        let text = snippet(Compositor::HyprlandConf, &binds(&keys));
        assert!(text.starts_with("bind = CTRL ALT, Print, exec, pinakin-app --select\n"), "{text}");
        assert!(text.ends_with("bind = SUPER SHIFT, O, exec, pinakin-app --toggle"), "{text}");
    }

    #[test]
    fn two_actions_on_one_key_never_reach_a_snippet() {
        // A config from before D98 kept the whole-screen shot on Super+Shift+S.
        let mut keys = BTreeMap::new();
        keys.insert("screenshot".to_owned(), "Super+Shift+S".to_owned());
        let all = binds(&keys);
        let shot = all.iter().find(|b| b.id == "screenshot").unwrap();
        assert_eq!(shot.conflict.as_deref(), Some("Pinakin's “Screenshot of an area” uses the same keys"));
        for c in SNIPPETS {
            let text = snippet(c, &all);
            assert!(!text.contains("pinakin shot"), "{c:?} keeps only the first bind on a key: {text}");
        }
    }

    #[test]
    fn an_older_pinakin_kdl_asks_to_be_saved_again() {
        // pinakin.kdl as Pinakin wrote it before D98.
        let mut found = Bound::default();
        parse_niri(
            &format!("{NIRI_HEADER}\nbinds {{\n    Super+Shift+S {{ spawn \"pinakin\" \"shot\"; }}\n}}\n"),
            &mut found,
        );
        let mut all = defaults();
        annotate(&mut all, &found);
        let by = |id: &str| all.iter().find(|b| b.id == id).unwrap().clone();
        assert_eq!(by("screenshot").bound.as_deref(), Some("Super+Shift+S"));
        assert_eq!(
            by("select").conflict.as_deref(),
            Some("Pinakin's older bind for “Screenshot of the whole screen”; save the file again")
        );
        // Saving writes the new keys, with no key twice.
        let text = snippet(Compositor::Niri, &all);
        assert!(text.contains("Super+Shift+S { spawn \"pinakin-app\" \"--select\"; }"), "{text}");
        assert!(text.contains("Super+Shift+A { spawn \"pinakin\" \"shot\"; }"), "{text}");
    }

    /// niri's default config, as niri packages install it. It's GPL-3.0, so
    /// it isn't copied here; the test skips when niri isn't installed.
    const NIRI_DEFAULTS: &str = "/usr/share/doc/niri/default-config.kdl";

    #[test]
    fn the_defaults_are_free_in_niris_default_config() {
        let Ok(text) = std::fs::read_to_string(NIRI_DEFAULTS) else {
            eprintln!("skipped: {NIRI_DEFAULTS} isn't installed");
            return;
        };
        let mut found = Bound::default();
        parse_niri(&text, &mut found);
        assert!(found.taken.len() > 50, "the file was read: {}", found.taken.len());
        for b in defaults() {
            assert_eq!(found.taken.get(&normalize(&b.keys)), None, "{} clashes with niri's defaults", b.keys);
        }
    }

    #[test]
    fn cosmic_gets_steps() {
        let text = snippet(Compositor::Cosmic, &defaults());
        assert!(
            text.contains("Switch private mode: command \"pinakin private\", keys Super+Shift+X"),
            "{text}"
        );
    }

    #[test]
    fn gnome_gets_custom_shortcut_steps() {
        let text = snippet(Compositor::Gnome, &defaults());
        assert!(text.contains("GNOME Settings"));
        assert!(
            text.contains("Screenshot of an area: command \"pinakin-app --select\", keys Super+Shift+S"),
            "{text}"
        );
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
        assert_eq!(all["record"], "Super+Alt+V");
        assert!(!all.contains_key("unknown"));
    }

    #[test]
    fn the_compositor_comes_from_the_environment() {
        assert_eq!(detect(Some("niri"), false, false), Some(Compositor::Niri));
        assert_eq!(detect(Some("Hyprland"), false, false), Some(Compositor::Hyprland));
        assert_eq!(detect(Some("COSMIC"), false, false), Some(Compositor::Cosmic));
        assert_eq!(detect(Some("GNOME"), true, false), Some(Compositor::Niri));
        assert_eq!(detect(Some("ubuntu:GNOME"), false, false), Some(Compositor::Gnome));
        assert_eq!(detect(Some("gnome"), false, false), Some(Compositor::Gnome));
        assert_eq!(detect(Some("GNOME:Hyprland"), false, false), Some(Compositor::Hyprland));
        assert_eq!(detect(None, false, true), Some(Compositor::Hyprland));
        assert_eq!(detect(Some("KDE"), false, false), None);
    }

    const NIRI: &str = r#"
input { keyboard { xkb { layout "us"; } } }
binds {
    // A comment with { braces }
    Mod+Shift+R { switch-preset-column-width-back; }
    Mod+Shift+S hotkey-overlay-title="Shot" { spawn "/usr/bin/pinakin" "shot"; }
    Super+Alt+L allow-when-locked=true {
        spawn "swaylock" "-f";
    }
    /-Mod+Shift+X { spawn "pinakin" "private"; }
    Mod+Shift+O { spawn-sh "pinakin-app --toggle"; }
}
include "pinakin.kdl"
"#;

    #[test]
    fn niri_config_shows_our_binds_and_taken_keys() {
        let mut found = Bound::default();
        let includes = parse_niri(NIRI, &mut found);
        assert_eq!(includes, ["pinakin.kdl"]);
        assert_eq!(found.ours.get("screenshot").map(String::as_str), Some("Mod+Shift+S"));
        assert_eq!(found.ours.get("window").map(String::as_str), Some("Mod+Shift+O"));
        assert!(!found.ours.contains_key("private"), "commented out with /-");
        assert_eq!(
            found.taken.get("shift+super+r").map(String::as_str),
            Some("switch-preset-column-width-back")
        );
        assert_eq!(found.taken.get("alt+super+l").map(String::as_str), Some("spawn \"swaylock\" \"-f\""));
        assert!(!found.taken.contains_key("shift+super+x"));
    }

    #[test]
    fn binds_are_marked_bound_or_clashing() {
        let mut found = Bound::default();
        parse_niri(NIRI, &mut found);
        let mut keys = BTreeMap::new();
        keys.insert("record".to_owned(), "Super+Shift+R".to_owned());
        let mut all = binds(&keys);
        annotate(&mut all, &found);
        let by = |id: &str| all.iter().find(|b| b.id == id).unwrap().clone();
        assert_eq!(by("screenshot").bound.as_deref(), Some("Mod+Shift+S"));
        assert_eq!(by("record").conflict.as_deref(), Some("switch-preset-column-width-back"));
        assert_eq!(by("private").bound, None);
        assert_eq!(by("private").conflict, None);
    }

    #[test]
    fn keys_are_compared_whatever_the_spelling() {
        assert_eq!(normalize("Mod+Shift+S"), normalize("shift+super+s"));
        assert_eq!(normalize("Ctrl+Alt+Delete"), normalize("Alt+Control+Delete"));
        assert_ne!(normalize("Super+S"), normalize("Super+Shift+S"));
    }

    #[test]
    fn included_files_are_read_too() {
        let dir = std::env::temp_dir().join(format!("pinakin-niri-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.kdl"),
            "include \"pinakin.kdl\"\nbinds {\n    Mod+Q { close-window; }\n}\n",
        )
        .unwrap();
        std::fs::write(dir.join("pinakin.kdl"), snippet(Compositor::Niri, &defaults())).unwrap();
        let found = scan_niri(&dir.join("config.kdl"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.ours.len(), ACTIONS.len(), "{found:?}");
        assert_eq!(found.ours["record"], "Super+Alt+V");
        assert!(found.taken.contains_key("super+q"));
    }
}
