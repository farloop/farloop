//! Being the default browser on Windows. The work is in `farloop::browser::windows`,
//! which the `farloop browser …` commands use too; this file only fits it to what the
//! window asks.
//!
//! Windows does not let a program make itself the default. Farloop offers itself as a
//! browser for this account (registry entries under HKEY_CURRENT_USER, written by
//! `register`) and opens Settings where the person chooses. The link handler that Windows
//! then starts is `farloop-open.exe`, installed beside this program.
//!
//! Written and compiled for Windows; not yet run there.

use farloop::browser::windows as shell;

use super::Browser;

pub const AVAILABLE: bool = true;

fn sentence(error: std::io::Error) -> String {
    let mut text = error.to_string();
    if let Some(first) = text.get(..1).map(str::to_uppercase) {
        text.replace_range(..1, &first);
    }
    if !text.ends_with('.') {
        text.push('.');
    }
    text
}

pub fn is_registered() -> bool {
    shell::is_registered()
}

/// Windows keeps `http` and `https` apart. Farloop sees every sign-in only with both.
pub fn is_default() -> bool {
    shell::is_default() == (true, true)
}

/// Offers Farloop as a browser and opens Settings on its page. The person makes the
/// change there; the window asks `is_default` again afterwards.
pub fn make_default() -> Result<(), String> {
    shell::register().map_err(sentence)?;
    shell::open_settings().map_err(sentence)
}

/// Opens Settings on the list of default apps, where the person chooses their browser
/// again. A program cannot make that choice for them.
pub fn give_back(_browser: &str) -> Result<(), String> {
    shell::open_default_apps().map_err(sentence)
}

pub fn list_browsers() -> Vec<Browser> {
    shell::installed().into_iter().map(|browser| Browser { id: browser.id, name: browser.name }).collect()
}

/// The handler that has `https` now, by the name `farloop set browser` takes.
pub fn current() -> Option<String> {
    shell::default_for("https")
}
