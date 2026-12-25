use std::path::PathBuf;

/// Errors from capture operations.
///
/// Each variant maps to a stable machine-readable code via [`Error::code`], so
/// callers (CLI, daemon, and later MCP) can tell failure kinds apart.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no D-Bus session bus: {0}")]
    NoSessionBus(String),

    #[error("the desktop portal is not available: {0}")]
    PortalUnavailable(String),

    #[error("the portal request was cancelled")]
    PortalCancelled,

    #[error(
        "the portal denied or failed the request; check that a portal backend for your \
         compositor is installed and that access is allowed"
    )]
    PortalDenied,

    #[error("the portal did not answer within {0} s")]
    PortalTimeout(u64),

    #[error("unexpected portal response: {0}")]
    PortalProtocol(String),

    #[error("portal returned a URI that is not a local file: {0}")]
    UnsupportedUri(String),

    #[error("{0}")]
    NoDisplay(String),

    #[error("invalid region: {0}")]
    InvalidRegion(String),

    #[error("invalid config file {}: {message}", .path.display())]
    ConfigInvalid { path: PathBuf, message: String },

    #[error("image processing failed: {0}")]
    Image(String),

    #[error("could not determine an output folder (no picture or home directory)")]
    NoOutputDir,

    #[error("no usable H.264 encoder: {0}")]
    EncoderUnavailable(String),

    #[error("recording failed: {0}")]
    RecordingFailed(String),

    #[error("cannot read the video: {0}")]
    Media(String),

    #[error("invalid timestamp: {0}")]
    InvalidTimestamp(String),

    /// Something Pinakin can't do on this system yet: capture works only on
    /// Linux with Wayland for now (D113).
    #[error("{0} is not supported on {os} yet; Pinakin captures only on Linux with Wayland for now", os = std::env::consts::OS)]
    Unsupported(&'static str),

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
            Error::PortalTimeout(_) => "portal_timeout",
            Error::PortalProtocol(_) => "portal_protocol",
            Error::UnsupportedUri(_) => "unsupported_uri",
            Error::NoDisplay(_) => "no_display",
            Error::InvalidRegion(_) => "invalid_region",
            Error::ConfigInvalid { .. } => "config_invalid",
            Error::Image(_) => "image_error",
            Error::NoOutputDir => "no_output_dir",
            Error::EncoderUnavailable(_) => "encoder_unavailable",
            Error::RecordingFailed(_) => "recording_failed",
            Error::Media(_) => "media_error",
            Error::InvalidTimestamp(_) => "invalid_timestamp",
            Error::Unsupported(_) => "unsupported_platform",
            Error::Io { .. } => "io",
        }
    }

    pub(crate) fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Error::Io { context: context.into(), source }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
