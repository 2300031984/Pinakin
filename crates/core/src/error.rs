use std::path::PathBuf;

/// Errors from capture operations.
///
/// Each variant maps to a stable machine-readable code via [`Error::code`], so
/// callers (CLI now, daemon and MCP later) can tell failure kinds apart.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no D-Bus session bus: {0}")]
    NoSessionBus(String),

    #[error("screenshot portal is not available: {0}")]
    PortalUnavailable(String),

    #[error("the screenshot request was cancelled")]
    PortalCancelled,

    #[error(
        "the screenshot portal denied or failed the request; check that a portal backend \
         with Screenshot support is installed and that access is allowed"
    )]
    PortalDenied,

    #[error("unexpected portal response: {0}")]
    PortalProtocol(String),

    #[error("portal returned a URI that is not a local file: {0}")]
    UnsupportedUri(String),

    #[error("portal image is not a PNG: {}", .0.display())]
    UnexpectedFormat(PathBuf),

    #[error("could not determine an output folder (no picture or home directory)")]
    NoOutputDir,

    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl Error {
    /// Stable, machine-readable error code.
    pub fn code(&self) -> &'static str {
        match self {
            Error::NoSessionBus(_) => "no_session_bus",
            Error::PortalUnavailable(_) => "portal_unavailable",
            Error::PortalCancelled => "portal_cancelled",
            Error::PortalDenied => "portal_denied",
            Error::PortalProtocol(_) => "portal_protocol",
            Error::UnsupportedUri(_) => "unsupported_uri",
            Error::UnexpectedFormat(_) => "unexpected_format",
            Error::NoOutputDir => "no_output_dir",
            Error::Io { .. } => "io",
        }
    }

    pub(crate) fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Error::Io {
            context: context.into(),
            source,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
