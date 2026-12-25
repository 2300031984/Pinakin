//! The channel between clients and the daemon (D113).
//!
//! On Unix it is a socket, mode 0600 in the private runtime folder. On
//! Windows it is a named pipe whose name comes from the runtime folder. The
//! pipe takes local clients only, and its default permissions let other
//! users open it for reading but not send a request.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod imp {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    use tokio::net::{UnixListener, UnixStream};

    pub type ServerStream = UnixStream;
    pub type ClientStream = UnixStream;

    pub struct Listener {
        inner: UnixListener,
        path: PathBuf,
    }

    /// Binds the socket at `path`. The caller holds the daemon lock, so a
    /// socket file left there is stale, and is replaced.
    pub fn bind(path: &Path) -> Result<Listener, (&'static str, io::Error)> {
        match fs::remove_file(path) {
            Ok(()) => tracing::info!("removed stale socket"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(("removing", e)),
        }
        let inner = UnixListener::bind(path).map_err(|e| ("binding", e))?;
        pinakin_core::private::secure_file(path).map_err(|e| ("securing", e))?;
        Ok(Listener { inner, path: path.to_owned() })
    }

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<ServerStream> {
            self.inner.accept().await.map(|(stream, _)| stream)
        }

        /// Stops listening and removes the socket file.
        pub fn close(self) {
            drop(self.inner);
            let _ = fs::remove_file(&self.path);
        }
    }

    pub async fn connect(path: &Path) -> io::Result<ClientStream> {
        UnixStream::connect(path).await
    }

    pub fn address(runtime_dir: &Path) -> PathBuf {
        runtime_dir.join("daemon.sock")
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};

    pub type ServerStream = NamedPipeServer;
    pub type ClientStream = NamedPipeClient;

    /// Win32 `ERROR_PIPE_BUSY`: every instance of the pipe is taken.
    const ERROR_PIPE_BUSY: i32 = 231;
    /// The daemon opens a new instance right after each client connects, so
    /// a busy pipe frees up quickly.
    const BUSY_WAIT: Duration = Duration::from_secs(2);
    const BUSY_RETRY: Duration = Duration::from_millis(20);

    pub struct Listener {
        name: PathBuf,
        /// The instance the next client connects to.
        next: NamedPipeServer,
    }

    fn instance(name: &Path, first: bool) -> io::Result<NamedPipeServer> {
        ServerOptions::new().first_pipe_instance(first).reject_remote_clients(true).create(name)
    }

    /// Creates the pipe. As the first instance, this fails if any other
    /// process already serves this name.
    pub fn bind(name: &Path) -> Result<Listener, (&'static str, io::Error)> {
        let next = instance(name, true).map_err(|e| ("creating", e))?;
        Ok(Listener { name: name.to_owned(), next })
    }

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<ServerStream> {
            let connected = self.next.connect().await;
            // A fresh instance waits for the next client, whether or not
            // this one connected.
            let fresh = instance(&self.name, false)?;
            let current = std::mem::replace(&mut self.next, fresh);
            connected.map(|()| current)
        }

        /// Stops listening. A pipe goes away with its last instance.
        pub fn close(self) {}
    }

    pub async fn connect(name: &Path) -> io::Result<ClientStream> {
        let deadline = Instant::now() + BUSY_WAIT;
        loop {
            match ClientOptions::new().open(name) {
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline => {
                    tokio::time::sleep(BUSY_RETRY).await;
                }
                other => return other,
            }
        }
    }

    /// `\\.\pipe\pinakin-` and a hash of the runtime folder: pipe names are
    /// global, and the folder is in the user's profile, so each user, and
    /// each test, gets its own pipe.
    pub fn address(runtime_dir: &Path) -> PathBuf {
        PathBuf::from(format!(
            r"\\.\pipe\pinakin-{:016x}",
            super::fnv1a(runtime_dir.as_os_str().as_encoded_bytes())
        ))
    }
}

pub(crate) use imp::{ClientStream, Listener, ServerStream, bind, connect};

/// Where clients reach the daemon of `runtime_dir`.
pub(crate) fn address(runtime_dir: &Path) -> PathBuf {
    imp::address(runtime_dir)
}

/// Whether a failed connect means no daemon is there.
pub(crate) fn is_not_running(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused | io::ErrorKind::NotADirectory
    )
}

/// 64-bit FNV-1a. Unlike std's hasher it is the same in every build, so the
/// CLI and the app, built apart, name the same pipe.
#[cfg_attr(not(windows), allow(dead_code))]
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a_matches_the_reference_values() {
        // From the FNV reference test suite.
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn each_runtime_folder_has_its_own_address() {
        let a = address(Path::new("/run/user/1000/pinakin"));
        let b = address(Path::new("/run/user/1001/pinakin"));
        assert_ne!(a, b);
        assert_eq!(a, address(Path::new("/run/user/1000/pinakin")));
    }

    #[cfg(unix)]
    #[test]
    fn the_unix_address_is_the_socket_in_the_folder() {
        assert_eq!(
            address(Path::new("/run/user/1000/pinakin")),
            PathBuf::from("/run/user/1000/pinakin/daemon.sock")
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_address_is_a_local_pipe() {
        let name = address(Path::new(r"C:\Users\u\AppData\Local\pinakin\run"));
        let name = name.to_str().unwrap();
        assert!(name.starts_with(r"\\.\pipe\pinakin-"), "{name}");
        assert_eq!(name.len(), r"\\.\pipe\pinakin-".len() + 16);
    }
}
