//! The desktop session that captures go through (D113).
//!
//! On Linux this is the D-Bus session bus, where the desktop portal and the
//! notification server live. Other systems have no capture backend yet, so
//! [`Desktop::connect`] fails there with [`Error::Unsupported`], and every
//! capture fails with it too.

use crate::error::{Error, Result};

/// A connection to the user's desktop session.
#[derive(Debug, Clone)]
pub struct Desktop {
    #[cfg(target_os = "linux")]
    bus: zbus::Connection,
}

impl Desktop {
    /// Connects to the session. On Linux that is the session bus, or the bus
    /// at `address` when one is given (tests run a private one).
    pub async fn connect(address: Option<&str>) -> Result<Desktop> {
        #[cfg(target_os = "linux")]
        {
            let conn = match address {
                None => zbus::Connection::session().await,
                Some(addr) => match zbus::connection::Builder::address(addr) {
                    Ok(builder) => builder.build().await,
                    Err(e) => Err(e),
                },
            };
            conn.map(|bus| Desktop { bus }).map_err(|e| Error::NoSessionBus(e.to_string()))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = address;
            Err(Error::Unsupported("capturing the screen"))
        }
    }

    /// The session bus.
    #[cfg(target_os = "linux")]
    pub fn bus(&self) -> &zbus::Connection {
        &self.bus
    }
}
