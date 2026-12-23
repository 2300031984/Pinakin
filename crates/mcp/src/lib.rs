//! `pinakin mcp`: an MCP server over stdio for AI agents (5.3). It is
//! stateless: every tool forwards to the daemon over its socket, starting the
//! daemon first if needed.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use pinakin_core::captures::CaptureKind;
use pinakin_core::{ImageFormat, Rect};
use pinakin_daemon::client::{self, START_TIMEOUT};
use pinakin_daemon::protocol::{
    Client, ErrorReply, FramesArgs, ListArgs, RecordArgs, Reply, Request, Response, ScreenshotArgs, StopArgs,
};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{
    ErrorData, Peer, RoleServer, ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub mod images;

/// Starts the daemon when it is not running.
pub type Launcher = Arc<dyn Fn() -> io::Result<()> + Send + Sync>;

/// Default and largest `n` for `latest_screenshots`.
pub const DEFAULT_LATEST: u32 = 5;
pub const MAX_LATEST: u32 = 20;

const INSTRUCTIONS: &str = "\
Pinakin captures this Linux desktop (Wayland) so you can see what is on screen, \
for example the UI you are working on. Coordinates are compositor logical \
coordinates, the same as `list_displays` reports; call it first to find monitor \
names and positions. Always pass a `display` or a `region`: captures without one \
fail with `scope_denied` unless the user allowed full-display capture. The user \
may be asked to approve you in a desktop notification, so a call can wait for up \
to a minute. Images are scaled to at most 1920 px on the longer edge; the saved \
files keep full resolution. Errors are JSON: {\"error\": {\"code\", \"message\"}}. \
`private_mode` means the user has paused all capture: don't retry, tell them. \
`consent_denied` means they refused this capture.";

/// A rectangle in compositor logical coordinates.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Region {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width, at least 1.
    pub width: u32,
    /// Height, at least 1.
    pub height: u32,
}

impl From<Region> for Rect {
    fn from(r: Region) -> Rect {
        Rect { x: r.x, y: r.y, width: r.width, height: r.height }
    }
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotParams {
    /// Capture one monitor, by name from `list_displays` (e.g. "eDP-1").
    pub display: Option<String>,
    /// Capture this rectangle. Not combinable with `display`.
    pub region: Option<Region>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordStartParams {
    /// Frames per second, 1 to 120. Default from the user's config (30).
    pub fps: Option<u32>,
    /// Record this rectangle, at least 32x32, inside one monitor.
    pub region: Option<Region>,
    /// Record one monitor, by name from `list_displays`.
    pub display: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordStopParams {
    /// The id `record_start` returned.
    pub id: String,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LatestParams {
    /// How many, 1 to 20. Default 5.
    pub n: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FramesParams {
    /// Path of a recording, as `record_stop` or `list_captures` gave it.
    pub path: String,
    /// Times in seconds from the start, 1 to 20 of them.
    pub timestamps: Vec<f64>,
}

#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Screenshot,
    Recording,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListCapturesParams {
    /// How many, 1 to 200. Default 20.
    pub limit: Option<u32>,
    /// Only screenshots or only recordings.
    pub kind: Option<Kind>,
}

/// The MCP server.
#[derive(Clone)]
pub struct Pinakin {
    socket: PathBuf,
    launch: Launcher,
    tool_router: ToolRouter<Self>,
}

fn error_result(e: &ErrorReply) -> CallToolResult {
    let body = json!({"error": {"code": e.code, "message": e.message}});
    CallToolResult::error(vec![ContentBlock::text(body.to_string())])
}

fn json_block(value: serde_json::Value) -> ContentBlock {
    ContentBlock::text(serde_json::to_string_pretty(&value).expect("JSON values serialize"))
}

fn image_block(bytes: Vec<u8>, budget: usize) -> Result<(ContentBlock, u32, u32), ErrorReply> {
    let p = images::prepare(bytes, budget).map_err(|e| ErrorReply::new("image_error", e))?;
    Ok((ContentBlock::image(p.base64, p.mime), p.width, p.height))
}

async fn read_image(path: &std::path::Path, budget: usize) -> Result<(ContentBlock, u32, u32), ErrorReply> {
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|e| ErrorReply::new("io", format!("reading {}: {e}", path.display())))?;
    tokio::task::spawn_blocking(move || image_block(bytes, budget))
        .await
        .map_err(|e| ErrorReply::new("internal", e.to_string()))?
}

fn stem(path: &std::path::Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Wraps a tool body: errors become a structured error result.
fn finish(result: Result<CallToolResult, ErrorReply>) -> Result<CallToolResult, ErrorData> {
    Ok(result.unwrap_or_else(|e| {
        tracing::info!(code = %e.code, message = %e.message, "tool failed");
        error_result(&e)
    }))
}

/// The agent behind `peer`, as the daemon sees it: the MCP client's name
/// from the handshake (e.g. `claude-code`) and the tool it called.
fn agent(peer: &Peer<RoleServer>, tool: &str) -> Client {
    let name = peer
        .peer_info()
        .map(|info| info.client_info.name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "unknown-agent".to_owned());
    Client::agent(name, tool)
}

fn unexpected(reply: Reply) -> ErrorReply {
    ErrorReply::new("daemon_protocol", format!("unexpected reply {reply:?}"))
}

#[tool_router]
impl Pinakin {
    pub fn new(socket: PathBuf, launch: Launcher) -> Self {
        Pinakin { socket, launch, tool_router: Self::tool_router() }
    }

    /// Sends one request to the daemon, starting it if needed.
    async fn call(&self, client: Client, request: Request) -> Result<Reply, ErrorReply> {
        let launch = self.launch.clone();
        let request = request.by(client);
        match client::call_or_start(&self.socket, &request, move || launch(), START_TIMEOUT).await {
            Ok(Response::Ok(reply)) => Ok(reply),
            Ok(Response::Error(e)) => Err(e),
            Err(e) => Err(ErrorReply::new(e.code(), e.to_string())),
        }
    }

    #[tool(description = "Take a screenshot and return it as an image, with its file path and capture id. \
        Pass `display` or `region`; without them the call fails with `scope_denied` unless the user \
        allowed full-display capture.")]
    async fn screenshot(
        &self,
        peer: Peer<RoleServer>,
        Parameters(p): Parameters<ScreenshotParams>,
    ) -> Result<CallToolResult, ErrorData> {
        finish(
            async {
                let args = ScreenshotArgs {
                    display: p.display,
                    region: p.region.map(Rect::from),
                    format: Some(ImageFormat::Png),
                    dir: None,
                };
                let request = Request::Screenshot(args);
                let capture = match self.call(agent(&peer, "screenshot"), request).await? {
                    Reply::Screenshot(c) => c,
                    other => return Err(unexpected(other)),
                };
                let (image, sent_w, sent_h) = read_image(&capture.path, images::budget(1)).await?;
                let info = json!({
                    "id": stem(&capture.path),
                    "path": capture.path,
                    "width": capture.width,
                    "height": capture.height,
                    "sent_width": sent_w,
                    "sent_height": sent_h,
                });
                Ok(CallToolResult::success(vec![image, json_block(info)]))
            }
            .await,
        )
    }

    #[tool(description = "Start recording the screen to an MP4 file. Returns the recording id. \
        Pass `display` or `region` (at least 32x32); without them the call fails with `scope_denied` \
        unless the user allowed full-display capture, and then the user picks a monitor. Only one \
        recording runs at a time; stop it with `record_stop`.")]
    async fn record_start(
        &self,
        peer: Peer<RoleServer>,
        Parameters(p): Parameters<RecordStartParams>,
    ) -> Result<CallToolResult, ErrorData> {
        finish(
            async {
                let args = RecordArgs {
                    display: p.display,
                    region: p.region.map(Rect::from),
                    fps: p.fps,
                    dir: None,
                };
                let request = Request::RecordStart(args);
                match self.call(agent(&peer, "record_start"), request).await? {
                    Reply::RecordingStarted(r) => Ok(CallToolResult::success(vec![json_block(
                        json!({"id": r.id, "path": r.path, "fps": r.fps}),
                    )])),
                    other => Err(unexpected(other)),
                }
            }
            .await,
        )
    }

    #[tool(description = "Stop a recording and finish its file. Returns the file path, duration in seconds \
        and size in bytes. Use `extract_frames` to look at it.")]
    async fn record_stop(
        &self,
        peer: Peer<RoleServer>,
        Parameters(p): Parameters<RecordStopParams>,
    ) -> Result<CallToolResult, ErrorData> {
        finish(
            async {
                let request = Request::RecordStop(StopArgs { id: Some(p.id) });
                match self.call(agent(&peer, "record_stop"), request).await? {
                    Reply::RecordingSaved(r) => Ok(CallToolResult::success(vec![json_block(json!({
                        "id": r.id,
                        "path": r.path,
                        "duration_secs": r.duration_secs,
                        "size_bytes": r.size_bytes,
                    }))])),
                    other => Err(unexpected(other)),
                }
            }
            .await,
        )
    }

    #[tool(description = "List the recordings in progress, with their ids and elapsed seconds.")]
    async fn record_status(&self, peer: Peer<RoleServer>) -> Result<CallToolResult, ErrorData> {
        finish(
            async {
                let request = Request::Status;
                match self.call(agent(&peer, "record_status"), request).await? {
                    Reply::Status(s) => {
                        Ok(CallToolResult::success(vec![json_block(json!({"recordings": s.recordings}))]))
                    }
                    other => Err(unexpected(other)),
                }
            }
            .await,
        )
    }

    #[tool(description = "Return the most recent screenshots as images, newest first, each preceded by \
        its id and path. Includes screenshots the user took.")]
    async fn latest_screenshots(
        &self,
        peer: Peer<RoleServer>,
        Parameters(p): Parameters<LatestParams>,
    ) -> Result<CallToolResult, ErrorData> {
        finish(
            async {
                let n = p.n.unwrap_or(DEFAULT_LATEST);
                if !(1..=MAX_LATEST).contains(&n) {
                    return Err(ErrorReply::new(
                        "invalid_request",
                        format!("n must be between 1 and {MAX_LATEST}"),
                    ));
                }
                let args = ListArgs { limit: Some(n as usize), kind: Some(CaptureKind::Screenshot) };
                let request = Request::ListCaptures(args);
                let captures = match self.call(agent(&peer, "latest_screenshots"), request).await? {
                    Reply::Captures(c) => c.captures,
                    other => return Err(unexpected(other)),
                };
                if captures.is_empty() {
                    return Ok(CallToolResult::success(vec![json_block(json!({"screenshots": []}))]));
                }
                let budget = images::budget(captures.len());
                let mut content = Vec::with_capacity(captures.len() * 2);
                for c in captures {
                    let (image, _, _) = read_image(&c.path, budget).await?;
                    content.push(json_block(json!({
                        "id": c.id, "path": c.path, "modified": c.modified,
                        "width": c.width, "height": c.height,
                    })));
                    content.push(image);
                }
                Ok(CallToolResult::success(content))
            }
            .await,
        )
    }

    #[tool(description = "Return frames of a recording at the given times (seconds) as images. \
        The path must be a Pinakin recording, as given by `record_stop` or `list_captures`.")]
    async fn extract_frames(
        &self,
        peer: Peer<RoleServer>,
        Parameters(p): Parameters<FramesParams>,
    ) -> Result<CallToolResult, ErrorData> {
        finish(
            async {
                let args = FramesArgs {
                    path: PathBuf::from(p.path),
                    timestamps: p.timestamps,
                    max_edge: Some(images::MAX_EDGE),
                };
                let request = Request::ExtractFrames(args);
                let frames = match self.call(agent(&peer, "extract_frames"), request).await? {
                    Reply::Frames(f) => f.frames,
                    other => return Err(unexpected(other)),
                };
                let content = tokio::task::spawn_blocking(move || {
                    use base64::Engine;
                    let budget = images::budget(frames.len());
                    let mut content = Vec::with_capacity(frames.len() * 2);
                    for f in frames {
                        let bytes = base64::engine::general_purpose::STANDARD
                            .decode(&f.png_base64)
                            .map_err(|e| ErrorReply::new("daemon_protocol", e.to_string()))?;
                        let (image, _, _) = image_block(bytes, budget)?;
                        content.push(json_block(json!({
                            "timestamp_secs": f.timestamp_secs, "width": f.width, "height": f.height,
                        })));
                        content.push(image);
                    }
                    Ok::<_, ErrorReply>(content)
                })
                .await
                .map_err(|e| ErrorReply::new("internal", e.to_string()))??;
                Ok(CallToolResult::success(content))
            }
            .await,
        )
    }

    #[tool(
        description = "List the monitors: name, position and size in logical coordinates, and scale (0 if unknown)."
    )]
    async fn list_displays(&self, peer: Peer<RoleServer>) -> Result<CallToolResult, ErrorData> {
        finish(
            async {
                let request = Request::ListDisplays;
                let displays = match self.call(agent(&peer, "list_displays"), request).await? {
                    Reply::Displays(d) => d.displays,
                    other => return Err(unexpected(other)),
                };
                let displays: Vec<_> = displays
                    .into_iter()
                    .map(|d| {
                        json!({
                            "name": d.name,
                            "x": d.logical.x,
                            "y": d.logical.y,
                            "width": d.logical.width,
                            "height": d.logical.height,
                            "scale": d.scale,
                        })
                    })
                    .collect();
                Ok(CallToolResult::success(vec![json_block(json!({"displays": displays}))]))
            }
            .await,
        )
    }

    #[tool(description = "List recent screenshots and recordings, newest first, with id, kind, path, \
        size, modification time and, for screenshots, image size.")]
    async fn list_captures(
        &self,
        peer: Peer<RoleServer>,
        Parameters(p): Parameters<ListCapturesParams>,
    ) -> Result<CallToolResult, ErrorData> {
        finish(
            async {
                let args = ListArgs {
                    limit: p.limit.map(|l| l as usize),
                    kind: p.kind.map(|k| match k {
                        Kind::Screenshot => CaptureKind::Screenshot,
                        Kind::Recording => CaptureKind::Recording,
                    }),
                };
                let request = Request::ListCaptures(args);
                match self.call(agent(&peer, "list_captures"), request).await? {
                    Reply::Captures(c) => {
                        Ok(CallToolResult::success(vec![json_block(json!({"captures": c.captures}))]))
                    }
                    other => Err(unexpected(other)),
                }
            }
            .await,
        )
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Pinakin {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("pinakin", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// Serves MCP on stdin and stdout until the client disconnects.
pub async fn serve_stdio(server: Pinakin) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let service = server.serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
