//! Minimal client for `org.freedesktop.portal.Screenshot`.
//!
//! Portal calls are asynchronous: the method returns a request handle, and the
//! result arrives as a `Response` signal on `org.freedesktop.portal.Request` at
//! that handle. We subscribe to the predicted handle path *before* calling, as
//! the portal spec requires, to avoid missing a fast response.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

use futures_util::StreamExt;
use zbus::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use crate::error::{Error, Result};

pub const PORTAL_BUS_NAME: &str = "org.freedesktop.portal.Desktop";
pub const PORTAL_OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";
pub const SCREENSHOT_INTERFACE: &str = "org.freedesktop.portal.Screenshot";
pub const REQUEST_INTERFACE: &str = "org.freedesktop.portal.Request";

/// Portal `Response` codes.
const RESPONSE_SUCCESS: u32 = 0;
const RESPONSE_CANCELLED: u32 = 1;

/// Connects to the user's session bus.
pub async fn session_bus() -> Result<Connection> {
    Connection::session()
        .await
        .map_err(|e| Error::NoSessionBus(e.to_string()))
}

/// Request object path the portal will use for `token` from this connection.
pub fn request_path(unique_name: &str, token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("{PORTAL_OBJECT_PATH}/request/{sender}/{token}")
}

fn new_token() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    format!(
        "pinakin_{}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// Asks the portal for a non-interactive full screenshot and returns the URI
/// of the image file the portal wrote.
pub async fn screenshot_uri(conn: &Connection) -> Result<String> {
    let unique = conn
        .unique_name()
        .ok_or_else(|| Error::PortalProtocol("connection has no unique name".into()))?
        .to_string();
    let token = new_token();
    let expected = request_path(&unique, &token);

    let request = zbus::Proxy::new(conn, PORTAL_BUS_NAME, expected.as_str(), REQUEST_INTERFACE)
        .await
        .map_err(|e| Error::PortalProtocol(e.to_string()))?;
    let mut responses = request
        .receive_signal("Response")
        .await
        .map_err(|e| Error::PortalProtocol(e.to_string()))?;

    let screenshot = zbus::Proxy::new(conn, PORTAL_BUS_NAME, PORTAL_OBJECT_PATH, SCREENSHOT_INTERFACE)
        .await
        .map_err(|e| Error::PortalUnavailable(e.to_string()))?;

    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("interactive", Value::from(false));
    options.insert("modal", Value::from(false));

    tracing::debug!(request = %expected, "calling Screenshot portal");
    let handle: OwnedObjectPath = screenshot
        .call("Screenshot", &("", options))
        .await
        .map_err(|e| Error::PortalUnavailable(e.to_string()))?;

    if handle.as_str() != expected {
        // Portals older than version 0.9 do not honour handle_token.
        return Err(Error::PortalProtocol(format!(
            "portal used request path {} instead of {expected}",
            handle.as_str()
        )));
    }

    let msg = responses
        .next()
        .await
        .ok_or_else(|| Error::PortalProtocol("response stream ended".into()))?;
    let (code, results): (u32, HashMap<String, OwnedValue>) = msg
        .body()
        .deserialize()
        .map_err(|e| Error::PortalProtocol(e.to_string()))?;

    tracing::debug!(code, "portal responded");
    match code {
        RESPONSE_SUCCESS => {}
        RESPONSE_CANCELLED => return Err(Error::PortalCancelled),
        _ => return Err(Error::PortalDenied),
    }

    let uri = results
        .get("uri")
        .ok_or_else(|| Error::PortalProtocol("response has no uri".into()))?;
    <&str>::try_from(uri)
        .map(str::to_owned)
        .map_err(|e| Error::PortalProtocol(format!("uri is not a string: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_path_follows_portal_spec() {
        assert_eq!(
            request_path(":1.42", "pinakin_7_0"),
            "/org/freedesktop/portal/desktop/request/1_42/pinakin_7_0"
        );
    }

    #[test]
    fn tokens_are_unique_and_valid_path_elements() {
        let a = new_token();
        let b = new_token();
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    }
}
