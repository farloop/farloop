//! Farloop for Windows and Linux.
//!
//! A window, a tray icon and first run around the `farloop` daemon, which does the work.
//! The window is a web view that shows the files in `ui/`, built into this program.
//! The `farloop` command ships beside it and stays usable by itself.
//!
//! ```text
//! farloop-app                      open the window (or bring the running copy forward)
//! farloop-app --background         start without the window: what "open at login" runs
//! farloop-app open <url> …         pass a link on to the `farloop` command beside it
//! farloop-app --add-to-path        Windows installer: put the command's folder on PATH
//! farloop-app --remove-from-path   Windows uninstaller: take it out again
//! ```

// No console window behind the app on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod command_line;
mod commands;
mod daemon;
mod default_browser;
mod qr;
mod store;

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        // A link handler that can only name the app itself (an AppImage's) lands here.
        // Nothing of the window is started for it: a link must not wait.
        Some("open") => pass_on(&arguments),
        Some("--add-to-path") => done(command_line::change_path(true)),
        Some("--remove-from-path") => done(command_line::change_path(false)),
        Some("--version") => {
            println!("farloop-app {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => app::run(arguments.iter().any(|argument| argument == "--background")),
    }
}

fn done(worked: bool) -> ExitCode {
    if worked { ExitCode::SUCCESS } else { ExitCode::from(1) }
}

/// Runs the `farloop` command that ships beside the app with the same arguments.
fn pass_on(arguments: &[String]) -> ExitCode {
    let Some(program) = daemon::command_path() else {
        eprintln!("farloop-app: the farloop command was not found beside the app");
        return ExitCode::from(1);
    };
    let mut command = std::process::Command::new(program);
    command.args(arguments);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Becomes the command: nothing of this program stays behind.
        let error = command.exec();
        eprintln!("farloop-app: could not run the farloop command: {error}");
        ExitCode::from(1)
    }
    #[cfg(not(unix))]
    {
        match command.status() {
            Ok(status) => ExitCode::from(status.code().unwrap_or(1).clamp(0, 255) as u8),
            Err(error) => {
                eprintln!("farloop-app: could not run the farloop command: {error}");
                ExitCode::from(1)
            }
        }
    }
}
