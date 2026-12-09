//! `farloop-open.exe`: what Windows starts with a link while Farloop is the default browser.
//!
//! It is built without a console, so no window flashes when a link is clicked. Every
//! click passes through it, so it does little: a link that cannot be a login goes to the
//! person's real browser at once, and one that might be is shown to the daemon first, for
//! at most three tenths of a second. It works with no daemon running, and it never hands
//! a link back to Farloop. The rules are in `farloop::browser`.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    ExitCode::from(farloop::browser::windows::handle_link())
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("farloop-open is Farloop's link handler on Windows. On this system, links reach Farloop through `farloop open`.");
    ExitCode::from(1)
}
