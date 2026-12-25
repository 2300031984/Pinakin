//! End-to-end: `pinakin mcp` as an agent runs it, a child process spoken to
//! over stdio. The server starts the daemon on the first tool call; the
//! daemon talks to a mock Screenshot portal on a private bus.

// The mock portal runs on a private D-Bus: Linux only (D113).
#![cfg(target_os = "linux")]

#[path = "../../daemon/tests/support/mod.rs"]
mod support;

use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use base64::Engine;
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, ContentBlock};
use rmcp::transport::TokioChildProcess;
use serde_json::{Value, json};
use support::{MockPortal, PrivateBus, Reply};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// An isolated environment: its own runtime dir (so its own daemon), config
/// and output dirs. Stops the daemon it started on drop.
struct Env {
    tmp: tempfile::TempDir,
    bus_address: String,
}

impl Env {
    fn new(bus: &PrivateBus) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("run")).unwrap();
        let config = tmp.path().join("config/pinakin");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("config.toml"),
            format!(
                // No monitor layout without Wayland, and no notification
                // server on the test bus: allow bare captures, ask nothing.
                "[output]\nscreenshot_dir = \"{}\"\nvideo_dir = \"{}\"\n\
                 [privacy]\nagent_approval = \"never\"\nagent_full_display = true\n",
                tmp.path().join("shots").display(),
                tmp.path().join("videos").display()
            ),
        )
        .unwrap();
        Env { tmp, bus_address: bus.address.clone() }
    }

    fn runtime_dir(&self) -> PathBuf {
        self.tmp.path().join("run")
    }

    fn shots(&self) -> PathBuf {
        self.tmp.path().join("shots")
    }

    fn mcp(&self) -> tokio::process::Command {
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_pinakin"));
        cmd.arg("mcp")
            .current_dir(self.tmp.path())
            .env("XDG_RUNTIME_DIR", self.runtime_dir())
            .env("XDG_CONFIG_HOME", self.tmp.path().join("config"))
            .env("DBUS_SESSION_BUS_ADDRESS", &self.bus_address)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("RUST_LOG");
        cmd
    }

    /// Pid recorded by the daemon holding this environment's lock.
    fn daemon_pid(&self) -> Option<u32> {
        let text = std::fs::read_to_string(self.runtime_dir().join("pinakin/daemon.lock")).ok()?;
        text.trim().parse().ok()
    }

    fn daemon_alive(&self) -> bool {
        self.daemon_pid().is_some_and(|pid| PathBuf::from(format!("/proc/{pid}")).exists())
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        if let Some(pid) = self.daemon_pid() {
            let _ = std::process::Command::new("kill").arg(pid.to_string()).status();
        }
    }
}

/// M4: an agent starts `pinakin mcp`, captures, and sees the image; the
/// daemon it started stays up after the agent goes away.
#[tokio::test(flavor = "multi_thread")]
async fn agent_screenshot_over_stdio_starts_the_daemon() {
    let bus = PrivateBus::start();
    let portal_dir = tempfile::tempdir().unwrap();
    let _portal =
        MockPortal::start(&bus, Reply::Success { width: 320, height: 200 }, portal_dir.path()).await;
    let env = Env::new(&bus);
    assert!(!env.daemon_alive());

    let (transport, _) = TokioChildProcess::builder(env.mcp()).stderr(Stdio::null()).spawn().unwrap();
    let client = ().serve(transport).await.expect("pinakin mcp initializes");

    assert_eq!(client.list_all_tools().await.unwrap().len(), 8);
    let r = client
        .call_tool(CallToolRequestParams::new("screenshot").with_arguments(Default::default()))
        .await
        .unwrap();

    assert_ne!(r.is_error, Some(true), "{r:?}");
    let image = r
        .content
        .iter()
        .find_map(|c| match c {
            ContentBlock::Image(i) => Some(i),
            _ => None,
        })
        .expect("an image block");
    assert_eq!(image.mime_type, "image/png");
    let png = base64::engine::general_purpose::STANDARD.decode(&image.data).unwrap();
    let decoded = image::load_from_memory(&png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (320, 200));
    assert_eq!(std::fs::read_dir(env.shots()).unwrap().count(), 1);
    assert!(env.daemon_alive(), "the server started the daemon");

    client.cancel().await.unwrap();
    assert!(env.daemon_alive(), "the daemon outlives the MCP server");
}

/// Nothing but JSON-RPC reaches stdout, and the server exits when the agent
/// closes stdin.
#[tokio::test(flavor = "multi_thread")]
async fn stdout_carries_only_protocol_and_eof_ends_the_server() {
    let bus = PrivateBus::start();
    let env = Env::new(&bus);
    let mut child = env
        .mcp()
        .arg("--verbose")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();

    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": {"name": "test", "version": "0"},
    }});
    stdin.write_all(format!("{init}\n").as_bytes()).await.unwrap();
    let reply: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(reply["result"]["serverInfo"]["name"], "pinakin");

    for msg in [
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    ] {
        stdin.write_all(format!("{msg}\n").as_bytes()).await.unwrap();
    }
    drop(stdin);

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut replies = Vec::new();
    while let Some(line) = tokio::time::timeout_at(deadline.into(), lines.next_line())
        .await
        .expect("stdout closes after EOF")
        .unwrap()
    {
        let msg: Value =
            serde_json::from_str(&line).unwrap_or_else(|e| panic!("stdout line is not JSON ({e}): {line}"));
        assert_eq!(msg["jsonrpc"], "2.0", "{line}");
        replies.push(msg);
    }
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(replies[0]["id"], 2);
    assert_eq!(replies[0]["result"]["tools"].as_array().unwrap().len(), 8);

    let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .expect("server exits on EOF")
        .unwrap();
    assert!(status.success(), "{status}");
    assert!(!env.daemon_alive(), "listing tools does not start the daemon");
}
