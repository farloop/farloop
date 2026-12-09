//! Systems this app is not made for. It still runs there while developing (on the Mac,
//! where the real app is `apps/macos`), and leaves the default browser alone.
//!
//! For looking at the Settings tab while developing, `FARLOOP_FAKE_BROWSERS` holds
//! `id=Name` pairs separated by commas and `FARLOOP_FAKE_DEFAULT` an id; the choice is
//! kept in memory only.

use std::sync::Mutex;

use super::Browser;

pub const AVAILABLE: bool = true;
const SELF: &str = "farloop";

static CHOSEN: Mutex<Option<String>> = Mutex::new(None);

pub fn is_registered() -> bool {
    true
}

pub fn is_default() -> bool {
    current().as_deref() == Some(SELF)
}

pub fn make_default() -> Result<(), String> {
    set(SELF)
}

pub fn give_back(browser: &str) -> Result<(), String> {
    set(browser)
}

pub fn list_browsers() -> Vec<Browser> {
    std::env::var("FARLOOP_FAKE_BROWSERS")
        .unwrap_or_default()
        .split(',')
        .filter_map(|pair| pair.split_once('='))
        .map(|(id, name)| Browser { id: id.trim().to_owned(), name: name.trim().to_owned() })
        .collect()
}

pub fn current() -> Option<String> {
    let chosen = CHOSEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    chosen.or_else(|| std::env::var("FARLOOP_FAKE_DEFAULT").ok())
}

fn set(id: &str) -> Result<(), String> {
    if std::env::var_os("FARLOOP_FAKE_BROWSERS").is_none() {
        return Err("The default browser is not changed on this system. Use the Mac app.".to_owned());
    }
    *CHOSEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(id.to_owned());
    Ok(())
}
