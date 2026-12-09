//! Windows: listening sockets from the system's TCP tables, presence from the session.

use std::mem::zeroed;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use farloop_core::{ListenerIdentity, Presence};
use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HLOCAL, LocalFree, NO_ERROR, UNICODE_STRING};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_LISTENER};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::Security::TOKEN_QUERY;
use windows_sys::Win32::System::Power::{DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING, PowerSettingRegisterNotification};
use windows_sys::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSActive, WTSFreeMemory, WTSINFOEXW,
    WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::SystemServices::GUID_SESSION_DISPLAY_STATUS;
use windows_sys::Win32::System::Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::Shell::CommandLineToArgvW;
use windows_sys::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_POWERSETTINGCHANGE};

use super::tcp_table::{self, IPV4_ROW, IPV6_ROW};
use super::{Listener, display_windows_command};
use crate::platform::{program_name, started_at};
use crate::win::{security, text_at, text_in, wide};

// The rows are read by their place in memory (see `tcp_table`). If Windows' own layout
// ever differed from what is written there, this would not build.
const _: () = assert!(size_of::<windows_sys::Win32::NetworkManagement::IpHelper::MIB_TCPROW_OWNER_PID>() == IPV4_ROW);
const _: () = assert!(size_of::<windows_sys::Win32::NetworkManagement::IpHelper::MIB_TCP6ROW_OWNER_PID>() == IPV6_ROW);
const _: () = assert!(std::mem::offset_of!(windows_sys::Win32::NetworkManagement::IpHelper::MIB_TCPTABLE_OWNER_PID, table) == 4);
const _: () = assert!(std::mem::offset_of!(windows_sys::Win32::NetworkManagement::IpHelper::MIB_TCP6TABLE_OWNER_PID, table) == 4);
const _: () = assert!(windows_sys::Win32::NetworkManagement::IpHelper::MIB_TCP_STATE_LISTEN as u32 == tcp_table::LISTENING);

pub fn listener_on(port: u16) -> Option<Listener> {
    // Read from the system's tables. Nothing here connects to the port.
    let mut sockets = tcp_table::listeners_v4(&listening_sockets(AF_INET), port);
    sockets.extend(tcp_table::listeners_v6(&listening_sockets(AF_INET6), port));

    let mut found: Option<Listener> = None;
    for socket in tcp_table::by_process(sockets) {
        // A process of another account does not count, and neither does one that cannot
        // be asked whose it is.
        let Some(process) = Process::open(socket.pid).filter(Process::is_mine) else { continue };
        let Some(started_at) = started_at(&process.0) else { continue };
        if found.is_some() {
            // Two processes on one port: it is not clear whose login this is.
            return None;
        }
        found = Some(Listener {
            identity: ListenerIdentity { pid: socket.pid, started_at },
            command: process.command(),
            on_ipv4: socket.on_ipv4,
            on_ipv6: socket.on_ipv6,
        });
    }
    found
}

/// The system's table of listening TCP sockets for one kind of address, as it comes.
/// Empty when it cannot be read.
fn listening_sockets(family: u16) -> Vec<u8> {
    let mut size = 0u32;
    // The table can grow between asking for its size and asking for it.
    for _ in 0..4 {
        // Kept in four-byte units: the table is made of them.
        let mut table = vec![0u32; (size as usize).div_ceil(4) + 256];
        size = (table.len() * 4) as u32;
        // SAFETY: the table is `size` bytes long and writable.
        match unsafe { GetExtendedTcpTable(table.as_mut_ptr().cast(), &mut size, 0, u32::from(family), TCP_TABLE_OWNER_PID_LISTENER, 0) } {
            NO_ERROR => return table.iter().flat_map(|number| number.to_ne_bytes()).collect(),
            ERROR_INSUFFICIENT_BUFFER => continue,
            _ => break,
        }
    }
    Vec::new()
}

/// A running process, opened only to ask about it.
struct Process(OwnedHandle);

impl Process {
    fn open(pid: u32) -> Option<Self> {
        // SAFETY: the access right and the process number are plain values.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        // SAFETY: a handle that is not null is valid, and nothing else owns it.
        (!handle.is_null()).then(|| Self(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    /// True when the process runs as the account the daemon runs as.
    fn is_mine(&self) -> bool {
        let mut token = null_mut();
        // SAFETY: `token` is writable, and the handle it receives is owned from here on.
        unsafe {
            if OpenProcessToken(self.0.as_raw_handle(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            security::token_is_mine(&OwnedHandle::from_raw_handle(token)).unwrap_or(false)
        }
    }

    /// What the process was started as, shortened for display.
    fn command(&self) -> String {
        let line = self.command_line().map(|line| display_windows_command(&arguments_in(&line))).filter(|line| !line.is_empty());
        line.unwrap_or_else(|| self.program())
    }

    /// The whole command line. Windows has no documented call for another process's
    /// command line; this one is declared in its driver kit and exists since Windows 8.1.
    /// It is used for display only, and `program` stands in if it ever goes away.
    fn command_line(&self) -> Option<String> {
        let mut needed = 0u32;
        // SAFETY: a null buffer of length zero asks only for the size.
        unsafe { NtQueryInformationProcess(self.0.as_raw_handle(), ProcessCommandLineInformation, null_mut(), 0, &mut needed) };
        if needed == 0 || needed > 256 * 1024 {
            return None;
        }
        // In eight-byte units, so that the block is aligned for the structure at its start.
        let mut block = vec![0u64; (needed as usize).div_ceil(8) + 8];
        let size = (block.len() * 8) as u32;
        // SAFETY: the block is `size` bytes long and writable.
        if unsafe { NtQueryInformationProcess(self.0.as_raw_handle(), ProcessCommandLineInformation, block.as_mut_ptr().cast(), size, &mut needed) }
            < 0
        {
            return None;
        }
        // SAFETY: on success the block starts with a UNICODE_STRING. Its text is read only
        // if it lies inside the block.
        unsafe {
            let text = &*block.as_ptr().cast::<UNICODE_STRING>();
            let (start, length) = (text.Buffer as usize, text.Length as usize);
            let (first, end) = (block.as_ptr() as usize, block.as_ptr() as usize + block.len() * 8);
            if text.Buffer.is_null() || start < first || start.checked_add(length)? > end {
                return None;
            }
            Some(String::from_utf16_lossy(std::slice::from_raw_parts(text.Buffer, length / 2)))
        }
    }

    /// The program's name alone, such as `claude`.
    fn program(&self) -> String {
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        // SAFETY: the buffer is `length` units long and writable.
        if unsafe { QueryFullProcessImageNameW(self.0.as_raw_handle(), 0, path.as_mut_ptr(), &mut length) } == 0 {
            return String::new();
        }
        program_name(&text_in(&path))
    }
}

/// A command line cut into its arguments the way Windows programs cut their own.
fn arguments_in(line: &str) -> Vec<String> {
    // With an empty line, the call below answers with this program's own path.
    let Some(line) = Some(line).filter(|line| !line.trim().is_empty()).and_then(|line| wide(line).ok()) else { return Vec::new() };
    let mut count = 0;
    // SAFETY: `line` is zero-ended. The result is an array of `count` zero-ended strings
    // in one block, freed below.
    unsafe {
        let list = CommandLineToArgvW(line.as_ptr(), &mut count);
        if list.is_null() {
            return Vec::new();
        }
        let arguments = (0..count.max(0) as usize).map(|index| text_at(*list.add(index))).collect();
        LocalFree(list as HLOCAL);
        arguments
    }
}

// MARK: Presence

/// What Windows last said about the display of this session: 0 off, 1 on, 2 dimmed.
static DISPLAY: AtomicU32 = AtomicU32::new(UNKNOWN);
const UNKNOWN: u32 = u32::MAX;
const OFF: u32 = 0;

unsafe extern "system" fn display_changed(_context: *const core::ffi::c_void, kind: u32, setting: *const core::ffi::c_void) -> u32 {
    if kind == PBT_POWERSETTINGCHANGE && !setting.is_null() {
        // SAFETY: for this kind of notice Windows passes a POWERBROADCAST_SETTING. Its
        // value is read only if it is the four bytes this setting has.
        unsafe {
            let setting = setting.cast::<POWERBROADCAST_SETTING>();
            if (*setting).DataLength as usize >= size_of::<u32>() {
                DISPLAY.store((&raw const (*setting).Data).cast::<u32>().read_unaligned(), Ordering::Relaxed);
            }
        }
    }
    0
}

/// Asks Windows, once, to say when the display of this session goes off or comes on. It
/// answers with the state as it is now, and the daemon then keeps what it was last told.
fn watch_display() {
    static WATCHING: Once = Once::new();
    WATCHING.call_once(|| {
        // Windows keeps a pointer to this for as long as it sends notices, which is for as
        // long as the daemon runs.
        let recipient = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(display_changed), Context: null_mut() }));
        let mut registration = null_mut();
        // SAFETY: the setting's identifier is a constant, `recipient` is never freed, and
        // `registration` is writable.
        let asked = unsafe {
            PowerSettingRegisterNotification(
                &GUID_SESSION_DISPLAY_STATUS,
                DEVICE_NOTIFY_CALLBACK,
                (recipient as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS).cast(),
                &mut registration,
            )
        };
        if asked != NO_ERROR {
            return;
        }
        // The first answer comes on another thread, usually at once.
        for _ in 0..20 {
            if DISPLAY.load(Ordering::Relaxed) != UNKNOWN {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    });
}

pub fn presence() -> Presence {
    // Nobody is at a screen that this program has no part in: a session of services, as
    // over SSH, or one that cannot be asked about.
    let away = Presence { has_desktop_session: false, screen_locked: false, display_asleep: false, idle_seconds: None };
    let mut session = 0u32;
    // SAFETY: `session` is writable.
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 || session == 0 {
        return away;
    }
    let Some((active, locked)) = session_state() else { return away };
    watch_display();
    Presence {
        // False when the person has switched to another account or has disconnected a
        // remote session: the session lives on with nobody looking at it.
        has_desktop_session: active,
        screen_locked: locked,
        display_asleep: DISPLAY.load(Ordering::Relaxed) == OFF,
        idle_seconds: idle_seconds(),
    }
}

/// Whether this session is the one in use, and whether it is locked.
fn session_state() -> Option<(bool, bool)> {
    let (mut answer, mut size) = (null_mut(), 0u32);
    // SAFETY: both outputs are writable. The block Windows returns is freed below.
    unsafe {
        if WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut answer, &mut size) == 0
            || answer.is_null()
        {
            return None;
        }
        let state = if size as usize >= size_of::<WTSINFOEXW>() {
            let info = answer.cast::<WTSINFOEXW>().read_unaligned();
            // Only this level of detail is defined.
            (info.Level == 1).then(|| {
                let session = info.Data.WTSInfoExLevel1;
                (session.SessionState == WTSActive, session.SessionFlags as u32 == WTS_SESSIONSTATE_LOCK)
            })
        } else {
            None
        };
        WTSFreeMemory(answer.cast());
        state
    }
}

/// Seconds since the last key press or pointer movement in this session.
fn idle_seconds() -> Option<f64> {
    // SAFETY: an all-zero block is valid here, and its size is set before the call.
    unsafe {
        let mut last: LASTINPUTINFO = zeroed();
        last.cbSize = size_of::<LASTINPUTINFO>() as u32;
        if GetLastInputInfo(&mut last) == 0 {
            return None;
        }
        // Both count milliseconds since Windows started, and wrap around together.
        Some(f64::from(GetTickCount().wrapping_sub(last.dwTime)) / 1000.0)
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn finds_this_process_listening_on_ipv4_loopback() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let listener = listener_on(port).expect("this process listens on the port");
        assert_eq!(listener.identity.pid, std::process::id());
        assert!(listener.identity.started_at > 0);
        assert!(listener.on_ipv4 && !listener.on_ipv6);
        assert!(!listener.command.is_empty());

        drop(socket);
        assert_eq!(listener_on(port), None);
    }

    #[test]
    fn finds_this_process_listening_on_ipv6_loopback() {
        let socket = TcpListener::bind("[::1]:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let listener = listener_on(port).expect("this process listens on the port");
        assert_eq!(listener.identity.pid, std::process::id());
        assert!(listener.on_ipv6 && !listener.on_ipv4);
    }

    #[test]
    fn finds_this_process_listening_on_every_address() {
        let socket = TcpListener::bind("0.0.0.0:0").unwrap();
        let listener = listener_on(socket.local_addr().unwrap().port()).expect("this process listens on the port");
        assert!(listener.on_ipv4);
    }

    #[test]
    fn a_connected_socket_is_not_a_listener() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(socket.local_addr().unwrap()).unwrap();
        // The client's own port has a socket of this process, but it is not listening.
        assert_eq!(listener_on(client.local_addr().unwrap().port()), None);
    }

    #[test]
    fn a_udp_socket_is_not_a_listener() {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        assert_eq!(listener_on(socket.local_addr().unwrap().port()), None);
    }

    #[test]
    fn the_identity_is_stable_between_lookups() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        assert_eq!(listener_on(port).unwrap().identity, listener_on(port).unwrap().identity);
    }

    #[test]
    fn looking_never_connects_to_the_port() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        for _ in 0..20 {
            assert!(listener_on(socket.local_addr().unwrap().port()).is_some());
        }
        // Nobody is waiting to be accepted: the port was only read about.
        assert_eq!(socket.accept().map(|_| ()).map_err(|error| error.kind()), Err(std::io::ErrorKind::WouldBlock));
    }

    #[test]
    fn this_process_is_its_own_and_its_command_line_can_be_read() {
        let process = Process::open(std::process::id()).unwrap();
        assert!(process.is_mine());
        assert!(!process.program().is_empty());
        let line = process.command_line().expect("the command line of this very process");
        assert!(!arguments_in(&line).is_empty(), "{line}");
        // The system's own first process belongs to nobody the daemon may ask about.
        assert!(!Process::open(4).is_some_and(|system| system.is_mine()));
    }

    #[test]
    fn a_command_line_is_cut_the_way_windows_cuts_it() {
        assert_eq!(
            arguments_in(r#""C:\Program Files\nodejs\node.exe" C:\x\cli.js auth "log in""#),
            [r"C:\Program Files\nodejs\node.exe", r"C:\x\cli.js", "auth", "log in"]
        );
        assert!(arguments_in("").is_empty());
        assert!(arguments_in("   ").is_empty());
    }

    #[test]
    fn presence_can_be_read() {
        // Values depend on where the tests run; this only checks the calls do not crash.
        let presence = presence();
        assert!(presence.idle_seconds.is_none_or(|idle| idle >= 0.0));
        // Asked twice: the display is only asked about once.
        let _ = super::presence();
    }
}
