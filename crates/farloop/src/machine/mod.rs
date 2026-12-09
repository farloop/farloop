//! What Farloop reads from the computer it runs on: who listens on a port, and whether
//! someone is sitting at the screen.

use farloop_core::{ListenerIdentity, Presence};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod tcp_table;
#[cfg(windows)]
mod windows;

/// The process a login's callback would go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener {
    pub identity: ListenerIdentity,
    /// What the process was started as, shortened for display: `claude auth login`.
    pub command: String,
    /// Reachable at 127.0.0.1.
    pub on_ipv4: bool,
    /// Reachable at ::1.
    pub on_ipv6: bool,
}

pub trait Machine: Send + Sync {
    /// The one process of the current user listening for TCP connections on this port
    /// at a loopback address. `None` when there is none, and also when there are several,
    /// because then it is not clear whose login this is.
    ///
    /// Implementations read this from the OS and must never connect to the port: some
    /// CLIs serve exactly one connection, and a probe would use it up.
    fn listener_on(&self, port: u16) -> Option<Listener>;

    fn presence(&self) -> Presence;
}

/// The real computer.
pub struct ThisMachine;

#[cfg(target_os = "macos")]
impl Machine for ThisMachine {
    fn listener_on(&self, port: u16) -> Option<Listener> {
        macos::listener_on(port)
    }

    fn presence(&self) -> Presence {
        macos::presence()
    }
}

#[cfg(target_os = "linux")]
impl Machine for ThisMachine {
    fn listener_on(&self, port: u16) -> Option<Listener> {
        linux::listener_on(port)
    }

    fn presence(&self) -> Presence {
        linux::presence()
    }
}

#[cfg(windows)]
impl Machine for ThisMachine {
    fn listener_on(&self, port: u16) -> Option<Listener> {
        windows::listener_on(port)
    }

    fn presence(&self) -> Presence {
        windows::presence()
    }
}

/// Other systems are not supported. Finding no listener sends every login to the local
/// browser, which is what happens without Farloop.
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
impl Machine for ThisMachine {
    fn listener_on(&self, _port: u16) -> Option<Listener> {
        None
    }

    fn presence(&self) -> Presence {
        Presence { has_desktop_session: false, screen_locked: false, display_asleep: false, idle_seconds: None }
    }
}

/// Turns a process's arguments into a short line a person can recognise. Paths are cut
/// down to their last part, control characters are dropped, and the result is capped.
pub fn display_command(arguments: &[String]) -> String {
    shown(arguments.iter().map(|argument| if argument.starts_with('/') { argument.rsplit('/').next().unwrap_or(argument) } else { argument }))
}

/// Joins shortened arguments into the line shown: without control characters, and capped.
fn shown<'a>(arguments: impl Iterator<Item = &'a str>) -> String {
    let mut line = String::new();
    for short in arguments {
        let clean: String = short.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            continue;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&clean);
    }
    if line.chars().count() > 80 {
        line = line.chars().take(79).collect::<String>() + "…";
    }
    line
}

/// The same for a command line on Windows, where paths look like `C:\Tools\gh.exe` and
/// the program's name ends in `.exe`: `"C:\Program Files\nodejs\node.exe" C:\x\cli.js login`
/// becomes `node cli.js login`. An argument that starts with `/` is a switch there, not a
/// path, and is kept: `cmd /c build`.
pub fn display_windows_command(arguments: &[String]) -> String {
    shown(arguments.iter().enumerate().map(|(index, argument)| {
        let bytes = argument.as_bytes();
        let on_a_drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/');
        let short = if on_a_drive || argument.starts_with("\\\\") { argument.rsplit(['\\', '/']).next().unwrap_or(argument) } else { argument };
        let ends_in_exe = short.len() > 4 && short.is_char_boundary(short.len() - 4) && short[short.len() - 4..].eq_ignore_ascii_case(".exe");
        if index == 0 && ends_in_exe { &short[..short.len() - 4] } else { short }
    }))
}

/// A command line as this system writes them, shortened for display.
pub fn display_local_command(arguments: &[String]) -> String {
    if cfg!(windows) { display_windows_command(arguments) } else { display_command(arguments) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_commands_are_shortened_for_display() {
        let arguments = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(display_windows_command(&arguments(&[r"C:\Users\Ada\.local\bin\claude.exe", "auth", "login"])), "claude auth login");
        assert_eq!(
            display_windows_command(&arguments(&[
                r"C:\Program Files\nodejs\node.exe",
                r"C:\Users\Ada\AppData\Roaming\npm\node_modules\x\cli.js",
                "login"
            ])),
            "node cli.js login"
        );
        assert_eq!(display_windows_command(&arguments(&["gh.EXE", "auth", "login", "--web"])), "gh auth login --web");
        assert_eq!(display_windows_command(&arguments(&[r"\\server\tools\gcloud.cmd", "auth", "login"])), "gcloud.cmd auth login");
        assert_eq!(display_windows_command(&arguments(&["C:/Tools/az.exe", "login"])), "az login");
        // A switch is not a path.
        assert_eq!(display_windows_command(&arguments(&["cmd", "/d", "/c", "echo", "hi"])), "cmd /d /c echo hi");
        assert_eq!(display_windows_command(&arguments(&["a\u{1b}[31mb", "", "c\n"])), "a[31mb c");
        assert_eq!(display_windows_command(&arguments(&[&"x".repeat(200)])).chars().count(), 80);
        // Only the program loses its ending, and something that is not a path is left alone.
        assert_eq!(display_windows_command(&arguments(&["run", "setup.exe", r"a\b", "é.exe"])), r"run setup.exe a\b é.exe");
        assert_eq!(display_windows_command(&arguments(&[".exe"])), ".exe");
        assert_eq!(display_windows_command(&[]), "");
    }

    #[test]
    fn commands_are_shortened_for_display() {
        let arguments = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(display_command(&arguments(&["claude", "auth", "login"])), "claude auth login");
        assert_eq!(
            display_command(&arguments(&["/usr/bin/python3", "/opt/google-cloud-sdk/lib/gcloud.py", "auth", "login"])),
            "python3 gcloud.py auth login"
        );
        assert_eq!(display_command(&arguments(&["a\u{1b}[31mb", "", "c\n"])), "a[31mb c");
        assert_eq!(display_command(&arguments(&[&"x".repeat(200)])).chars().count(), 80);
    }
}
