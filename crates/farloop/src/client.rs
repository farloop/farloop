//! Talking to the daemon from a command. Plain blocking I/O: a command asks one thing
//! and reads the answer.

use std::io::{self, BufRead, BufReader, Write};
use std::time::{Duration, Instant};

use crate::ipc::{Event, Request};
use crate::local;
use crate::paths::Paths;
use crate::platform::start_daemon;

/// One end of a connection to the daemon: a Unix socket, or a named pipe on Windows.
pub use crate::local::ClientStream as Stream;

pub struct Connection {
    reader: BufReader<Stream>,
    writer: Stream,
}

impl Connection {
    pub fn connect(paths: &Paths) -> io::Result<Self> {
        Self::over(local::connect(paths)?)
    }

    /// Connects, waiting no longer than `patience` for a daemon that is busy. For a caller
    /// that must not be held up, such as a link handler.
    pub fn connect_within(paths: &Paths, patience: Duration) -> io::Result<Self> {
        Self::over(local::connect_within(paths, patience)?)
    }

    fn over(stream: Stream) -> io::Result<Self> {
        Ok(Self { reader: BufReader::new(stream.try_clone()?), writer: stream })
    }

    /// Connects, starting the daemon first when it is not running.
    pub fn connect_or_start(paths: &Paths) -> io::Result<Self> {
        if let Ok(connection) = Self::connect(paths) {
            return Ok(connection);
        }
        start_daemon()?;
        // Windows takes longer to start a program, the first time above all.
        let deadline = Instant::now() + Duration::from_secs(if cfg!(windows) { 10 } else { 3 });
        loop {
            match Self::connect(paths) {
                Ok(connection) => return Ok(connection),
                Err(error) if Instant::now() >= deadline => return Err(error),
                Err(_) => std::thread::sleep(Duration::from_millis(40)),
            }
        }
    }

    pub fn send(&mut self, request: &Request) -> io::Result<()> {
        let mut line = serde_json::to_string(request).map_err(io::Error::other)?;
        line.push('\n');
        self.writer.write_all(line.as_bytes())
    }

    /// The next event, or `None` when the daemon closed the connection.
    pub fn next_event(&mut self) -> io::Result<Option<Event>> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        serde_json::from_str(&line).map(Some).map_err(io::Error::other)
    }

    /// Sends one request and reads one answer.
    pub fn ask(&mut self, request: &Request) -> io::Result<Event> {
        self.send(request)?;
        self.next_event()?.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "the daemon closed the connection"))
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.writer.set_read_timeout(timeout)
    }

    /// A second handle on the same connection, for reading on another thread.
    pub fn split(self) -> (BufReader<Stream>, Stream) {
        (self.reader, self.writer)
    }
}
