use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use pinakin_core::{ShotOptions, take_screenshot};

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
    /// Take a full-screen screenshot and print the saved file's path.
    Shot {
        /// Output folder (default: $XDG_PICTURES_DIR/Pinakin).
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
    },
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

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(cli.verbose);

    match cli.command {
        Command::Shot { dir } => match take_screenshot(&ShotOptions { dir }).await {
            Ok(path) => {
                println!("{}", path.display());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("pinakin: error [{}]: {e}", e.code());
                ExitCode::FAILURE
            }
        },
    }
}
