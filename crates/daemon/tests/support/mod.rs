//! Test support: a private D-Bus session bus and a mock Screenshot portal.
//!
//! Shared by the daemon tests and the CLI tests (included there by path).

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use image::{Rgb, RgbImage};
use zbus::message::Header;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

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
        PrivateBus { child, address, _dir: dir }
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
    /// Write a `width`x`height` PNG and answer with code 0 and its URI.
    Success { width: u32, height: u32 },
    /// Answer with the given non-zero response code (1 = cancelled, 2 = other).
    Code(u32),
    /// Never answer.
    Never,
}

/// Pixel at (x, y) of the mock image, so crops can be checked.
pub fn mock_pixel(x: u32, y: u32) -> Rgb<u8> {
    Rgb([(x % 256) as u8, (y % 256) as u8, 7])
}

#[derive(Default)]
pub struct Stats {
    /// (parent_window, interactive option) per call.
    pub calls: Mutex<Vec<(String, Option<bool>)>>,
    in_flight: AtomicUsize,
    /// Most requests the mock was handling at the same moment.
    pub max_in_flight: AtomicUsize,
}

struct MockScreenshot {
    reply: Reply,
    delay: Duration,
    out_dir: PathBuf,
    stats: Arc<Stats>,
    files: AtomicUsize,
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
        self.stats.calls.lock().unwrap().push((parent_window, interactive));
        let now = self.stats.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.stats.max_in_flight.fetch_max(now, Ordering::SeqCst);

        let token = options
            .get("handle_token")
            .and_then(|v| <&str>::try_from(v).ok())
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("handle_token missing".into()))?
            .to_owned();
        let sender = header.sender().unwrap().as_str().to_owned();
        let path = pinakin_core::portal::request_path(&sender, &token);

        let (code, uri) = match self.reply {
            Reply::Never => (None, None),
            Reply::Code(code) => (Some(code), None),
            Reply::Success { width, height } => {
                let n = self.files.fetch_add(1, Ordering::SeqCst);
                let file = self.out_dir.join(format!("Screenshot from mock {n}.png"));
                RgbImage::from_fn(width, height, mock_pixel)
                    .save_with_format(&file, image::ImageFormat::Png)
                    .unwrap();
                // Percent-encode spaces so the client's URI decoding is exercised.
                let uri = format!("file://{}", file.display().to_string().replace(' ', "%20"));
                (Some(0), Some(uri))
            }
        };

        // Answer asynchronously, after the method reply, like a real portal.
        let conn = conn.clone();
        let stats = self.stats.clone();
        let delay = self.delay;
        let signal_path = path.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let Some(code) = code else { return };
            let mut results: HashMap<&str, Value<'_>> = HashMap::new();
            if let Some(uri) = &uri {
                results.insert("uri", Value::from(uri.as_str()));
            }
            stats.in_flight.fetch_sub(1, Ordering::SeqCst);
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

/// A running mock portal, owning `org.freedesktop.portal.Desktop` on a bus.
pub struct MockPortal {
    _conn: zbus::Connection,
    pub stats: Arc<Stats>,
    pub out_dir: PathBuf,
}

impl MockPortal {
    pub async fn start(bus: &PrivateBus, reply: Reply, out_dir: &Path) -> Self {
        Self::start_with_delay(bus, reply, out_dir, Duration::from_millis(20)).await
    }

    /// Like [`MockPortal::start`], answering each request after `delay`.
    pub async fn start_with_delay(
        bus: &PrivateBus,
        reply: Reply,
        out_dir: &Path,
        delay: Duration,
    ) -> Self {
        let stats = Arc::new(Stats::default());
        let conn = zbus::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .name("org.freedesktop.portal.Desktop")
            .unwrap()
            .serve_at(
                "/org/freedesktop/portal/desktop",
                MockScreenshot {
                    reply,
                    delay,
                    out_dir: out_dir.to_owned(),
                    stats: stats.clone(),
                    files: AtomicUsize::new(0),
                },
            )
            .unwrap()
            .build()
            .await
            .unwrap();
        MockPortal { _conn: conn, stats, out_dir: out_dir.to_owned() }
    }

    pub fn calls(&self) -> Vec<(String, Option<bool>)> {
        self.stats.calls.lock().unwrap().clone()
    }

    pub fn max_in_flight(&self) -> usize {
        self.stats.max_in_flight.load(Ordering::SeqCst)
    }
}
