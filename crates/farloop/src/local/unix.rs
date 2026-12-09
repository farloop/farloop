//! macOS and Linux: a Unix socket in Farloop's own directory.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use crate::paths::Paths;

/// One accepted connection, as the daemon holds it.
pub type Stream = tokio::net::UnixStream;
pub type OwnedReadHalf = tokio::net::unix::OwnedReadHalf;
pub type OwnedWriteHalf = tokio::net::unix::OwnedWriteHalf;

/// A command's end of a connection: plain blocking reads and writes.
pub type ClientStream = std::os::unix::net::UnixStream;
/// The same for code that runs on Tokio.
pub type AsyncClient = tokio::net::UnixStream;

pub struct Listener(tokio::net::UnixListener);

impl Listener {
    /// Takes the socket. Fails with `AddrInUse` when another daemon already answers on it.
    pub async fn bind(paths: &Paths) -> io::Result<Self> {
        if paths.socket.exists() {
            if tokio::net::UnixStream::connect(&paths.socket).await.is_ok() {
                return Err(io::Error::new(io::ErrorKind::AddrInUse, "the Farloop daemon is already running"));
            }
            std::fs::remove_file(&paths.socket)?;
        }
        let socket = tokio::net::UnixListener::bind(&paths.socket)?;
        std::fs::set_permissions(&paths.socket, std::fs::Permissions::from_mode(0o600))?;
        Ok(Self(socket))
    }

    pub async fn accept(&mut self) -> io::Result<Stream> {
        self.0.accept().await.map(|(stream, _)| stream)
    }

    /// Removes what `bind` left on disk.
    pub fn forget(paths: &Paths) {
        let _ = std::fs::remove_file(&paths.socket);
    }
}

pub fn split(stream: Stream) -> (OwnedReadHalf, OwnedWriteHalf) {
    stream.into_split()
}

/// Only the user the daemon runs as may talk to it. The directory's permissions already
/// ensure that; this checks it again on the connection itself.
pub fn same_user(stream: &Stream) -> bool {
    stream.peer_cred().is_ok_and(|peer| peer.uid() == unsafe { libc::geteuid() })
}

pub fn connect(paths: &Paths) -> io::Result<ClientStream> {
    ClientStream::connect(&paths.socket)
}

/// Connects, giving up after `patience` where the system can keep a caller waiting. A
/// Unix socket answers at once or not at all, so there is nothing to wait for here.
pub fn connect_within(paths: &Paths, _patience: Duration) -> io::Result<ClientStream> {
    connect(paths)
}

pub async fn connect_async(paths: &Paths) -> io::Result<AsyncClient> {
    AsyncClient::connect(&paths.socket).await
}

/// True while a daemon holds this directory's socket.
pub fn is_bound(paths: &Paths) -> bool {
    paths.socket.exists()
}
