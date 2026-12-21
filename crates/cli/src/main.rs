use std::path::PathBuf;
use std::os::unix::process::CommandExt;
use std::process::{ExitCode, Stdio};

use clap::{Args, Parser, Subcommand, ValueEnum};
use pinakin_core::{ImageFormat, Rect};
use pinakin_daemon::client::{self, ClientError, START_TIMEOUT};
use pinakin_daemon::protocol::{
    ActivityKind, Client, ClientKind, PrivateArgs, RecordArgs, Reply, Request, Response,
    ScreenshotArgs, StopArgs,
};
use pinakin_daemon::server::{self, Options, Started};

/// Wayland screen recorder and screenshot tool.
#[derive(Debug, Parser)]
#[command(name = "pinakin", version)]
struct Cli {
    /// Log debug details to stderr.
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Take a screenshot and print the saved file's path. Starts the daemon if needed.
    Shot(ShotArgs),
    /// Start a recording, or stop the one that is running. Starts the daemon if needed.
    Toggle(ToggleArgs),
    /// Turn private mode on or off; without an argument, switch it. While it
    /// is on, nothing is captured.
    Private {
        #[arg(value_enum)]
        state: Option<OnOff>,
    },
    /// Run the MCP server for AI agents on stdin and stdout.
    Mcp,
    /// Run the background service that owns all capture.
    Daemon,
    /// Show whether the daemon is running.
    Status,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OnOff {
    On,
    Off,
}

#[derive(Debug, Args)]
struct ShotArgs {
    /// Capture one monitor, by connector name (e.g. eDP-1).
    #[arg(long, value_name = "NAME", conflicts_with = "region")]
    display: Option<String>,

    /// Capture a region in compositor coordinates.
    #[arg(long, value_name = "X,Y,W,H", value_parser = parse_region)]
    region: Option<Rect>,

    /// Image format (default from config, else png).
    #[arg(long, value_name = "png|jpeg")]
    format: Option<ImageFormat>,

    /// Output folder (default from config, else $XDG_PICTURES_DIR/Pinakin).
    #[arg(long, value_name = "DIR")]
    dir: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct ToggleArgs {
    /// Record one monitor, by connector name (e.g. eDP-1). Without --display
    /// or --region, pick the monitor in the portal dialog.
    #[arg(long, value_name = "NAME", conflicts_with = "region")]
    display: Option<String>,

    /// Record a region in compositor coordinates, inside one monitor.
    #[arg(long, value_name = "X,Y,W,H", value_parser = parse_region)]
    region: Option<Rect>,

    /// Frames per second, 1 to 120 (default from config, else 30).
    #[arg(long, value_parser = parse_fps)]
    fps: Option<u32>,

    /// Output folder (default from config, else $XDG_VIDEOS_DIR/Pinakin).
    #[arg(long, value_name = "DIR")]
    dir: Option<PathBuf>,
}

fn parse_fps(s: &str) -> Result<u32, String> {
    let fps: u32 = s.parse().map_err(|_| format!("not a number: {s:?}"))?;
    pinakin_core::config::check_fps(fps)
}

fn parse_region(s: &str) -> Result<Rect, String> {
    s.parse().map_err(|e: pinakin_core::Error| e.to_string())
}

fn init_logging(verbose: bool) {
    let default = if verbose { "debug" } else { "warn" };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(default));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
}

fn fail(code: &str, message: impl std::fmt::Display) -> ExitCode {
    eprintln!("pinakin: error [{code}]: {message}");
    ExitCode::FAILURE
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(cli.verbose);

    match cli.command {
        Command::Shot(args) => shot(args, cli.verbose).await,
        Command::Toggle(args) => toggle(args, cli.verbose).await,
        Command::Private { state } => private(state, cli.verbose).await,
        Command::Mcp => mcp(cli.verbose).await,
        Command::Daemon => daemon().await,
        Command::Status => status().await,
    }
}

/// Who the daemon sees: the user, through the CLI or a keybind.
fn me() -> Client {
    Client::user("cli")
}

fn socket() -> Result<PathBuf, ExitCode> {
    pinakin_daemon::runtime_dir()
        .map(|dir| pinakin_daemon::socket_path(&dir))
        .ok_or_else(|| fail("daemon_unavailable", "XDG_RUNTIME_DIR is not set"))
}

/// Starts `pinakin daemon` detached from this process and its terminal.
fn spawn_daemon(verbose: bool) -> std::io::Result<()> {
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    cmd.arg("daemon");
    if verbose {
        cmd.arg("--verbose");
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
}

async fn shot(args: ShotArgs, verbose: bool) -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let dir = match args.dir.map(std::path::absolute).transpose() {
        Ok(dir) => dir,
        Err(e) => return fail("io", format!("resolving --dir: {e}")),
    };
    let request = Request::Screenshot(ScreenshotArgs {
        display: args.display,
        region: args.region,
        format: args.format,
        dir,
    });

    let request = request.by(me());
    let response =
        client::call_or_start(&socket, &request, || spawn_daemon(verbose), START_TIMEOUT).await;
    match response {
        Ok(Response::Ok(Reply::Screenshot(capture))) => {
            println!("{}", capture.path.display());
            ExitCode::SUCCESS
        }
        Ok(Response::Ok(other)) => fail("daemon_protocol", format!("unexpected reply {other:?}")),
        Ok(Response::Error(e)) => fail(&e.code, e.message),
        Err(e) => fail(e.code(), e),
    }
}

async fn toggle(args: ToggleArgs, verbose: bool) -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let dir = match args.dir.map(std::path::absolute).transpose() {
        Ok(dir) => dir,
        Err(e) => return fail("io", format!("resolving --dir: {e}")),
    };
    let start = Request::RecordStart(RecordArgs {
        display: args.display,
        region: args.region,
        fps: args.fps,
        dir,
    });

    let start = start.by(me());
    let response =
        client::call_or_start(&socket, &start, || spawn_daemon(verbose), START_TIMEOUT).await;
    let response = match response {
        Ok(Response::Error(e)) if e.code == "already_recording" => {
            client::call(&socket, &Request::RecordStop(StopArgs::default()).by(me())).await
        }
        other => other,
    };
    match response {
        Ok(Response::Ok(Reply::RecordingStarted(r))) => {
            println!("recording started: {}", r.path.display());
            ExitCode::SUCCESS
        }
        Ok(Response::Ok(Reply::RecordingSaved(r))) => {
            println!(
                "recording saved: {} ({:.1} s, {} bytes)",
                r.path.display(),
                r.duration_secs,
                r.size_bytes
            );
            ExitCode::SUCCESS
        }
        Ok(Response::Ok(other)) => fail("daemon_protocol", format!("unexpected reply {other:?}")),
        Ok(Response::Error(e)) => fail(&e.code, e.message),
        Err(e) => fail(e.code(), e),
    }
}

async fn private(state: Option<OnOff>, verbose: bool) -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let on = state.map(|s| matches!(s, OnOff::On));
    let request = Request::SetPrivateMode(PrivateArgs { on }).by(me());
    let response =
        client::call_or_start(&socket, &request, || spawn_daemon(verbose), START_TIMEOUT).await;
    match response {
        Ok(Response::Ok(Reply::PrivateMode(p))) => {
            println!("private mode: {}", if p.on { "on" } else { "off" });
            if let Some(r) = p.stopped {
                println!(
                    "recording saved: {} ({:.1} s, {} bytes)",
                    r.path.display(),
                    r.duration_secs,
                    r.size_bytes
                );
            }
            ExitCode::SUCCESS
        }
        Ok(Response::Ok(other)) => fail("daemon_protocol", format!("unexpected reply {other:?}")),
        Ok(Response::Error(e)) => fail(&e.code, e.message),
        Err(e) => fail(e.code(), e),
    }
}

async fn mcp(verbose: bool) -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let launch: pinakin_mcp::Launcher = std::sync::Arc::new(move || spawn_daemon(verbose));
    match pinakin_mcp::serve_stdio(pinakin_mcp::Pinakin::new(socket, launch)).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail("mcp", e),
    }
}

async fn status() -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    match client::call(&socket, &Request::Status.by(me())).await {
        Ok(Response::Ok(Reply::Status(s))) => {
            println!("daemon: running (pid {}, version {})", s.pid, s.version);
            println!("uptime: {} s", s.uptime_secs);
            println!("private mode: {}", if s.private_mode { "on" } else { "off" });
            for a in &s.active {
                let what = match a.kind {
                    ActivityKind::Screenshot => "screenshot",
                    ActivityKind::Recording => "recording",
                };
                let who = match a.client.kind {
                    ClientKind::Agent => format!("agent {}", a.client.name),
                    ClientKind::User => a.client.name.clone(),
                };
                println!("capturing: {what} of {} for {who}", a.target);
            }
            println!("captures pending: {}", s.captures_pending);
            match s.recordings.as_slice() {
                [] => println!("recording: none"),
                recordings => {
                    for r in recordings {
                        println!(
                            "recording: {} ({:.0} s, {} fps)",
                            r.path.display(),
                            r.elapsed_secs,
                            r.fps
                        );
                    }
                }
            }
            ExitCode::SUCCESS
        }
        Ok(Response::Ok(other)) => fail("daemon_protocol", format!("unexpected reply {other:?}")),
        Ok(Response::Error(e)) => fail(&e.code, e.message),
        Err(ClientError::NotRunning) => {
            println!("daemon: not running");
            ExitCode::FAILURE
        }
        Err(e) => fail(e.code(), e),
    }
}

async fn daemon() -> ExitCode {
    let opts = match Options::from_env() {
        Ok(opts) => opts,
        Err(e) => return fail("daemon_start", e),
    };
    let daemon = match server::bind(opts) {
        Ok(Started::Ready(daemon)) => daemon,
        Ok(Started::AlreadyRunning) => {
            eprintln!("pinakin: daemon is already running");
            return ExitCode::SUCCESS;
        }
        Err(e) => return fail("daemon_start", e),
    };
    daemon.run(shutdown_signal()).await;
    ExitCode::SUCCESS
}

async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("installing SIGTERM handler");
    let mut hangup = signal(SignalKind::hangup()).expect("installing SIGHUP handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
        _ = hangup.recv() => {}
    }
}
