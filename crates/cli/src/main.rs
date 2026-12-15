use std::path::PathBuf;
use std::os::unix::process::CommandExt;
use std::process::{ExitCode, Stdio};

use clap::{Args, Parser, Subcommand};
use pinakin_core::{ImageFormat, Rect};
use pinakin_daemon::client::{self, ClientError, START_TIMEOUT};
use pinakin_daemon::protocol::{Reply, Request, Response, ScreenshotArgs};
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
    /// Run the background service that owns all capture.
    Daemon,
    /// Show whether the daemon is running.
    Status,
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
        Command::Daemon => daemon().await,
        Command::Status => status().await,
    }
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

async fn status() -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    match client::call(&socket, &Request::Status).await {
        Ok(Response::Ok(Reply::Status(s))) => {
            println!("daemon: running (pid {}, version {})", s.pid, s.version);
            println!("uptime: {} s", s.uptime_secs);
            println!("captures pending: {}", s.captures_pending);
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
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}
