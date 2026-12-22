//! Errors the UI shows: a stable code and a sentence for people.

use std::fmt::Display;
use std::io;

use pinakin_daemon::client::ClientError;
use pinakin_daemon::protocol::ErrorReply;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct UiError {
    pub code: String,
    pub message: String,
}

pub type Result<T> = std::result::Result<T, UiError>;

impl UiError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        UiError { code: code.into(), message: message.into() }
    }

    /// A value the user typed that can't be used.
    pub fn invalid(message: impl Into<String>) -> Self {
        UiError::new("invalid_value", message)
    }

    pub fn io(what: impl Display, e: io::Error) -> Self {
        UiError::new("io", format!("{what}: {e}"))
    }
}

impl From<ErrorReply> for UiError {
    fn from(e: ErrorReply) -> Self {
        UiError::new(e.code, e.message)
    }
}

impl From<ClientError> for UiError {
    fn from(e: ClientError) -> Self {
        UiError::new(e.code(), e.to_string())
    }
}

impl From<pinakin_core::Error> for UiError {
    fn from(e: pinakin_core::Error) -> Self {
        UiError::new(e.code(), e.to_string())
    }
}
