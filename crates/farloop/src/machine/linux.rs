//! Linux: listening sockets from /proc, presence from logind.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::process::Command;

use farloop_core::{ListenerIdentity, Presence};

use super::{Listener, display_command};

/// A listening TCP socket of this user that a connection to 127.0.0.1 or ::1 would reach.
struct ListeningSocket {
    inode: u64,
    on_ipv4: bool,
    on_ipv6: bool,
}

/// Reads one of the kernel's socket tables, `/proc/net/tcp` or `/proc/net/tcp6`.
///
/// Each line: slot, local address:port, remote address:port, state, …, uid (8th column),
/// …, inode (10th). Addresses are hex, each 32-bit word in the machine's byte order.
fn listening_sockets(table: &str, port: u16, uid: u32) -> Vec<ListeningSocket> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let columns: Vec<&str> = line.split_whitespace().collect();
            let (address, port_hex) = columns.get(1)?.rsplit_once(':')?;
            let listening = *columns.get(3)? == "0A";
            let same_port = u16::from_str_radix(port_hex, 16).ok()? == port;
            let mine = columns.get(7)?.parse::<u32>().ok()? == uid;
            if !(listening && same_port && mine) {
                return None;
            }
            let inode = columns.get(9)?.parse().ok()?;
            let (on_ipv4, on_ipv6) = match address.len() {
                // 127.0.0.1 or 0.0.0.0, as a little-endian word.
                8 => (matches!(address, "0100007F" | "00000000"), false),
                // ::1 or ::. A socket on :: also takes IPv4 unless told otherwise, but
                // reaching it at ::1 always works.
                32 => (false, matches!(address, "00000000000000000000000001000000" | "00000000000000000000000000000000")),
                _ => (false, false),
            };
            (on_ipv4 || on_ipv6).then_some(ListeningSocket { inode, on_ipv4, on_ipv6 })
        })
        .collect()
}

/// The start time of a process, from the 22nd field of `/proc/<pid>/stat`. The second
/// field is the program's name in parentheses and may itself hold spaces or parentheses.
fn start_time(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

pub fn listener_on(port: u16) -> Option<Listener> {
    let me = unsafe { libc::getuid() };
    let mut sockets = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        sockets.extend(listening_sockets(&fs::read_to_string(table).unwrap_or_default(), port, me));
    }
    if sockets.is_empty() {
        return None;
    }

    let mut found: Option<Listener> = None;
    for entry in fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
        if entry.metadata().map(|metadata| metadata.uid()).ok() != Some(me) {
            continue;
        }
        // Which of the listening sockets this process holds open.
        let Ok(descriptors) = fs::read_dir(entry.path().join("fd")) else { continue };
        let held: Vec<&ListeningSocket> = descriptors
            .flatten()
            .filter_map(|descriptor| fs::read_link(descriptor.path()).ok())
            .filter_map(|target| target.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse::<u64>().ok())
            .filter_map(|inode| sockets.iter().find(|socket| socket.inode == inode))
            .collect();
        if held.is_empty() {
            continue;
        }
        if found.is_some() {
            // Two processes on one port: it is not clear whose login this is.
            return None;
        }
        let started_at = fs::read_to_string(entry.path().join("stat")).ok().as_deref().and_then(start_time)?;
        let arguments: Vec<String> = fs::read(entry.path().join("cmdline"))
            .unwrap_or_default()
            .split(|byte| *byte == 0)
            .filter(|argument| !argument.is_empty())
            .map(|argument| String::from_utf8_lossy(argument).into_owned())
            .collect();
        found = Some(Listener {
            identity: ListenerIdentity { pid, started_at },
            command: display_command(&arguments),
            on_ipv4: held.iter().any(|socket| socket.on_ipv4),
            on_ipv6: held.iter().any(|socket| socket.on_ipv6),
        });
    }
    found
}

/// What logind says about this user's graphical session. With no logind, or no graphical
/// session (a server, a container, an SSH login), there is nobody at the screen.
pub fn presence() -> Presence {
    let away = Presence { has_desktop_session: false, screen_locked: false, display_asleep: false, idle_seconds: None };
    let property = |arguments: &[&str]| {
        let output = Command::new("loginctl").args(arguments).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let user = unsafe { libc::getuid() }.to_string();
    let Some(session) = property(&["show-user", &user, "--property=Display", "--value"]).filter(|session| !session.is_empty()) else { return away };
    let Some(report) = property(&["show-session", &session, "--property=Type", "--property=Active", "--property=LockedHint", "--property=IdleHint"])
    else {
        return away;
    };
    session_presence(&report)
}

/// Reads `Name=value` lines from `loginctl show-session`.
fn session_presence(report: &str) -> Presence {
    let value = |name: &str| report.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
    let graphical = matches!(value("Type"), Some("x11" | "wayland" | "mir"));
    Presence {
        has_desktop_session: graphical && value("Active") == Some("yes"),
        screen_locked: value("LockedHint") == Some("yes"),
        display_asleep: false,
        // logind only says idle or not, after the desktop's own delay. Not idle counts as
        // input just now; idle counts as long ago.
        idle_seconds: match value("IdleHint") {
            Some("yes") => Some(3600.0),
            Some("no") => Some(0.0),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1F95 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41851 1 0000000000000000 100 0 0 10 0
   1: 00000000:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 20211 1 0000000000000000 100 0 0 10 0
   2: 0A00020F:1F95 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 55555 1 0000000000000000 100 0 0 10 0
   3: 0100007F:1F95 0100007F:D431 01 00000000:00000000 00:00000000 00000000  1000        0 41999 1 0000000000000000 20 4 30 10 -1
   4: 00000000:1F96 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 42000 1 0000000000000000 100 0 0 10 0
   5: 0100007F:1F95 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1001        0 43000 1 0000000000000000 100 0 0 10 0
";
    const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000001000000:1F95 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 60001 1 0000000000000000 100 0 0 10 0
   1: 00000000000000000000000000000000:1F96 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 60002 1 0000000000000000 100 0 0 10 0
   2: 000080FE00000000FF005450B6AD1DFE:1F95 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 60003 1 0000000000000000 100 0 0 10 0
";

    #[test]
    fn reads_the_kernels_socket_tables() {
        // Port 8085 (0x1F95): only this user's listening socket on loopback counts. Not
        // the one on a LAN address, not the connected one, not another user's.
        let found = listening_sockets(TCP, 8085, 1000);
        assert_eq!(found.iter().map(|socket| (socket.inode, socket.on_ipv4, socket.on_ipv6)).collect::<Vec<_>>(), vec![(41851, true, false)]);
        // A socket on every address counts.
        assert_eq!(listening_sockets(TCP, 8086, 1000).iter().map(|socket| socket.inode).collect::<Vec<_>>(), vec![42000]);
        assert!(listening_sockets(TCP, 22, 1000).is_empty(), "another user's socket");
        assert!(listening_sockets(TCP, 9999, 1000).is_empty());

        let v6 = listening_sockets(TCP6, 8085, 1000);
        assert_eq!(v6.iter().map(|socket| (socket.inode, socket.on_ipv4, socket.on_ipv6)).collect::<Vec<_>>(), vec![(60001, false, true)]);
        assert_eq!(listening_sockets(TCP6, 8086, 1000).iter().map(|socket| socket.inode).collect::<Vec<_>>(), vec![60002]);
        assert!(listening_sockets("", 8085, 1000).is_empty());
        assert!(listening_sockets("garbage\nmore garbage here\n", 8085, 1000).is_empty());
    }

    #[test]
    fn reads_a_start_time_past_an_awkward_name() {
        let stat = "4242 (my (odd) name) S 1 4242 4242 0 -1 4194304 100 0 0 0 5 3 0 0 20 0 1 0 987654 1000000 200 18446744073709551615 1 1 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0 0 0";
        assert_eq!(start_time(stat), Some(987654));
        assert_eq!(start_time("nonsense"), None);
    }

    #[test]
    fn reads_what_logind_reports() {
        let at_desk = session_presence("Type=wayland\nActive=yes\nIdleHint=no\nLockedHint=no\n");
        assert!(at_desk.has_desktop_session && !at_desk.screen_locked);
        assert_eq!(at_desk.idle_seconds, Some(0.0));
        let locked = session_presence("Type=x11\nActive=yes\nIdleHint=yes\nLockedHint=yes\n");
        assert!(locked.has_desktop_session && locked.screen_locked);
        assert!(!session_presence("Type=tty\nActive=yes\nIdleHint=no\nLockedHint=no\n").has_desktop_session, "a text console or SSH login");
        assert!(!session_presence("Type=wayland\nActive=no\n").has_desktop_session, "another user has the screen");
        assert!(!session_presence("").has_desktop_session);
    }

    /// Asks again for a moment when the answer is "nobody". Another test may be starting
    /// a program just then: until that program replaces the copy of this one it starts
    /// as, the copy holds this socket too, and two processes on one port read as none.
    fn listener_soon(port: u16) -> Option<Listener> {
        for _ in 0..100 {
            if let Some(found) = listener_on(port) {
                return Some(found);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        None
    }

    #[test]
    fn finds_this_process_listening_on_loopback() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let listener = listener_soon(port).expect("this process listens on the port");
        assert_eq!(listener.identity.pid, std::process::id());
        assert!(listener.identity.started_at > 0);
        assert!(listener.on_ipv4 && !listener.on_ipv6);
        assert!(!listener.command.is_empty());
        assert_eq!(listener_soon(port).unwrap().identity, listener.identity);

        drop(socket);
        assert_eq!(listener_on(port), None);
    }

    #[test]
    fn a_connected_socket_is_not_a_listener() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(socket.local_addr().unwrap()).unwrap();
        assert_eq!(listener_on(client.local_addr().unwrap().port()), None);
    }

    #[test]
    fn presence_can_be_read() {
        // In a container there is no logind: nobody is at the screen.
        let presence = presence();
        assert!(presence.idle_seconds.is_none_or(|idle| idle >= 0.0));
    }
}
