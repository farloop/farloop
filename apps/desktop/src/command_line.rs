//! The `farloop` command comes with the app. This is about a terminal finding it.
//!
//! - A Linux package puts it in `/usr/bin`: nothing to do.
//! - From an AppImage or a build from source, the app copies it to `~/.local/bin`.
//! - On Windows the installer adds the app's folder to the user's PATH (it runs this
//!   program with `--add-to-path`), and the uninstaller takes it out again.

use std::path::PathBuf;

/// Where a terminal finds `farloop` now, when it does.
pub fn on_path() -> Option<PathBuf> {
    system::on_path()
}

/// Puts the command where a terminal finds it. Returns a sentence for the person.
pub fn install() -> Result<String, String> {
    system::install()
}

/// What the button that calls `install` says, or `None` where there is nothing to offer.
pub fn offer() -> Option<&'static str> {
    system::OFFER
}

/// `--add-to-path` and `--remove-from-path`, for the Windows installer.
pub fn change_path(add: bool) -> bool {
    system::change_path(add)
}

#[cfg(not(windows))]
mod system {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    pub const OFFER: Option<&str> = if cfg!(target_os = "linux") { Some("Put it in ~/.local/bin") } else { None };

    pub fn on_path() -> Option<PathBuf> {
        // Inside an AppImage the PATH begins with the image's own folders, which a
        // terminal never sees.
        let image = std::env::var_os("APPDIR").map(PathBuf::from);
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .filter(|directory| image.as_ref().is_none_or(|image| !directory.starts_with(image)))
            .map(|directory| directory.join("farloop"))
            .find(|candidate| is_program(candidate))
    }

    fn is_program(path: &Path) -> bool {
        fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }

    pub fn install() -> Result<String, String> {
        let source = crate::daemon::command_path().ok_or("The farloop command was not found beside the app.")?;
        let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("There is no home directory.")?;
        let directory = home.join(".local/bin");
        let target = directory.join("farloop");
        let failed = |error: std::io::Error| format!("It could not be copied to {}: {error}.", target.display());
        fs::create_dir_all(&directory).map_err(failed)?;
        // Written beside the target and moved over it: a running daemon keeps its file.
        let fresh = directory.join(".farloop.new");
        fs::copy(&source, &fresh).map_err(failed)?;
        fs::set_permissions(&fresh, fs::Permissions::from_mode(0o755)).map_err(failed)?;
        fs::rename(&fresh, &target).map_err(failed)?;
        let listed = std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|entry| entry == directory));
        Ok(if listed {
            "Copied to ~/.local/bin/farloop.".to_owned()
        } else {
            "Copied to ~/.local/bin/farloop. Add ~/.local/bin to your PATH to use it.".to_owned()
        })
    }

    pub fn change_path(_add: bool) -> bool {
        false
    }
}

#[cfg(windows)]
mod system {
    use std::path::PathBuf;

    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_EXPAND_SZ, REG_SZ, RegType};
    use winreg::types::ToRegValue;

    pub const OFFER: Option<&str> = Some("Add it to the PATH");

    /// The folder this program and `farloop.exe` are installed in.
    fn folder() -> Option<PathBuf> {
        let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
        folder.join("farloop.exe").is_file().then_some(folder)
    }

    /// The user's own PATH as the registry holds it, with its kind: it is often one
    /// that holds `%NAMES%`, and has to stay so.
    fn read() -> Option<(String, RegType)> {
        let environment = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Environment", KEY_READ).ok()?;
        match environment.get_raw_value("Path") {
            Ok(value) => {
                let words: Vec<u16> = value.bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
                let text = String::from_utf16_lossy(&words).trim_end_matches('\0').to_owned();
                Some((text, value.vtype))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some((String::new(), REG_EXPAND_SZ)),
            Err(_) => None,
        }
    }

    fn same(entry: &str, folder: &str) -> bool {
        entry.trim().trim_end_matches('\\').eq_ignore_ascii_case(folder.trim_end_matches('\\'))
    }

    /// A new terminal finds the command when the user's PATH lists the app's folder.
    pub fn on_path() -> Option<PathBuf> {
        let folder = folder()?;
        let (path, _) = read()?;
        let text = folder.to_string_lossy().into_owned();
        path.split(';').any(|entry| same(entry, &text)).then(|| folder.join("farloop.exe"))
    }

    pub fn install() -> Result<String, String> {
        if change_path(true) { Ok("Added. Open a new terminal to use it.".to_owned()) } else { Err("The PATH could not be changed.".to_owned()) }
    }

    pub fn change_path(add: bool) -> bool {
        let Some(folder) = std::env::current_exe().ok().and_then(|program| Some(program.parent()?.to_string_lossy().into_owned())) else {
            return false;
        };
        let Some((path, kind)) = read() else { return false };
        let mut entries: Vec<&str> = path.split(';').filter(|entry| !entry.trim().is_empty() && !same(entry, &folder)).collect();
        if add {
            entries.push(&folder);
        }
        let new = entries.join(";");
        if new == path {
            return true;
        }
        let Ok(environment) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Environment", KEY_WRITE) else { return false };
        let mut value = new.to_reg_value();
        value.vtype = if matches!(kind, REG_SZ | REG_EXPAND_SZ) { kind } else { REG_EXPAND_SZ };
        if environment.set_raw_value("Path", &value).is_err() {
            return false;
        }
        announce();
        true
    }

    /// Tells running programs (Explorer above all) that the environment changed, so
    /// that the next terminal started from them has the new PATH.
    fn announce() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
        let what: Vec<u16> = "Environment\0".encode_utf16().collect();
        unsafe {
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, what.as_ptr() as isize, SMTO_ABORTIFHUNG, 2000, std::ptr::null_mut());
        }
    }
}
