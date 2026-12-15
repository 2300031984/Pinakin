//! Test support: a private D-Bus session bus and a mock Screenshot portal.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use zbus::message::Header;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

pub const TINY_PNG: &[u8] = b"\x89PNG\r\n\x1a\nmock-portal-image";

/// A `dbus-daemon` on a private socket, killed on drop. It has no service
/// directories, so nothing (such as the real portal) is auto-activated.
pub struct PrivateBus {
    child: Child,
    pub address: String,
    _dir: tempfile::TempDir,
}

impl PrivateBus {
    pub fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bus.conf");
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir={}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>"#,
                dir.path().display()
            ),
        )
        .unwrap();

        let mut child = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon must be installed to run integration tests");
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        let address = address.trim().to_owned();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        PrivateBus {
            child,
            address,
            _dir: dir,
        }
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// How the mock portal answers a Screenshot request.
#[derive(Debug, Clone, Copy)]
pub enum Reply {
    /// Write a PNG and answer with response code 0 and its URI.
    Success,
    /// Answer with the given non-zero response code (1 = cancelled, 2 = other).
    Code(u32),
}

/// Calls the mock received: (parent_window, interactive option).
pub type Calls = Arc<Mutex<Vec<(String, Option<bool>)>>>;

struct MockScreenshot {
    reply: Reply,
    out_dir: PathBuf,
    calls: Calls,
}

#[zbus::interface(name = "org.freedesktop.portal.Screenshot")]
impl MockScreenshot {
    async fn screenshot(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        parent_window: String,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let interactive = options.get("interactive").and_then(|v| bool::try_from(v).ok());
        self.calls.lock().unwrap().push((parent_window, interactive));

        let token = options
            .get("handle_token")
            .and_then(|v| <&str>::try_from(v).ok())
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("handle_token missing".into()))?
            .to_owned();
        let sender = header.sender().unwrap().as_str().to_owned();
        let path = pinakin_core::portal::request_path(&sender, &token);

        let (code, uri) = match self.reply {
            Reply::Success => {
                let file = self.out_dir.join("Screenshot from mock.png");
                std::fs::write(&file, TINY_PNG).unwrap();
                let uri = url_from_path(&file);
                (0, Some(uri))
            }
            Reply::Code(code) => (code, None),
        };

        // Answer asynchronously, after the method reply, like a real portal.
        let conn = conn.clone();
        let signal_path = path.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let mut results: HashMap<&str, Value<'_>> = HashMap::new();
            if let Some(uri) = &uri {
                results.insert("uri", Value::from(uri.as_str()));
            }
            conn.emit_signal(
                None::<&str>,
                signal_path.as_str(),
                "org.freedesktop.portal.Request",
                "Response",
                &(code, results),
            )
            .await
            .unwrap();
        });

        Ok(OwnedObjectPath::try_from(path).unwrap())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }
}

fn url_from_path(path: &Path) -> String {
    // Percent-encode spaces so the client's URI decoding is exercised.
    format!("file://{}", path.display().to_string().replace(' ', "%20"))
}

/// A running mock portal, owning `org.freedesktop.portal.Desktop` on `bus`.
pub struct MockPortal {
    _conn: zbus::Connection,
    pub calls: Calls,
    pub out_dir: PathBuf,
}

impl MockPortal {
    pub async fn start(bus: &PrivateBus, reply: Reply, out_dir: &Path) -> Self {
        let calls = Calls::default();
        let conn = zbus::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .name("org.freedesktop.portal.Desktop")
            .unwrap()
            .serve_at(
                "/org/freedesktop/portal/desktop",
                MockScreenshot {
                    reply,
                    out_dir: out_dir.to_owned(),
                    calls: calls.clone(),
                },
            )
            .unwrap()
            .build()
            .await
            .unwrap();
        MockPortal {
            _conn: conn,
            calls,
            out_dir: out_dir.to_owned(),
        }
    }
}
