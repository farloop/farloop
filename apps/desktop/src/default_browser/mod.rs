//! Being the default browser.
//!
//! Farloop sees a tool's sign-in page only when the system hands it the link, which
//! means being the handler for web links. Ordinary links are passed straight on to the
//! person's own browser.
//!
//! This is the seam between the app and each system. The window calls only what is
//! here; each system answers in its own file:
//!
//! - `linux.rs`: works. The handler is `packaging/linux/farloop.desktop`, set with
//!   `xdg-settings`, or `xdg-mime` where that is missing.
//! - `windows.rs`: calls `farloop::browser::windows`. Windows lets only the person make
//!   the change, so "make default" opens Settings. Compiled, not yet run on Windows.
//! - `other.rs`: every other system (the Mac, while developing). The Mac has its own app.

use serde::Serialize;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(not(any(target_os = "linux", windows)))]
#[path = "other.rs"]
mod system;

/// An installed browser. `id` is what the daemon is told to open ordinary links with
/// (`set browser`): a desktop entry such as `firefox.desktop` on Linux.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Browser {
    pub id: String,
    pub name: String,
}

/// False where this build cannot make Farloop the default browser at all. The window
/// then says so instead of offering a button that does nothing.
pub fn available() -> bool {
    system::AVAILABLE
}

/// Whether the system knows Farloop as something that can open web links.
pub fn is_registered() -> bool {
    system::is_registered()
}

/// Whether web links go to Farloop now.
pub fn is_default() -> bool {
    system::is_default()
}

/// Makes Farloop the default browser, registering it first where that is needed. Where
/// only the person may make the change (Windows), this opens the place to make it and
/// returns: ask `is_default` again afterwards.
pub fn make_default() -> Result<(), String> {
    system::make_default()
}

/// Makes `browser` the default again.
pub fn give_back(browser: &str) -> Result<(), String> {
    system::give_back(browser)
}

/// The browsers installed here, Farloop left out.
pub fn list_browsers() -> Vec<Browser> {
    system::list_browsers()
}

/// The default browser's `id` as the system has it now, Farloop included.
pub fn current() -> Option<String> {
    system::current()
}
