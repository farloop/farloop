//! The link to the farloop daemon, and keeping the daemon that ships with the app running.
//!
//! The daemon does the work; this app is a thin client, as the Mac's menu bar app is.
//! What travels over the socket is `farloop::ipc`, reached through `farloop::client`.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use farloop::client::Connection;
use farloop::ipc::{Event, Remote, Request};
use farloop::paths::Paths;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// How long a blocked read waits before it looks at whether it was cancelled.
const POLL: Duration = Duration::from_millis(200);

/// One connection to the daemon. Nothing here names the kind of socket: that is
/// `farloop::client`'s business.
pub struct Link {
    reader: Box<dyn BufRead + Send>,
    writer: Box<dyn Write + Send>,
    /// Bytes of a line that has not ended yet.
    partial: Vec<u8>,
}

impl Link {
    pub fn open() -> io::Result<Self> {
        let connection = Connection::connect(&Paths::for_user()?)?;
        // Reads come back often, so that a wait can be given up from outside.
        connection.set_read_timeout(Some(POLL))?;
        let (reader, writer) = connection.split();
        Ok(Self { reader: Box::new(reader), writer: Box::new(writer), partial: Vec::new() })
    }

    pub fn send<T: Serialize>(&mut self, request: &T) -> io::Result<()> {
        let mut line = serde_json::to_string(request).map_err(io::Error::other)?;
        line.push('\n');
        self.writer.write_all(line.as_bytes())?;
        self.writer.flush()
    }

    /// The next line. `Ok(None)` when the daemon closed the connection, an error when
    /// nothing came within `patience` or `cancelled` was set meanwhile.
    pub fn next_line(&mut self, patience: Duration, cancelled: &AtomicBool) -> io::Result<Option<Vec<u8>>> {
        let deadline = Instant::now() + patience;
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "given up"));
            }
            match self.reader.read_until(b'\n', &mut self.partial) {
                Ok(0) => return Ok(None),
                Ok(_) if self.partial.ends_with(b"\n") => return Ok(Some(std::mem::take(&mut self.partial))),
                Ok(_) => {}
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
                Err(error) => return Err(error),
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the daemon did not answer in time"));
            }
        }
    }

    pub fn next<T: DeserializeOwned>(&mut self, patience: Duration, cancelled: &AtomicBool) -> io::Result<Option<T>> {
        match self.next_line(patience, cancelled)? {
            Some(line) => serde_json::from_slice(&line).map(Some).map_err(io::Error::other),
            None => Ok(None),
        }
    }
}

/// Sends one request and reads one answer.
pub fn ask(request: &Request, patience: Duration) -> io::Result<Event> {
    let mut link = Link::open()?;
    link.send(request)?;
    link.next(patience, &AtomicBool::new(false))?.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "the daemon closed the connection"))
}

/// What the daemon says about itself, with the remote machines beside it.
pub struct Status {
    pub event: Event,
    pub remotes: Vec<Remote>,
}

/// Asks how things stand. `None` when no daemon answers.
pub fn status(patience: Duration) -> Option<Status> {
    let mut link = Link::open().ok()?;
    link.send(&Request::Status).ok()?;
    let line = link.next_line(patience, &AtomicBool::new(false)).ok()??;
    let event: Event = serde_json::from_slice(&line).ok()?;
    let Event::Status { remotes, .. } = &event else { return None };
    let remotes = remotes.clone();
    Some(Status { event, remotes })
}

/// Where the `farloop` command that ships with the app is: beside this program. While
/// developing, `FARLOOP_CLI` names another one.
pub fn command_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("FARLOOP_CLI").map(PathBuf::from) {
        return Some(path);
    }
    let name = if cfg!(windows) { "farloop.exe" } else { "farloop" };
    let beside = std::env::current_exe().ok()?.parent()?.join(name);
    if beside.is_file() {
        return Some(beside);
    }
    crate::command_line::on_path()
}

/// A command with no window of its own: on Windows a console program would otherwise
/// flash one.
pub fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Keeps the daemon that ships with the app running while the app runs.
#[derive(Default)]
pub struct Keeper {
    child: Mutex<Option<Child>>,
    stopping: AtomicBool,
}

impl Keeper {
    /// Starts the daemon unless one already answers, whoever started it. The daemon
    /// follows this app's lifetime, even if the app is killed.
    pub fn ensure_running(self: &Arc<Self>) {
        if self.stopping.load(Ordering::Relaxed) || status(Duration::from_millis(300)).is_some() {
            return;
        }
        let mut child = self.child.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(running) = child.as_mut()
            && matches!(running.try_wait(), Ok(None))
        {
            return;
        }
        if started_by_systemd() {
            // A user unit runs it, or is about to: that one is left alone.
            return;
        }
        let Some(program) = command_path() else {
            return eprintln!("farloop-app: the farloop command was not found beside the app");
        };
        match quiet(&program).args(["daemon", "--exit-with-parent"]).spawn() {
            Ok(started) => *child = Some(started),
            Err(error) => eprintln!("farloop-app: could not start {}: {error}", program.display()),
        }
    }

    /// Looks after the daemon for as long as the app runs: if it goes away, it is
    /// started again a moment later.
    pub fn watch(self: &Arc<Self>) {
        let keeper = Arc::clone(self);
        std::thread::spawn(move || {
            loop {
                keeper.ensure_running();
                std::thread::sleep(Duration::from_secs(3));
                if keeper.stopping.load(Ordering::Relaxed) {
                    return;
                }
            }
        });
    }

    /// Stops the daemon this app started. One started from a terminal or by systemd is
    /// left alone.
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        let Some(mut child) = self.child.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() else { return };
        if matches!(child.try_wait(), Ok(None)) {
            // Asked first, so that it removes its socket; then made to.
            let asked = ask_to_end(&child);
            let deadline = Instant::now() + Duration::from_millis(if asked { 1500 } else { 0 });
            while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
        }
        let _ = child.wait();
    }
}

/// Asks the daemon this app started to end by itself.
#[cfg(unix)]
fn ask_to_end(child: &Child) -> bool {
    // The signal goes to that one process, whichever daemon holds the socket.
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) == 0 }
}

/// Asks the daemon this app started to end by itself.
#[cfg(not(unix))]
fn ask_to_end(_child: &Child) -> bool {
    ask(&Request::Stop, Duration::from_millis(500)).is_ok()
}

/// Whether a systemd user unit runs the daemon, or is starting it.
fn started_by_systemd() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let Ok(output) = Command::new("systemctl").args(["--user", "is-active", "farloop.service"]).stdin(Stdio::null()).stderr(Stdio::null()).output()
    else {
        return false;
    };
    matches!(String::from_utf8_lossy(&output.stdout).trim(), "active" | "activating")
}
