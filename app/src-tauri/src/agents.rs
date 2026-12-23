//! Connecting agents to `pinakin mcp` (5.6): Claude Code through its own
//! CLI, Codex through its config file, and a JSON snippet for any other MCP
//! client. Each also shows the exact command or text, to do it by hand.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Serialize;
use toml_edit::{Array, DocumentMut, Item, Table, value};

use crate::error::{Result, UiError};

/// The name every agent knows Pinakin's MCP server by.
pub const SERVER_NAME: &str = "pinakin";
/// How long a `claude` command may take.
const CLAUDE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Agents {
    pub claude: Agent,
    pub codex: Agent,
    /// For any other MCP client.
    pub generic: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Agent {
    /// Whether the agent's command is on `PATH`.
    pub installed: bool,
    /// `None` when it couldn't be checked.
    pub connected: Option<bool>,
    /// The command to run, or the text to add, to connect by hand.
    pub snippet: String,
    /// Where the change goes, e.g. `~/.codex/config.toml`.
    pub target: String,
}

/// `PATH`, plus `~/.local/bin` and `~/.cargo/bin`: an app started by the
/// compositor often has a shorter `PATH` than a terminal.
pub fn search_path() -> Option<std::ffi::OsString> {
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(home) = dirs::home_dir() {
        for extra in [home.join(".local/bin"), home.join(".cargo/bin")] {
            if !dirs.contains(&extra) {
                dirs.push(extra);
            }
        }
    }
    std::env::join_paths(dirs).ok()
}

/// `name` found in `path_var` (a `PATH` value), if it is a file.
pub fn find_on_path(name: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path_var?).map(|dir| dir.join(name)).find(|p| p.is_file())
}

/// How agents should run Pinakin: `pinakin` when that is on `PATH`, else
/// the full path of the `pinakin` next to this app.
pub fn pinakin_command(beside_app: Option<&Path>, path_var: Option<&OsStr>) -> String {
    if find_on_path("pinakin", path_var).is_some() {
        return "pinakin".into();
    }
    beside_app.map_or_else(|| "pinakin".into(), |p| p.display().to_string())
}

/// Quotes `s` for a shell, when it needs it.
fn shell_word(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._+-=:@".contains(c)) {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

pub fn claude_add_args(pinakin: &str) -> Vec<String> {
    ["mcp", "add", "--scope", "user", SERVER_NAME, "--", pinakin, "mcp"].map(String::from).to_vec()
}

pub fn claude_remove_args() -> Vec<String> {
    ["mcp", "remove", "--scope", "user", SERVER_NAME].map(String::from).to_vec()
}

/// The command [`connect_claude`] runs, to show and copy.
pub fn claude_snippet(pinakin: &str) -> String {
    let words: Vec<String> = claude_add_args(pinakin).iter().map(|w| shell_word(w)).collect();
    format!("claude {}", words.join(" "))
}

/// `$CODEX_HOME/config.toml`, by default `~/.codex/config.toml`.
pub fn codex_config_path() -> Option<PathBuf> {
    match std::env::var_os("CODEX_HOME") {
        Some(home) if !home.is_empty() => Some(PathBuf::from(home).join("config.toml")),
        _ => dirs::home_dir().map(|h| h.join(".codex/config.toml")),
    }
}

fn codex_table(pinakin: &str) -> Table {
    let mut t = Table::new();
    t["command"] = value(pinakin);
    t["args"] = value(Array::from_iter(["mcp"]));
    t
}

/// The lines to add to Codex's config.
pub fn codex_snippet(pinakin: &str) -> String {
    let mut doc = DocumentMut::new();
    let mut servers = Table::new();
    servers.set_implicit(true);
    servers.insert(SERVER_NAME, Item::Table(codex_table(pinakin)));
    doc.insert("mcp_servers", Item::Table(servers));
    doc.to_string().trim_end().to_owned()
}

/// The JSON most MCP clients take.
pub fn generic_snippet(pinakin: &str) -> String {
    let command = serde_json::Value::from(pinakin);
    format!(
        "{{\n  \"mcpServers\": {{\n    \"{SERVER_NAME}\": {{ \"command\": {command}, \"args\": [\"mcp\"] }}\n  }}\n}}"
    )
}

fn parse(text: &str) -> Result<DocumentMut> {
    text.parse()
        .map_err(|e| UiError::new("config_invalid", format!("Codex's config.toml is not valid TOML: {e}")))
}

pub fn codex_connected(text: &str) -> bool {
    parse(text)
        .ok()
        .and_then(|doc| doc.get("mcp_servers").and_then(|s| s.get(SERVER_NAME)).map(drop))
        .is_some()
}

/// Codex's config with Pinakin's server added, or replaced.
pub fn codex_connect(text: &str, pinakin: &str) -> Result<String> {
    let mut doc = parse(text)?;
    let servers = doc.as_table_mut().entry("mcp_servers").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    let Some(servers) = servers.as_table_mut() else {
        return Err(UiError::new("config_invalid", "mcp_servers in Codex's config.toml is not a table"));
    };
    servers.insert(SERVER_NAME, Item::Table(codex_table(pinakin)));
    Ok(doc.to_string())
}

/// Codex's config without Pinakin's server.
pub fn codex_disconnect(text: &str) -> Result<String> {
    let mut doc = parse(text)?;
    if let Some(servers) = doc.get_mut("mcp_servers").and_then(Item::as_table_like_mut) {
        servers.remove(SERVER_NAME);
    }
    Ok(doc.to_string())
}

fn read(path: &Path) -> Result<String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(UiError::io(format!("reading {}", path.display()), e)),
    }
}

fn write(path: &Path, text: &str) -> Result<()> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| UiError::io(format!("creating {}", dir.display()), e))?;
    }
    let tmp = target.with_extension("toml.pinakin-tmp");
    std::fs::write(&tmp, text).map_err(|e| UiError::io(format!("writing {}", tmp.display()), e))?;
    std::fs::rename(&tmp, &target).map_err(|e| UiError::io(format!("saving {}", target.display()), e))
}

/// Adds or removes Pinakin in Codex's config file.
pub fn set_codex(path: &Path, pinakin: &str, connect: bool) -> Result<()> {
    let text = read(path)?;
    let next = if connect { codex_connect(&text, pinakin)? } else { codex_disconnect(&text)? };
    write(path, &next)
}

/// Runs `claude` with `args`, returning whether it succeeded and its output.
async fn run_claude(claude: &Path, args: &[String]) -> Result<(bool, String)> {
    let child =
        tokio::process::Command::new(claude).args(args).stdin(Stdio::null()).kill_on_drop(true).output();
    let out = tokio::time::timeout(CLAUDE_TIMEOUT, child)
        .await
        .map_err(|_| UiError::new("agent_timeout", "the claude command did not finish within 30 s"))?
        .map_err(|e| UiError::io("running claude", e))?;
    let text = String::from_utf8_lossy(if out.status.success() { &out.stdout } else { &out.stderr });
    Ok((out.status.success(), text.trim().to_owned()))
}

/// Whether Claude Code knows a server called `pinakin`.
pub async fn claude_connected(claude: &Path) -> Option<bool> {
    run_claude(claude, &["mcp".into(), "get".into(), SERVER_NAME.into()]).await.ok().map(|(ok, _)| ok)
}

/// Adds or removes Pinakin in Claude Code's user-wide MCP servers.
pub async fn set_claude(claude: &Path, pinakin: &str, connect: bool) -> Result<()> {
    let args = if connect { claude_add_args(pinakin) } else { claude_remove_args() };
    match run_claude(claude, &args).await? {
        (true, _) => Ok(()),
        (false, why) => Err(UiError::new("agent_command_failed", format!("claude said: {why}"))),
    }
}

/// Both agents' state, as far as it can be checked.
pub async fn agents(pinakin: &str, path_var: Option<&OsStr>) -> Agents {
    let claude = find_on_path("claude", path_var);
    let codex_path = codex_config_path();
    let codex_connected = codex_path.as_deref().and_then(|p| read(p).ok()).map(|t| codex_connected(&t));
    Agents {
        claude: Agent {
            installed: claude.is_some(),
            connected: match &claude {
                Some(c) => claude_connected(c).await,
                None => Some(false),
            },
            snippet: claude_snippet(pinakin),
            target: "Claude Code's user MCP servers".into(),
        },
        codex: Agent {
            installed: find_on_path("codex", path_var).is_some(),
            connected: codex_connected,
            snippet: codex_snippet(pinakin),
            target: codex_path.as_deref().map_or_else(|| "~/.codex/config.toml".into(), crate::contract_home),
        },
        generic: generic_snippet(pinakin),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_show_the_exact_command() {
        assert_eq!(claude_snippet("pinakin"), "claude mcp add --scope user pinakin -- pinakin mcp");
        assert_eq!(
            claude_snippet("/opt/my apps/pinakin"),
            "claude mcp add --scope user pinakin -- '/opt/my apps/pinakin' mcp"
        );
        assert_eq!(
            codex_snippet("pinakin"),
            "[mcp_servers.pinakin]\ncommand = \"pinakin\"\nargs = [\"mcp\"]"
        );
        let json: serde_json::Value = serde_json::from_str(&generic_snippet("pinakin")).unwrap();
        assert_eq!(json["mcpServers"]["pinakin"]["args"][0], "mcp");
    }

    #[test]
    fn codex_config_keeps_everything_else() {
        let before = "model = \"o4\"   # mine\n\n[mcp_servers.other]\ncommand = \"other\"\n";
        assert!(!codex_connected(before));
        let connected = codex_connect(before, "/usr/bin/pinakin").unwrap();
        assert!(connected.starts_with(before), "{connected}");
        assert!(
            connected.contains("[mcp_servers.pinakin]\ncommand = \"/usr/bin/pinakin\"\nargs = [\"mcp\"]")
        );
        assert!(codex_connected(&connected));
        assert_eq!(
            codex_connect(&connected, "/usr/bin/pinakin").unwrap(),
            connected,
            "connecting twice changes nothing"
        );

        let removed = codex_disconnect(&connected).unwrap();
        assert!(!codex_connected(&removed));
        assert!(removed.contains("[mcp_servers.other]") && removed.contains("# mine"), "{removed}");
    }

    #[test]
    fn codex_files_are_written_and_broken_ones_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("codex/config.toml");
        set_codex(&path, "pinakin", true).unwrap();
        assert!(codex_connected(&std::fs::read_to_string(&path).unwrap()));
        set_codex(&path, "pinakin", false).unwrap();
        assert!(!codex_connected(&std::fs::read_to_string(&path).unwrap()));

        std::fs::write(&path, "model = ").unwrap();
        assert_eq!(set_codex(&path, "pinakin", true).unwrap_err().code, "config_invalid");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "model = ");
    }

    #[test]
    fn pinakin_is_found_on_path_or_beside_the_app() {
        let tmp = tempfile::tempdir().unwrap();
        let beside = tmp.path().join("target/pinakin");
        let path_var = std::env::join_paths([tmp.path().join("bin")]).unwrap();
        assert_eq!(pinakin_command(Some(&beside), Some(&path_var)), beside.display().to_string());
        std::fs::create_dir_all(tmp.path().join("bin")).unwrap();
        std::fs::write(tmp.path().join("bin/pinakin"), "").unwrap();
        assert_eq!(pinakin_command(Some(&beside), Some(&path_var)), "pinakin");
    }
}
