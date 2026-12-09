//! macOS: listening sockets through libproc, presence through CoreGraphics.

use std::mem::{size_of, zeroed};

use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::CFString;
use farloop_core::{ListenerIdentity, Presence};
use libc::{c_int, pid_t};

use super::{Listener, display_command};

// `struct socket_fdinfo` from <sys/proc_info.h> is not in the libc crate. Its size and the
// offsets of the few fields read here were taken from the macOS SDK with `offsetof`, and
// checked to be the same on arm64 and x86_64. The test at the bottom of this file finds
// this process's own listening socket, which fails if they are ever wrong.
const PROC_PIDFDSOCKETINFO: c_int = 3;
const SOCKET_FDINFO_SIZE: usize = 792;
const OFFSET_KIND: usize = 256;
const OFFSET_LOCAL_PORT: usize = 268;
const OFFSET_IP_VERSIONS: usize = 288;
const OFFSET_LOCAL_ADDRESS: usize = 312;
const OFFSET_TCP_STATE: usize = 344;
const SOCKINFO_TCP: i32 = 2;
const TSI_S_LISTEN: i32 = 1;
const INI_IPV4: u8 = 0x1;
const INI_IPV6: u8 = 0x2;

struct ListeningSocket {
    port: u16,
    on_ipv4: bool,
    on_ipv6: bool,
}

pub fn listener_on(port: u16) -> Option<Listener> {
    let me = unsafe { libc::getuid() };
    let mut found: Option<Listener> = None;
    for pid in all_pids() {
        // Other users' processes cannot be inspected, and would not count anyway.
        let Some(info) = bsd_info(pid).filter(|info| info.pbi_uid == me) else { continue };
        let (mut on_ipv4, mut on_ipv6) = (false, false);
        for fd in socket_fds(pid, info.pbi_nfiles) {
            if let Some(socket) = listening_socket(pid, fd).filter(|socket| socket.port == port) {
                on_ipv4 |= socket.on_ipv4;
                on_ipv6 |= socket.on_ipv6;
            }
        }
        if !(on_ipv4 || on_ipv6) {
            continue;
        }
        if found.is_some() {
            // Two processes on one port: it is not clear whose login this is.
            return None;
        }
        found = Some(Listener {
            identity: ListenerIdentity {
                pid: pid as u32,
                started_at: info.pbi_start_tvsec.wrapping_mul(1_000_000).wrapping_add(info.pbi_start_tvusec),
            },
            command: command_line(pid).unwrap_or_else(|| name_of(&info)),
            on_ipv4,
            on_ipv6,
        });
    }
    found
}

fn all_pids() -> Vec<pid_t> {
    unsafe {
        let count = libc::proc_listallpids(std::ptr::null_mut(), 0);
        if count <= 0 {
            return Vec::new();
        }
        // Room for processes that start between the two calls.
        let mut pids = vec![0 as pid_t; count as usize + 64];
        let filled = libc::proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * size_of::<pid_t>()) as c_int);
        pids.truncate(filled.max(0) as usize);
        pids
    }
}

fn bsd_info(pid: pid_t) -> Option<libc::proc_bsdinfo> {
    unsafe {
        let mut info: libc::proc_bsdinfo = zeroed();
        let size = size_of::<libc::proc_bsdinfo>() as c_int;
        (libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) == size).then_some(info)
    }
}

fn name_of(info: &libc::proc_bsdinfo) -> String {
    let bytes: Vec<u8> = info.pbi_name.iter().map(|c| *c as u8).take_while(|b| *b != 0).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn socket_fds(pid: pid_t, open_files: u32) -> Vec<i32> {
    unsafe {
        let mut fds = vec![zeroed::<libc::proc_fdinfo>(); open_files as usize + 16];
        let capacity = (fds.len() * size_of::<libc::proc_fdinfo>()) as c_int;
        let bytes = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), capacity);
        fds.truncate(bytes.max(0) as usize / size_of::<libc::proc_fdinfo>());
        fds.iter().filter(|fd| fd.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32).map(|fd| fd.proc_fd).collect()
    }
}

/// A TCP socket in the listening state that a connection to 127.0.0.1 or ::1 would reach.
fn listening_socket(pid: pid_t, fd: i32) -> Option<ListeningSocket> {
    let mut raw = [0u8; SOCKET_FDINFO_SIZE];
    let size = SOCKET_FDINFO_SIZE as c_int;
    if unsafe { libc::proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, raw.as_mut_ptr().cast(), size) } != size {
        return None;
    }
    let int_at = |offset: usize| i32::from_ne_bytes(raw[offset..offset + 4].try_into().unwrap());
    if int_at(OFFSET_KIND) != SOCKINFO_TCP || int_at(OFFSET_TCP_STATE) != TSI_S_LISTEN {
        return None;
    }
    // The port is stored in network byte order in the low half of an int.
    let port = u16::from_be(int_at(OFFSET_LOCAL_PORT) as u16);
    let versions = raw[OFFSET_IP_VERSIONS];
    // Sixteen bytes hold an IPv6 address; an IPv4 address sits in the last four.
    let address = &raw[OFFSET_LOCAL_ADDRESS..OFFSET_LOCAL_ADDRESS + 16];
    let ipv4 = &address[12..];
    let on_ipv4 = versions & INI_IPV4 != 0 && (ipv4 == [127, 0, 0, 1] || ipv4 == [0, 0, 0, 0]);
    let unspecified = address.iter().all(|byte| *byte == 0);
    let loopback = address[..15].iter().all(|byte| *byte == 0) && address[15] == 1;
    let on_ipv6 = versions & INI_IPV6 != 0 && (unspecified || loopback);
    (on_ipv4 || on_ipv6).then_some(ListeningSocket { port, on_ipv4, on_ipv6 })
}

/// The arguments the process was started with, from the kernel.
fn command_line(pid: pid_t) -> Option<String> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: usize = 0;
    unsafe {
        if libc::sysctl(name.as_mut_ptr(), 3, std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        let mut buffer = vec![0u8; size];
        if libc::sysctl(name.as_mut_ptr(), 3, buffer.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        buffer.truncate(size);
        // Layout: argument count, executable path, padding zeros, then the arguments.
        let count = i32::from_ne_bytes(buffer.get(..4)?.try_into().ok()?);
        let rest = buffer.get(4..)?;
        let rest = &rest[rest.iter().position(|byte| *byte == 0)?..];
        let rest = &rest[rest.iter().position(|byte| *byte != 0)?..];
        let arguments: Vec<String> =
            rest.split(|byte| *byte == 0).take(count.max(0) as usize).map(|argument| String::from_utf8_lossy(argument).into_owned()).collect();
        let line = display_command(&arguments);
        (!line.is_empty()).then_some(line)
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayIsAsleep(display: u32) -> u32;
}

const COMBINED_SESSION_STATE: i32 = 0;
const ANY_INPUT_EVENT: u32 = u32::MAX;

pub fn presence() -> Presence {
    unsafe {
        let session = CGSessionCopyCurrentDictionary();
        if session.is_null() {
            // No window server session: over SSH, or before anyone logged in.
            return Presence { has_desktop_session: false, screen_locked: false, display_asleep: false, idle_seconds: None };
        }
        let session: CFDictionary<CFString, CFType> = CFDictionary::wrap_under_create_rule(session);
        let flag =
            |key: &'static str| session.find(CFString::from_static_string(key)).and_then(|value| value.downcast::<CFBoolean>()).map(bool::from);
        let idle = CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION_STATE, ANY_INPUT_EVENT);
        Presence {
            // False when another user has taken over the screen with fast user switching.
            has_desktop_session: flag("kCGSSessionOnConsoleKey").unwrap_or(true),
            screen_locked: flag("CGSSessionScreenIsLocked").unwrap_or(false),
            display_asleep: CGDisplayIsAsleep(CGMainDisplayID()) != 0,
            idle_seconds: (idle.is_finite() && idle >= 0.0).then_some(idle),
        }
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
    fn a_connected_socket_is_not_a_listener() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(socket.local_addr().unwrap()).unwrap();
        // The client's own port has a socket of this process, but it is not listening.
        assert_eq!(listener_on(client.local_addr().unwrap().port()), None);
    }

    #[test]
    fn a_udp_socket_is_not_a_listener() {
        // Bound but never listening.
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
    fn presence_can_be_read() {
        // Values depend on where the tests run; this only checks the calls do not crash.
        let presence = presence();
        assert!(presence.idle_seconds.is_none_or(|idle| idle >= 0.0));
    }
}
