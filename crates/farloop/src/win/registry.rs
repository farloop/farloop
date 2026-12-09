//! The little of the registry Farloop reads and writes: text values under a key.

use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_EXPAND_SZ,
    RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegDeleteValueW, RegEnumValueW, RegGetValueW, RegOpenKeyExW,
    RegSetValueExW,
};

use super::{os_error, text_in, wide};

/// Where a key hangs: under the current user's settings, or the computer's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Root {
    User,
    Machine,
}

impl Root {
    fn key(self) -> HKEY {
        match self {
            Root::User => HKEY_CURRENT_USER,
            Root::Machine => HKEY_LOCAL_MACHINE,
        }
    }
}

/// An open registry key, closed when dropped.
pub struct Key(HKEY);

impl Key {
    /// Opens a key for reading. `None` when it is not there or may not be read.
    pub fn open(root: Root, path: &str) -> Option<Self> {
        let path = wide(path).ok()?;
        let mut key = null_mut();
        // SAFETY: `path` is zero-ended and `key` is writable.
        let status = unsafe { RegOpenKeyExW(root.key(), path.as_ptr(), 0, KEY_READ, &mut key) };
        (status == ERROR_SUCCESS).then_some(Self(key))
    }

    /// Opens a key under the current user for writing, making it and its parents if needed.
    pub fn create(path: &str) -> io::Result<Self> {
        let path = wide(path)?;
        let mut key = null_mut();
        // SAFETY: `path` is zero-ended and `key` is writable.
        let status = unsafe {
            RegCreateKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, null(), REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE, null(), &mut key, null_mut())
        };
        if status != ERROR_SUCCESS {
            return Err(os_error(status));
        }
        Ok(Self(key))
    }

    /// A text value. An empty name is the key's own default value. `None` when the value
    /// is missing or is not text.
    pub fn text(&self, name: &str) -> Option<String> {
        let name = wide(name).ok()?;
        let kinds = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
        let mut bytes = 0u32;
        // SAFETY: a null buffer asks only for the size, in bytes.
        let status = unsafe { RegGetValueW(self.0, null(), name.as_ptr(), kinds, null_mut(), null_mut(), &mut bytes) };
        if status != ERROR_SUCCESS && status != ERROR_MORE_DATA {
            return None;
        }
        // Room for a value that grew between the two calls.
        let mut buffer = vec![0u16; bytes as usize / 2 + 64];
        let mut bytes = (buffer.len() * 2) as u32;
        // SAFETY: the buffer is `bytes` bytes long and writable.
        let status = unsafe { RegGetValueW(self.0, null(), name.as_ptr(), kinds, null_mut(), buffer.as_mut_ptr().cast(), &mut bytes) };
        (status == ERROR_SUCCESS).then(|| text_in(&buffer))
    }

    /// Writes a text value. An empty name is the key's own default value.
    pub fn set_text(&self, name: &str, value: &str) -> io::Result<()> {
        let (name, value) = (wide(name)?, wide(value)?);
        // SAFETY: the data is `value`, zero included, and its length is given in bytes.
        let status = unsafe { RegSetValueExW(self.0, name.as_ptr(), 0, REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) };
        if status != ERROR_SUCCESS {
            return Err(os_error(status));
        }
        Ok(())
    }

    /// Removes a value. A value that is not there is not an error.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        let name = wide(name)?;
        // SAFETY: `name` is zero-ended.
        let status = unsafe { RegDeleteValueW(self.0, name.as_ptr()) };
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            return Err(os_error(status));
        }
        Ok(())
    }

    /// The names of this key's values that hold text, with what they hold.
    pub fn texts(&self) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for index in 0.. {
            let mut name = [0u16; 512];
            let (mut length, mut kind) = (name.len() as u32, 0u32);
            // SAFETY: `name` is `length` units long, and no data is asked for.
            let status = unsafe { RegEnumValueW(self.0, index, name.as_mut_ptr(), &mut length, null(), &mut kind, null_mut(), null_mut()) };
            if status != ERROR_SUCCESS && status != ERROR_MORE_DATA {
                break;
            }
            if status == ERROR_SUCCESS && (kind == REG_SZ || kind == REG_EXPAND_SZ) {
                let name = text_in(&name);
                if let Some(value) = self.text(&name) {
                    found.push((name, value));
                }
            }
        }
        found
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by this value and is closed exactly once.
        unsafe { RegCloseKey(self.0) };
    }
}

/// Removes a key under the current user with everything in it. A key that is not there
/// is not an error.
pub fn remove_tree(path: &str) -> io::Result<()> {
    let path = wide(path)?;
    // SAFETY: `path` is zero-ended.
    let emptied = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
    if emptied == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if emptied != ERROR_SUCCESS {
        return Err(os_error(emptied));
    }
    // The call above leaves the key itself on some systems and removes it on others.
    let removed = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, path.as_ptr()) };
    if removed != ERROR_SUCCESS && removed != ERROR_FILE_NOT_FOUND {
        return Err(os_error(removed));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_values_are_written_read_listed_and_removed() {
        let mut bytes = [0u8; 6];
        getrandom::fill(&mut bytes).unwrap();
        let root = format!(r"Software\FarloopTest-{}", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
        let path = format!(r"{root}\Deep\Deeper");
        assert!(Key::open(Root::User, &path).is_none());

        let key = Key::create(&path).unwrap();
        key.set_text("", "the key's own value").unwrap();
        key.set_text("Name", "Farloop").unwrap();
        key.set_text("Empty", "").unwrap();
        key.set_text("Odd", "é \"quoted\" %1 \\ ünïcode").unwrap();
        let read = Key::open(Root::User, &path).unwrap();
        assert_eq!(read.text("").as_deref(), Some("the key's own value"));
        assert_eq!(read.text("Name").as_deref(), Some("Farloop"));
        assert_eq!(read.text("name").as_deref(), Some("Farloop"), "names are matched whatever their case");
        assert_eq!(read.text("Empty").as_deref(), Some(""));
        assert_eq!(read.text("Odd").as_deref(), Some("é \"quoted\" %1 \\ ünïcode"));
        assert_eq!(read.text("Missing"), None);
        let mut listed = read.texts();
        listed.sort();
        assert_eq!(listed.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["", "Empty", "Name", "Odd"]);

        key.remove("Name").unwrap();
        key.remove("Name").unwrap();
        assert_eq!(read.text("Name"), None);
        assert!(key.set_text("Bad\0name", "x").is_err());

        drop((key, read));
        remove_tree(&root).unwrap();
        assert!(Key::open(Root::User, &root).is_none());
        remove_tree(&root).unwrap();
        // The computer's part can be read too.
        assert!(Key::open(Root::Machine, r"Software\Microsoft\Windows\CurrentVersion").is_some());
    }
}
