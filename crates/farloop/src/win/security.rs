//! Who is who on Windows: the account this program runs as, the account at the other end
//! of a pipe, and the rule that keeps a pipe, a folder or a file to one account.
//!
//! The rules themselves are text, built and tested in `crate::sddl`. This file hands
//! them to Windows and reads back what Windows says.

use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, HLOCAL, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, GetSecurityInfo, SDDL_REVISION_1,
    SE_FILE_OBJECT, SE_KERNEL_OBJECT, SE_OBJECT_TYPE, SetNamedSecurityInfoW, SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetSecurityDescriptorControl,
    GetSecurityDescriptorDacl, GetTokenInformation, OBJECT_INHERIT_ACE, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, RevertToSelf, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, TOKEN_INFORMATION_CLASS, TOKEN_OWNER, TOKEN_QUERY, TOKEN_USER,
    TokenOwner, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{CreateDirectoryW, FILE_ALL_ACCESS};
use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken};

use super::{os_error, text_at, wide};
use crate::sddl;

/// An account a token names, as Windows returned it: a small structure followed by the
/// identifier it points at. Kept in eight-byte units so that it is aligned for both.
struct TokenAccount(Vec<u64>);

// `sid` reads the identifier's address from the start of the block, where both
// structures Windows can put there keep it.
const _: () = assert!(std::mem::offset_of!(TOKEN_USER, User.Sid) == 0 && std::mem::offset_of!(TOKEN_OWNER, Owner) == 0);

impl TokenAccount {
    /// The account the token stands for (`TokenUser`), or the one that owns what a
    /// program with this token makes (`TokenOwner`).
    fn of(token: HANDLE, which: TOKEN_INFORMATION_CLASS) -> io::Result<Self> {
        let mut needed = 0u32;
        // SAFETY: a null buffer of length zero asks only for the size.
        unsafe { GetTokenInformation(token, which, null_mut(), 0, &mut needed) };
        let asked = io::Error::last_os_error();
        if asked.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) || needed == 0 {
            return Err(asked);
        }
        let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
        // SAFETY: the buffer is at least `needed` bytes long and writable.
        let filled = unsafe { GetTokenInformation(token, which, buffer.as_mut_ptr().cast(), needed, &mut needed) };
        if filled == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(buffer))
    }

    fn sid(&self) -> PSID {
        // SAFETY: `of` filled the buffer, which starts with the identifier's address.
        unsafe { self.0.as_ptr().cast::<PSID>().read() }
    }
}

struct Me {
    account: TokenAccount,
    /// Who owns what this program makes when it does not say. This is the account
    /// itself, except for a program run as administrator, where it is the
    /// administrators' group.
    makes_as: TokenAccount,
    sid: String,
}

/// The account this program runs as. Read once: it cannot change while the program runs.
fn me() -> io::Result<&'static Me> {
    static ME: OnceLock<Result<Me, i32>> = OnceLock::new();
    let read = || -> io::Result<Me> {
        let mut token = null_mut();
        // SAFETY: the pseudo handle of this process is always valid, and `token` is writable.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call above succeeded, so `token` is a handle this code now owns.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let account = TokenAccount::of(token.as_raw_handle(), TokenUser)?;
        let makes_as = TokenAccount::of(token.as_raw_handle(), TokenOwner)?;
        let mut text = null_mut();
        // SAFETY: the identifier is valid for as long as `account` lives.
        if unsafe { ConvertSidToStringSidW(account.sid(), &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: on success `text` is zero-ended text that this code must free.
        let sid = unsafe { text_at(text) };
        unsafe { LocalFree(text as HLOCAL) };
        if !sddl::is_sid(&sid) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Windows gave an account identifier that cannot be read"));
        }
        Ok(Me { account, makes_as, sid })
    };
    const UNREADABLE: i32 = 13; // ERROR_INVALID_DATA
    match ME.get_or_init(|| read().map_err(|error| error.raw_os_error().unwrap_or(UNREADABLE))) {
        Ok(me) => Ok(me),
        Err(code) => Err(io::Error::from_raw_os_error(*code)),
    }
}

/// The identifier of the account this program runs as, in its text form (`S-1-5-21-…`).
pub fn user_sid() -> io::Result<&'static str> {
    me().map(|me| me.sid.as_str())
}

/// True when the token stands for the account this program runs as.
pub fn token_is_mine(token: &impl AsRawHandle) -> io::Result<bool> {
    let theirs = TokenAccount::of(token.as_raw_handle(), TokenUser)?;
    // SAFETY: both identifiers are valid while their buffers live.
    Ok(unsafe { EqualSid(theirs.sid(), me()?.account.sid()) } != 0)
}

/// True when the program at the other end of a pipe runs as the same account as this one.
///
/// Windows offers this through impersonation: for a moment this thread takes the client's
/// identity, only to read who it is, and then gives it back. A client that connects the
/// way Farloop's own clients do lets the server identify it and nothing more.
///
/// An error with code 1368 (`ERROR_CANNOT_IMPERSONATE`) means the client chose to be
/// identified by what it writes, so nothing is known until it has written.
pub fn pipe_client_is_me(pipe: &impl AsRawHandle) -> io::Result<bool> {
    // SAFETY: `pipe` is an open handle. No other code runs on this thread between taking
    // the client's identity and giving it back.
    unsafe {
        if ImpersonateNamedPipeClient(pipe.as_raw_handle()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut token = null_mut();
        // Opened as the daemon itself: with the client's identity only borrowed for
        // identification, the thread could not open its own token.
        let opened = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token);
        let not_opened = io::Error::last_os_error();
        // Microsoft's advice for a failure here is to end the process: a thread left with
        // someone else's identity must not go on to do the daemon's work.
        if RevertToSelf() == 0 {
            std::process::abort();
        }
        if opened == 0 {
            return Err(not_opened);
        }
        token_is_mine(&OwnedHandle::from_raw_handle(token))
    }
}

/// True when the object behind a handle is owned by the account this program runs as.
/// Only that account (and an administrator) can make an object with that owner, so a
/// pipe that passes was made by this account's own daemon.
fn owned_by_me(handle: HANDLE, kind: SE_OBJECT_TYPE) -> io::Result<bool> {
    let (mut owner, mut descriptor): (PSID, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut());
    // SAFETY: the two pointers are writable, and the descriptor is freed below.
    let status =
        unsafe { GetSecurityInfo(handle, kind, OWNER_SECURITY_INFORMATION, &mut owner, null_mut(), null_mut(), null_mut(), &mut descriptor) };
    if status != ERROR_SUCCESS {
        return Err(os_error(status));
    }
    let mine = me().map(|me| !owner.is_null() && unsafe { EqualSid(owner, me.account.sid()) } != 0);
    unsafe { LocalFree(descriptor as HLOCAL) };
    mine
}

/// True when the pipe behind this handle was made by this account.
pub fn pipe_is_mine(pipe: &impl AsRawHandle) -> io::Result<bool> {
    owned_by_me(pipe.as_raw_handle(), SE_KERNEL_OBJECT)
}

/// An access rule in the form Windows works with, made from its text.
pub struct Descriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the block is never written after it is made, and freeing it is not tied to a thread.
unsafe impl Send for Descriptor {}
unsafe impl Sync for Descriptor {}

impl Descriptor {
    pub fn from_rule(rule: &str) -> io::Result<Self> {
        let text = wide(rule)?;
        let mut descriptor = null_mut();
        // SAFETY: `text` is zero-ended, and `descriptor` is writable.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }

    /// The rule that keeps the daemon's pipe to this account.
    pub fn for_pipe() -> io::Result<Self> {
        Self::from_rule(&sddl::pipe(user_sid()?).ok_or(io::ErrorKind::InvalidData)?)
    }

    /// The rule as the functions that make an object take it. The result points into
    /// `self` and must not outlive it.
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.0, bInheritHandle: 0 }
    }

    /// The list of who gets in. It points into `self`.
    fn dacl(&self) -> io::Result<*mut ACL> {
        let (mut present, mut defaulted, mut dacl) = (0, 0, null_mut());
        // SAFETY: `self.0` is a valid descriptor and the three outputs are writable.
        if unsafe { GetSecurityDescriptorDacl(self.0, &mut present, &mut dacl, &mut defaulted) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if present == 0 || dacl.is_null() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the rule has no list of who gets in"));
        }
        Ok(dacl)
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the block came from Windows in `from_rule` and is freed exactly once.
        unsafe { LocalFree(self.0 as HLOCAL) };
    }
}

/// True when a folder's rule is exactly Farloop's: nothing passed down from above, and one
/// entry that lets this account, and only it, do everything there and in what is inside.
///
/// # Safety
///
/// `descriptor` and `dacl` come from one successful call that read a security descriptor.
unsafe fn is_private(descriptor: PSECURITY_DESCRIPTOR, dacl: *const ACL, me: PSID) -> bool {
    let (mut control, mut revision) = (0u16, 0u32);
    // SAFETY: by the caller's promise both pointers are valid, and one entry is read only
    // after the list says it has one.
    unsafe {
        if dacl.is_null() || GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) == 0 {
            return false;
        }
        if control & SE_DACL_PROTECTED == 0 || (*dacl).AceCount != 1 {
            return false;
        }
        let mut entry = null_mut();
        if GetAce(dacl, 0, &mut entry) == 0 || entry.is_null() {
            return false;
        }
        let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
        let to_all_inside = (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE) as u8;
        u32::from((*entry).Header.AceType) == ACCESS_ALLOWED_ACE_TYPE
            && (*entry).Header.AceFlags == to_all_inside
            && (*entry).Mask == FILE_ALL_ACCESS
            && EqualSid((&raw mut (*entry).SidStart).cast(), me) != 0
    }
}

/// Makes Farloop's folder for this account alone, or checks one that is already there.
///
/// A new folder is born with the rule, so there is no moment when someone else could put
/// a file into it. A folder that exists must be one this program could have made itself,
/// as on the other systems: owned by this account, or, when Farloop is run as
/// administrator, by the administrators' group. If its rule lets anyone else in, the rule
/// is replaced.
pub fn private_directory(path: &Path) -> io::Result<()> {
    let me = me()?;
    let rule = Descriptor::from_rule(&sddl::directory(&me.sid).ok_or(io::ErrorKind::InvalidData)?)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name = wide(path)?;
    let attributes = rule.attributes();
    // SAFETY: `name` is zero-ended and `attributes` points at a rule that outlives the call.
    if unsafe { CreateDirectoryW(name.as_ptr(), &attributes) } != 0 {
        return Ok(());
    }
    let not_made = io::Error::last_os_error();
    if not_made.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
        return Err(not_made);
    }
    if !path.is_dir() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} is not a folder", path.display())));
    }

    let (mut owner, mut dacl, mut descriptor): (PSID, *mut ACL, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut(), null_mut());
    let wanted = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    // SAFETY: the outputs are writable, and the descriptor they point into is freed below.
    let status =
        unsafe { GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, wanted, &mut owner, null_mut(), &mut dacl, null_mut(), &mut descriptor) };
    if status != ERROR_SUCCESS {
        return Err(os_error(status));
    }
    // SAFETY: `owner`, `dacl` and `descriptor` come from the successful call above.
    let (mine, private) = unsafe {
        let mine = !owner.is_null() && (EqualSid(owner, me.account.sid()) != 0 || EqualSid(owner, me.makes_as.sid()) != 0);
        let private = is_private(descriptor, dacl, me.account.sid());
        LocalFree(descriptor as HLOCAL);
        (mine, private)
    };
    if !mine {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} belongs to another user", path.display())));
    }
    if private {
        return Ok(());
    }
    let replace = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
    // SAFETY: `name` is zero-ended and the list comes from `rule`, which is still alive.
    let status = unsafe { SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, replace, null_mut(), null_mut(), rule.dacl()?, null_mut()) };
    if status != ERROR_SUCCESS {
        return Err(os_error(status));
    }
    Ok(())
}

/// Gives an open file a rule of its own that names this account alone, whatever the
/// folder around it says. The file must have been opened with the right to change its rule.
pub fn private_file(file: &File) -> io::Result<()> {
    let rule = Descriptor::from_rule(&sddl::file(user_sid()?).ok_or(io::ErrorKind::InvalidData)?)?;
    let replace = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
    // SAFETY: the handle is open for as long as `file` is borrowed, and the list comes
    // from `rule`, which lives until the end of this function.
    let status = unsafe { SetSecurityInfo(file.as_raw_handle(), SE_FILE_OBJECT, replace, null_mut(), null_mut(), rule.dacl()?, null_mut()) };
    if status != ERROR_SUCCESS {
        return Err(os_error(status));
    }
    Ok(())
}

/// True when a folder's rule is exactly Farloop's: this account, and nothing inherited.
pub fn directory_is_private(path: &Path) -> io::Result<bool> {
    let me = me()?;
    let name = wide(path)?;
    let (mut dacl, mut descriptor): (*mut ACL, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut());
    // SAFETY: as in `private_directory`.
    let status = unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(os_error(status));
    }
    // SAFETY: the two pointers come from the successful call above.
    Ok(unsafe {
        let private = is_private(descriptor, dacl, me.account.sid());
        LocalFree(descriptor as HLOCAL);
        private
    })
}

/// Who an access rule lets in: each account as an identifier in text form, and whether
/// anything is taken from the folder above.
///
/// # Safety
///
/// `descriptor` and `dacl` come from one successful call that read a security descriptor.
unsafe fn let_in(descriptor: PSECURITY_DESCRIPTOR, dacl: *const ACL) -> (Vec<String>, bool) {
    let mut accounts = Vec::new();
    let (mut control, mut revision) = (0u16, 0u32);
    // SAFETY: by the caller's promise both pointers are valid. Each entry read is one the
    // list says it has, and only an entry of the plain "allow" kind is read as one.
    unsafe {
        GetSecurityDescriptorControl(descriptor, &mut control, &mut revision);
        let entries = if dacl.is_null() { 0 } else { u32::from((*dacl).AceCount) };
        for index in 0..entries {
            let mut entry = null_mut();
            if GetAce(dacl, index, &mut entry) == 0 || entry.is_null() {
                continue;
            }
            let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
            if u32::from((*entry).Header.AceType) != ACCESS_ALLOWED_ACE_TYPE {
                accounts.push("(an entry of another kind)".to_owned());
                continue;
            }
            let mut text = null_mut();
            if ConvertSidToStringSidW((&raw mut (*entry).SidStart).cast(), &mut text) != 0 {
                accounts.push(text_at(text));
                LocalFree(text as HLOCAL);
            }
        }
    }
    (accounts, control & SE_DACL_PROTECTED == 0)
}

/// The accounts a file or folder lets in, and whether it takes anything from the folder
/// above. A private file names one account and inherits nothing.
pub fn who_may_open(path: &Path) -> io::Result<(Vec<String>, bool)> {
    let name = wide(path)?;
    let (mut dacl, mut descriptor): (*mut ACL, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut());
    // SAFETY: the outputs are writable, and the descriptor is freed below.
    let status = unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(os_error(status));
    }
    // SAFETY: the two pointers come from the successful call above.
    Ok(unsafe {
        let found = let_in(descriptor, dacl);
        LocalFree(descriptor as HLOCAL);
        found
    })
}

/// The same for a pipe, asked through an open end of it.
pub fn who_may_use_pipe(pipe: &impl AsRawHandle) -> io::Result<(Vec<String>, bool)> {
    let (mut dacl, mut descriptor): (*mut ACL, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut());
    let wanted = DACL_SECURITY_INFORMATION;
    // SAFETY: the handle is open, the outputs are writable, and the descriptor is freed below.
    let status =
        unsafe { GetSecurityInfo(pipe.as_raw_handle(), SE_KERNEL_OBJECT, wanted, null_mut(), null_mut(), &mut dacl, null_mut(), &mut descriptor) };
    if status != ERROR_SUCCESS {
        return Err(os_error(status));
    }
    // SAFETY: the two pointers come from the successful call above.
    Ok(unsafe {
        let found = let_in(descriptor, dacl);
        LocalFree(descriptor as HLOCAL);
        found
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_program_knows_which_account_it_runs_as() {
        let sid = user_sid().unwrap();
        assert!(sddl::is_sid(sid), "{sid}");
        // Asked twice, the answer is the same one.
        assert!(std::ptr::eq(sid, user_sid().unwrap()));

        let mut token = null_mut();
        // SAFETY: the pseudo handle of this process is always valid, and `token` is writable.
        assert_ne!(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }, 0);
        // SAFETY: the call above succeeded, so `token` is a handle this code now owns.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        assert!(token_is_mine(&token).unwrap());
    }

    #[test]
    fn windows_reads_the_rules_as_written() {
        let sid = user_sid().unwrap();
        for rule in [sddl::pipe(sid).unwrap(), sddl::directory(sid).unwrap(), sddl::file(sid).unwrap()] {
            let descriptor = Descriptor::from_rule(&rule).unwrap_or_else(|error| panic!("{rule}: {error}"));
            // SAFETY: the list comes from the descriptor, which is alive.
            let (accounts, inherits) = unsafe { let_in(descriptor.0, descriptor.dacl().unwrap()) };
            assert_eq!(accounts, [sid], "{rule}");
            assert!(!inherits, "{rule}");
        }
        assert!(Descriptor::from_rule("not a rule").is_err());
        assert!(Descriptor::for_pipe().is_ok());
    }
}
