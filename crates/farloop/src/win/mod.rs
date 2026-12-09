//! Small helpers shared by the Windows code: text as Windows takes it, and errors.

pub mod registry;
pub mod security;

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;

/// Text as Windows takes it: UTF-16 with a zero at the end. A zero inside the text is
/// refused, because Windows would read it as the end and see a different string.
pub fn wide(text: impl AsRef<OsStr>) -> io::Result<Vec<u16>> {
    let mut units: Vec<u16> = text.as_ref().encode_wide().collect();
    if units.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the text holds a zero character"));
    }
    units.push(0);
    Ok(units)
}

/// The text in a buffer Windows filled, up to its first zero.
pub fn text_in(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|unit| *unit == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// The zero-ended text at a pointer Windows returned. Empty for a null pointer.
///
/// # Safety
///
/// `pointer` is null or points at UTF-16 text that ends with a zero.
pub unsafe fn text_at(pointer: *const u16) -> String {
    if pointer.is_null() {
        return String::new();
    }
    let mut length = 0;
    // SAFETY: the caller says the text ends with a zero, so every unit up to it is readable.
    unsafe {
        while *pointer.add(length) != 0 {
            length += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(pointer, length))
    }
}

/// An error from one of the Windows functions that return their error code.
pub fn os_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}
