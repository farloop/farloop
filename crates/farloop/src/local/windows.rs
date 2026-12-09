//! Windows: a named pipe that admits one account.
//!
//! What keeps others out, in the order a connection meets it:
//!
//! 1. The pipe's access rule names the daemon's account and nobody else (`sddl::pipe`).
//!    Windows refuses everyone else before the daemon hears of them.
//! 2. Connections from other computers are refused by the pipe itself.
//! 3. The daemon makes the first instance of the pipe with "first instance only", so it
//!    never joins a pipe that someone else made under its name.
//! 4. The daemon asks Windows who is at the other end of each connection, and answers
//!    only its own account. This is the same check the Unix socket gets.
//! 5. A client checks that the pipe is owned by its own account before it sends a
//!    request. Pipe names are open to all, so another account could make a pipe with
//!    this name while the daemon is not running; it cannot make one with this owner.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::mem::zeroed;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::pin::Pin;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};
use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_CANNOT_IMPERSONATE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY,
    ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};

use crate::paths::Paths;
use crate::win::security::{self, Descriptor};
use crate::win::{os_error, wide};

pub type OwnedReadHalf = tokio::io::ReadHalf<Stream>;
pub type OwnedWriteHalf = tokio::io::WriteHalf<Stream>;
/// A client's end for code that runs on Tokio.
pub type AsyncClient = NamedPipeClient;

const TAKEN: &str = "the name of the daemon's pipe is held by a program of another user";

// MARK: The daemon's end

pub struct Listener {
    name: OsString,
    rule: Descriptor,
    /// The instance of the pipe the next client connects to. There is always one, so a
    /// client never finds the name gone while the daemon runs.
    waiting: NamedPipeServer,
}

/// Makes one instance of the pipe, with the rule that admits this account alone.
fn instance(name: &OsString, rule: &Descriptor, first: bool) -> io::Result<NamedPipeServer> {
    let mut attributes = rule.attributes();
    // SAFETY: `attributes` is a valid SECURITY_ATTRIBUTES, and the rule it points at
    // outlives the call.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(name, (&raw mut attributes).cast())
    }
}

impl Listener {
    /// Takes the pipe's name. Fails with `AddrInUse` when another daemon already answers
    /// on it, and with `PermissionDenied` when someone else holds the name.
    pub async fn bind(paths: &Paths) -> io::Result<Self> {
        let rule = Descriptor::for_pipe()?;
        let name = paths.socket.clone().into_os_string();
        match instance(&name, &rule, true) {
            Ok(waiting) => Ok(Self { name, rule, waiting }),
            // Windows refuses a "first instance" when the name is already in use. A
            // client's own check tells whose pipe it is.
            Err(refused) if refused.kind() == io::ErrorKind::PermissionDenied => match connect_within(paths, Duration::from_millis(200)) {
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Err(io::Error::new(io::ErrorKind::PermissionDenied, TAKEN)),
                _ => Err(io::Error::new(io::ErrorKind::AddrInUse, "the Farloop daemon is already running")),
            },
            Err(error) => Err(error),
        }
    }

    pub async fn accept(&mut self) -> io::Result<Stream> {
        // The next instance is made before this one is handed on.
        let next = match self.waiting.connect().await {
            Ok(()) => instance(&self.name, &self.rule, false),
            Err(error) => Err(error),
        };
        match next {
            Ok(next) => Ok(Stream { pipe: std::mem::replace(&mut self.waiting, next), unproven: AtomicBool::new(false) }),
            Err(error) => {
                // This instance goes back to waiting for a client, and a caller that asks
                // again at once is not sent spinning.
                let _ = self.waiting.disconnect();
                tokio::time::sleep(Duration::from_millis(50)).await;
                Err(error)
            }
        }
    }

    /// A pipe leaves nothing behind: it is gone when the daemon is.
    pub fn forget(_paths: &Paths) {}
}

/// One accepted connection, as the daemon holds it.
pub struct Stream {
    pipe: NamedPipeServer,
    /// Set when Windows could not yet say who the client is. See `same_user`.
    unproven: AtomicBool,
}

pub fn split(stream: Stream) -> (OwnedReadHalf, OwnedWriteHalf) {
    tokio::io::split(stream)
}

/// Only the account the daemon runs as may talk to it. The pipe's access rule already
/// ensures that; this checks it again on the connection itself.
///
/// Farloop's own clients are identified the moment they connect. A client written
/// otherwise may be identified only by what it writes. For such a client this returns
/// true, and the check is made on its first bytes instead: they are handed to the daemon
/// only if they come from the same account, and wiped otherwise.
pub fn same_user(stream: &Stream) -> bool {
    match security::pipe_client_is_me(&stream.pipe) {
        Ok(same) => same,
        Err(error) if error.raw_os_error() == Some(ERROR_CANNOT_IMPERSONATE as i32) => {
            stream.unproven.store(true, Ordering::Relaxed);
            true
        }
        Err(_) => false,
    }
}

impl AsyncRead for Stream {
    fn poll_read(self: Pin<&mut Self>, context: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buffer.filled().len();
        ready!(Pin::new(&mut this.pipe).poll_read(context, buffer))?;
        if buffer.filled().len() > before && this.unproven.load(Ordering::Relaxed) {
            if !matches!(security::pipe_client_is_me(&this.pipe), Ok(true)) {
                buffer.filled_mut()[before..].fill(0);
                buffer.set_filled(before);
                return Poll::Ready(Err(io::Error::new(io::ErrorKind::PermissionDenied, "the program at the other end runs as another user")));
            }
            this.unproven.store(false, Ordering::Relaxed);
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Stream {
    fn poll_write(self: Pin<&mut Self>, context: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().pipe).poll_write(context, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().pipe).poll_flush(context)
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().pipe).poll_shutdown(context)
    }
}

// MARK: A command's end

/// A command's end of a connection: plain blocking reads and writes.
///
/// The pipe is opened for overlapped use even though every call here waits for its
/// result. On a pipe opened the plain way, Windows runs one operation at a time, so a
/// thread waiting to read would hold up another thread's write on the same connection.
/// `farloop run` does exactly that: it waits for the phone's answer on one thread and
/// reports the command's end from another.
pub struct ClientStream {
    pipe: OwnedHandle,
    /// Signalled when a read or a write started through this value is done.
    done: OwnedHandle,
    /// The longest a read waits, in milliseconds. Every clone shares it, as with a socket.
    read_timeout: Arc<AtomicU32>,
}

/// An event for one end's reads and writes: reset by hand, not signalled, with no name.
fn event() -> io::Result<OwnedHandle> {
    // SAFETY: all four arguments are plain values.
    let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle is valid and nothing else owns it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

impl ClientStream {
    /// A second handle on the same connection, for another thread.
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { pipe: self.pipe.try_clone()?, done: event()?, read_timeout: self.read_timeout.clone() })
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        let millis = match timeout {
            None => INFINITE,
            Some(timeout) if timeout.is_zero() => return Err(io::Error::new(io::ErrorKind::InvalidInput, "a timeout cannot be zero")),
            Some(timeout) => timeout.as_millis().clamp(1, u128::from(INFINITE - 1)) as u32,
        };
        self.read_timeout.store(millis, Ordering::Relaxed);
        Ok(())
    }

    /// Runs one read or write to its end and returns how many bytes it moved. `start`
    /// begins it. Past `wait` milliseconds it is called off.
    fn transfer(&mut self, wait: u32, start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32) -> io::Result<usize> {
        let pipe = self.pipe.as_raw_handle();
        // SAFETY: an all-zero OVERLAPPED is what Windows asks for before a new operation.
        let mut overlapped: OVERLAPPED = unsafe { zeroed() };
        overlapped.hEvent = self.done.as_raw_handle();
        // SAFETY: `overlapped`, and the buffer `start` hands over, stay where they are
        // until `GetOverlappedResult` has said the operation is over. Windows may write to
        // both until then, which is why a call that timed out is cancelled and then still
        // waited for.
        unsafe {
            if start(pipe, &mut overlapped) == 0 {
                let error = GetLastError();
                if error != ERROR_IO_PENDING {
                    return Err(os_error(error));
                }
                if WaitForSingleObject(overlapped.hEvent, wait) != WAIT_OBJECT_0 {
                    CancelIoEx(pipe, &overlapped);
                }
            }
            let mut moved = 0u32;
            if GetOverlappedResult(pipe, &overlapped, &mut moved, 1) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(moved as usize)
        }
    }
}

impl Read for ClientStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let wait = self.read_timeout.load(Ordering::Relaxed);
        let (pointer, length) = (buffer.as_mut_ptr(), buffer.len().min(u32::MAX as usize) as u32);
        // SAFETY: `pointer` is writable for `length` bytes for as long as `transfer` runs.
        let read = self.transfer(wait, |pipe, overlapped| unsafe { ReadFile(pipe, pointer, length, null_mut(), overlapped) });
        match read {
            Err(error) => match error.raw_os_error().map(|code| code as u32) {
                // The daemon closed its end: that is the end of the answers.
                Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED) => Ok(0),
                Some(ERROR_OPERATION_ABORTED) => Err(io::Error::new(io::ErrorKind::TimedOut, "the daemon did not answer in time")),
                _ => Err(error),
            },
            read => read,
        }
    }
}

impl Write for ClientStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let (pointer, length) = (bytes.as_ptr(), bytes.len().min(u32::MAX as usize) as u32);
        // SAFETY: `pointer` is readable for `length` bytes for as long as `transfer` runs.
        self.transfer(INFINITE, |pipe, overlapped| unsafe { WriteFile(pipe, pointer, length, null_mut(), overlapped) })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn connect(paths: &Paths) -> io::Result<ClientStream> {
    connect_within(paths, Duration::from_secs(1))
}

/// Connects. `patience` is how long to wait when the daemon is there but has no free
/// instance of the pipe for a moment. With no daemon this fails at once.
pub fn connect_within(paths: &Paths, patience: Duration) -> io::Result<ClientStream> {
    let name = wide(&paths.socket)?;
    let deadline = Instant::now() + patience;
    // The daemon may learn who this is, and may not act as this program: identification only.
    let flags = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
    let pipe = loop {
        // SAFETY: `name` is zero-ended, and the other arguments are plain values.
        let handle = unsafe { CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null(), OPEN_EXISTING, flags, null_mut()) };
        if handle != INVALID_HANDLE_VALUE {
            // SAFETY: the handle is valid and nothing else owns it.
            break unsafe { OwnedHandle::from_raw_handle(handle) };
        }
        let error = io::Error::last_os_error();
        let left = deadline.saturating_duration_since(Instant::now());
        if error.raw_os_error() != Some(ERROR_PIPE_BUSY as i32) || left.is_zero() {
            return Err(error);
        }
        // SAFETY: `name` is zero-ended.
        unsafe { WaitNamedPipeW(name.as_ptr(), left.as_millis().clamp(1, 50) as u32) };
    };
    if !security::pipe_is_mine(&pipe)? {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, TAKEN));
    }
    Ok(ClientStream { pipe, done: event()?, read_timeout: Arc::new(AtomicU32::new(INFINITE)) })
}

pub async fn connect_async(paths: &Paths) -> io::Result<AsyncClient> {
    let deadline = Instant::now() + Duration::from_secs(1);
    let pipe = loop {
        // Tokio's client asks to be identified and nothing more, like the one above.
        match ClientOptions::new().open(&paths.socket) {
            Ok(pipe) => break pipe,
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Err(error) => return Err(error),
        }
    };
    if !security::pipe_is_mine(&pipe)? {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, TAKEN));
    }
    Ok(pipe)
}

/// True while some program holds this directory's pipe name. Asking does not connect.
pub fn is_bound(paths: &Paths) -> bool {
    let Ok(name) = wide(&paths.socket) else { return false };
    // SAFETY: `name` is zero-ended. With no pipe of that name the call fails at once.
    unsafe { WaitNamedPipeW(name.as_ptr(), 1) != 0 || GetLastError() != ERROR_FILE_NOT_FOUND }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};

    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    use tokio::time::timeout;

    use super::*;

    /// A Farloop directory of this test's own, and so a pipe name of its own.
    fn scratch() -> Paths {
        let mut bytes = [0u8; 6];
        getrandom::fill(&mut bytes).unwrap();
        let name: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        Paths::in_directory(std::env::temp_dir().join(format!("fl-pipe-{name}"))).unwrap()
    }

    /// Accepts until a client of this account is there, as the daemon does.
    async fn next_client(listener: &mut Listener) -> Stream {
        loop {
            let stream = timeout(Duration::from_secs(5), listener.accept()).await.expect("a client within five seconds").unwrap();
            if same_user(&stream) {
                return stream;
            }
        }
    }

    #[tokio::test]
    async fn the_daemon_holds_the_name_alone_and_leaves_nothing_behind() {
        let paths = scratch();
        assert!(paths.socket.to_string_lossy().starts_with(r"\\.\pipe\farloop-S-1-"), "{}", paths.socket.display());
        assert!(!is_bound(&paths));
        assert_eq!(connect(&paths).err().map(|error| error.kind()), Some(io::ErrorKind::NotFound), "no daemon, and no wait");

        let listener = Listener::bind(&paths).await.unwrap();
        assert!(is_bound(&paths));
        // A second daemon does not take over, and does not join in.
        assert_eq!(Listener::bind(&paths).await.err().map(|error| error.kind()), Some(io::ErrorKind::AddrInUse));

        drop(listener);
        assert!(!is_bound(&paths));
        let _again = Listener::bind(&paths).await.expect("the name is free once the daemon is gone");
        let _ = std::fs::remove_dir_all(&paths.directory);
    }

    #[tokio::test]
    async fn a_client_of_the_same_account_is_let_in_and_lines_go_both_ways() {
        let paths = scratch();
        let mut listener = Listener::bind(&paths).await.unwrap();
        let client = tokio::task::spawn_blocking({
            let paths = paths.clone();
            move || {
                let mut writer = connect(&paths).unwrap();
                let mut reader = BufReader::new(writer.try_clone().unwrap());
                writer.write_all(b"hello\n").unwrap();
                let (mut answer, mut after) = (String::new(), String::new());
                reader.read_line(&mut answer).unwrap();
                // The daemon closing its end is the end of the answers, not an error.
                let end = reader.read_line(&mut after).unwrap();
                (answer, end)
            }
        });
        let stream = next_client(&mut listener).await;
        let (reader, mut writer) = split(stream);
        let mut lines = tokio::io::BufReader::new(reader).lines();
        assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("hello"));
        writer.write_all(b"world\n").await.unwrap();
        drop((lines, writer));
        assert_eq!(client.await.unwrap(), ("world\n".to_owned(), 0));
        let _ = std::fs::remove_dir_all(&paths.directory);
    }

    #[tokio::test]
    async fn several_clients_are_served_one_after_another_and_at_once() {
        let paths = scratch();
        let mut listener = Listener::bind(&paths).await.unwrap();
        let clients: Vec<_> = (0..8)
            .map(|number| {
                let paths = paths.clone();
                tokio::task::spawn_blocking(move || {
                    let mut writer = connect(&paths).expect("a busy pipe is waited for");
                    let mut reader = BufReader::new(writer.try_clone().unwrap());
                    writer.write_all(format!("{number}\n").as_bytes()).unwrap();
                    let mut answer = String::new();
                    reader.read_line(&mut answer).unwrap();
                    answer
                })
            })
            .collect();
        for _ in 0..8 {
            let stream = next_client(&mut listener).await;
            tokio::spawn(async move {
                let (reader, mut writer) = split(stream);
                let mut lines = tokio::io::BufReader::new(reader).lines();
                let number = lines.next_line().await.unwrap().unwrap();
                writer.write_all(format!("you are {number}\n").as_bytes()).await.unwrap();
            });
        }
        for (number, client) in clients.into_iter().enumerate() {
            assert_eq!(client.await.unwrap(), format!("you are {number}\n"));
        }
        let _ = std::fs::remove_dir_all(&paths.directory);
    }

    #[tokio::test]
    async fn a_read_gives_up_after_its_timeout_and_the_connection_still_works() {
        let paths = scratch();
        let mut listener = Listener::bind(&paths).await.unwrap();
        let client = tokio::task::spawn_blocking({
            let paths = paths.clone();
            move || {
                let mut writer = connect(&paths).unwrap();
                let mut reader = BufReader::new(writer.try_clone().unwrap());
                // Set on one handle, it holds for the other: they are one connection.
                writer.set_read_timeout(Some(Duration::from_millis(150))).unwrap();
                assert!(writer.set_read_timeout(Some(Duration::ZERO)).is_err());
                let asked = Instant::now();
                let mut line = String::new();
                let gave_up = reader.read_line(&mut line).map_err(|error| error.kind());
                let waited = asked.elapsed();
                writer.set_read_timeout(None).unwrap();
                writer.write_all(b"still here\n").unwrap();
                reader.read_line(&mut line).unwrap();
                (gave_up, waited, line)
            }
        });
        let stream = next_client(&mut listener).await;
        let (reader, mut writer) = split(stream);
        let mut lines = tokio::io::BufReader::new(reader).lines();
        // Nothing is sent until the client has given up once and written.
        assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("still here"));
        writer.write_all(b"late\n").await.unwrap();
        let (gave_up, waited, line) = client.await.unwrap();
        assert_eq!(gave_up, Err(io::ErrorKind::TimedOut));
        assert!(waited >= Duration::from_millis(100) && waited < Duration::from_secs(3), "{waited:?}");
        assert_eq!(line, "late\n");
        let _ = std::fs::remove_dir_all(&paths.directory);
    }

    #[tokio::test]
    async fn a_thread_waiting_to_read_does_not_hold_up_another_ones_write() {
        let paths = scratch();
        let mut listener = Listener::bind(&paths).await.unwrap();
        let client = tokio::task::spawn_blocking({
            let paths = paths.clone();
            move || {
                let mut writer = connect(&paths).unwrap();
                let mut reader = BufReader::new(writer.try_clone().unwrap());
                // As `farloop run` does: one thread waits for an answer that may never come…
                let waiting = std::thread::spawn(move || {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    line
                });
                std::thread::sleep(Duration::from_millis(200));
                assert!(!waiting.is_finished());
                // …while another reports on the same connection.
                writer.write_all(b"ended\n").unwrap();
                waiting.join().unwrap()
            }
        });
        let stream = next_client(&mut listener).await;
        let (reader, mut writer) = split(stream);
        let mut lines = tokio::io::BufReader::new(reader).lines();
        let heard = timeout(Duration::from_secs(5), lines.next_line()).await.expect("the write got through while the read was waiting");
        assert_eq!(heard.unwrap().as_deref(), Some("ended"));
        writer.write_all(b"bye\n").await.unwrap();
        assert_eq!(client.await.unwrap(), "bye\n");
        let _ = std::fs::remove_dir_all(&paths.directory);
    }

    #[tokio::test]
    async fn a_client_written_another_way_is_still_checked_before_it_is_heard() {
        use std::io::Read;

        let paths = scratch();
        let mut listener = Listener::bind(&paths).await.unwrap();
        // Opened as a plain file, without saying how the daemon may identify it. Windows
        // then identifies it either at once or by what it writes; both must end in the
        // daemon knowing it is this account before it reads a word.
        let client = tokio::task::spawn_blocking({
            let name = paths.socket.clone();
            move || {
                let mut pipe = std::fs::OpenOptions::new().read(true).write(true).open(name).unwrap();
                pipe.write_all(b"plain\n").unwrap();
                let mut answer = [0u8; 3];
                pipe.read_exact(&mut answer).unwrap();
                answer
            }
        });
        let stream = next_client(&mut listener).await;
        let (reader, mut writer) = split(stream);
        let mut lines = tokio::io::BufReader::new(reader).lines();
        assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("plain"));
        writer.write_all(b"ok\n").await.unwrap();
        assert_eq!(&client.await.unwrap(), b"ok\n");
        let _ = std::fs::remove_dir_all(&paths.directory);
    }

    #[tokio::test]
    async fn the_pipe_names_this_account_and_nobody_else() {
        let paths = scratch();
        let mut listener = Listener::bind(&paths).await.unwrap();
        let client = connect(&paths).unwrap();
        let (accounts, inherits) = security::who_may_use_pipe(&client.pipe).unwrap();
        assert_eq!(accounts, [security::user_sid().unwrap()]);
        assert!(!inherits);
        assert!(security::pipe_is_mine(&client.pipe).unwrap());
        // The same check through Tokio's client. The pipe has one instance until the
        // daemon takes a client, so the first one is taken before the second asks.
        let _first = timeout(Duration::from_secs(5), listener.accept()).await.expect("the first client is taken").unwrap();
        let _ = connect_async(&paths).await.unwrap();
        let _ = std::fs::remove_dir_all(&paths.directory);
    }

    #[tokio::test]
    async fn a_pipe_made_under_the_daemons_name_by_someone_else_is_not_trusted() {
        const ERROR_INVALID_OWNER: i32 = 1307;
        let paths = scratch();
        let name = paths.socket.clone().into_os_string();
        // A pipe that lets this account in but is owned by the administrators' group: what
        // a program of another account could set up while the daemon is not running.
        let rule = Descriptor::from_rule(&format!("O:BAD:P(A;;GA;;;{})", security::user_sid().unwrap())).unwrap();
        let first = match instance(&name, &rule, true) {
            Ok(pipe) => pipe,
            // Only a program run as administrator can name that owner. Run as an ordinary
            // user, this test cannot make a pipe that is not its own, and there is nothing
            // to check. On the build server the tests run as administrator.
            Err(error) if error.raw_os_error() == Some(ERROR_INVALID_OWNER) => return,
            Err(error) => panic!("{error}"),
        };
        // One instance for each attempt below.
        let _squatter = [first, instance(&name, &rule, false).unwrap(), instance(&name, &rule, false).unwrap()];
        assert_eq!(connect(&paths).err().map(|error| error.kind()), Some(io::ErrorKind::PermissionDenied));
        assert_eq!(connect_async(&paths).await.err().map(|error| error.kind()), Some(io::ErrorKind::PermissionDenied));
        // And the daemon says so instead of claiming that it is already running.
        assert_eq!(Listener::bind(&paths).await.err().map(|error| error.kind()), Some(io::ErrorKind::PermissionDenied));
        let _ = std::fs::remove_dir_all(&paths.directory);
    }
}
