//! macOS and Linux.

use std::io;
use std::net::IpAddr;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// What copies text to the clipboard, where there is such a program.
pub const CLIPBOARD: &str = "/usr/bin/pbcopy";

/// Starts `farloop daemon` in its own session, so it outlives the command and the terminal.
pub fn start_daemon() -> io::Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg("daemon").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command.spawn().map(|_| ())
}

/// The program that started this one.
pub struct Parent(libc::pid_t);

impl Parent {
    pub fn current() -> Self {
        Self(unsafe { libc::getppid() })
    }

    /// Returns once that program is gone.
    pub async fn gone(self) {
        while unsafe { libc::getppid() } == self.0 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

/// Returns when the system asks this program to stop: Ctrl-C, or the signal `kill` sends.
pub async fn stop_signal() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signals can be handled");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}

/// Stops a command that `farloop run` started.
#[derive(Clone)]
pub struct Stopper(u32);

impl Stopper {
    pub fn of(child: &Child) -> Self {
        Self(child.id())
    }

    pub fn stop(&self) {
        unsafe { libc::kill(self.0 as i32, libc::SIGTERM) };
    }
}

/// Replaces this process with the command, so signals and the terminal belong to it.
/// Returns only when the command could not be run.
pub fn become_command(mut command: Command) -> io::Error {
    command.exec()
}

/// Opens a URL in the person's own browser. While Farloop is the default browser, the
/// system's default would lead straight back here, so the configured app is named.
/// Returns false when no browser could be started.
pub fn open_locally(url: &str, browser: Option<&str>) -> bool {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("/usr/bin/open");
        if let Some(app) = browser {
            command.args(["-b", app]);
        }
        command
    } else if let Some(app) = browser {
        // On Linux the configured browser is a desktop entry, such as `firefox.desktop`.
        let mut command = Command::new("gtk-launch");
        command.arg(app);
        command
    } else {
        Command::new("xdg-open")
    };
    let opened = command.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    opened.is_ok_and(|status| status.success())
}

/// Makes `link` another name for the program at `target`.
pub fn install_alias(target: &Path, link: &Path) -> io::Result<()> {
    if std::fs::read_link(link).ok().as_deref() != Some(target) {
        let _ = std::fs::remove_file(link);
        std::os::unix::fs::symlink(target, link)?;
    }
    Ok(())
}

/// A program's file name on this system.
pub fn executable_name(name: &str) -> String {
    name.to_owned()
}

/// The name a program was started under, without the directories before it.
pub fn program_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

/// This computer's name, for the phone to show.
pub fn computer_name() -> String {
    let mut buffer = [0u8; 256];
    let named = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } == 0;
    let end = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());
    let name = String::from_utf8_lossy(&buffer[..end]).into_owned();
    let name = name.strip_suffix(".local").unwrap_or(&name).to_owned();
    if named && !name.is_empty() { name } else { "a computer".to_owned() }
}

/// Prints a drawing made of colour codes and block characters, such as the pairing code.
pub fn print_drawing(drawing: &str) {
    println!("{drawing}");
}

/// The name servers this computer is set up to use.
pub fn dns_servers() -> Vec<IpAddr> {
    let configured = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    configured
        .lines()
        .filter_map(|line| line.trim().strip_prefix("nameserver"))
        .filter_map(|rest| rest.split_whitespace().next()?.split('%').next()?.parse().ok())
        .collect()
}
