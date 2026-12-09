//! The few things the app itself remembers, in `desktop.json` beside the daemon's files:
//! how far first run got, and which browser ordinary links go to. Everything else is the
//! daemon's to keep.

use std::fs;
use std::path::PathBuf;

use farloop::paths::Paths;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    /// First run was finished, or was never needed.
    #[serde(default)]
    pub first_run_done: bool,
    /// The first step of first run that is not finished, from 1. 0 before it began.
    #[serde(default)]
    pub first_run_step: u8,
    /// The browser ordinary links go to while Farloop is the default browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
}

fn file() -> Option<PathBuf> {
    Some(Paths::for_user().ok()?.directory.join("desktop.json"))
}

pub fn load() -> Stored {
    file().and_then(|file| fs::read(file).ok()).and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

pub fn save(stored: &Stored) {
    let Some(file) = file() else { return };
    if let Ok(text) = serde_json::to_string_pretty(stored) {
        let _ = fs::write(file, text + "\n");
    }
}

/// Changes what is remembered, and writes it when it did change.
pub fn update(change: impl FnOnce(&mut Stored)) -> Stored {
    let before = load();
    let mut after = before.clone();
    change(&mut after);
    if after != before {
        save(&after);
    }
    after
}
