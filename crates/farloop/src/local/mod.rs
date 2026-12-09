//! How the `farloop` command and the apps reach the daemon on the same computer.
//!
//! The daemon answers one user: the one it runs as. Each system has its own way to
//! guarantee that, and this module hides which one is in use.
//!
//! - **macOS and Linux**: a Unix socket in a directory only that user can enter. The
//!   daemon also checks the user of every connection.
//! - **Windows**: a named pipe. It is made with a rule that admits that one account, it
//!   refuses connections from other computers, and the daemon insists on being the first
//!   to hold the name. The daemon also checks the account of every connection, and a
//!   client checks that the pipe was made by its own account before it sends anything.
//!
//! Both sides of the file below have the same names, so the daemon and the command are
//! written once:
//!
//! - `Listener::bind`, `Listener::accept`, `Listener::forget`: the daemon's end.
//! - `Stream`, `split`, `same_user`: one accepted connection.
//! - `connect`, `connect_within`, `ClientStream`: a command's end, with plain blocking calls.
//! - `connect_async`, `AsyncClient`: the same for code that runs on Tokio, such as the tests.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

/// The name of the daemon's pipe on Windows, for one account and one Farloop directory.
///
/// Pipe names are shared by everyone on the computer, so the name says whose pipe it is.
/// The directory is part of it because one person can run several daemons, each with its
/// own directory, as the tests do. The name is no secret: what keeps others out is the
/// pipe's access rule (`sddl::pipe`), and a client trusts a pipe only after checking who
/// made it.
pub fn pipe_name(sid: &str, directory: &str) -> String {
    // Windows treats `C:\Users\Ada` and `c:\users\ada` as one directory.
    let folded = directory.to_lowercase();
    format!(r"\\.\pipe\farloop-{sid}-{:016x}", fnv1a(folded.as_bytes()))
}

/// The FNV-1a hash, 64 bits. It only has to give different directories different names.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID: &str = "S-1-5-21-1004336348-1177238915-682003330-1001";

    #[test]
    fn the_pipe_is_named_after_the_account_and_the_directory() {
        let name = pipe_name(SID, r"\\?\C:\Users\Ada\AppData\Local\Farloop");
        assert_eq!(name, format!(r"\\.\pipe\farloop-{SID}-{:016x}", fnv1a(br"\\?\c:\users\ada\appdata\local\farloop")));
        // Windows allows any character but a backslash after the prefix, and 256 in all.
        let own_part = name.strip_prefix(r"\\.\pipe\").expect("a local pipe");
        assert!(!own_part.contains('\\'), "{name}");
        assert!(name.len() <= 256, "{name}");
        // The same directory spelled in another case is the same pipe.
        assert_eq!(name, pipe_name(SID, r"\\?\c:\USERS\ada\appdata\local\FARLOOP"));
    }

    #[test]
    fn other_accounts_and_other_directories_get_other_pipes() {
        let mine = pipe_name(SID, r"C:\Users\Ada\AppData\Local\Farloop");
        assert_ne!(mine, pipe_name("S-1-5-21-1004336348-1177238915-682003330-1002", r"C:\Users\Ada\AppData\Local\Farloop"));
        assert_ne!(mine, pipe_name(SID, r"C:\Users\Ada\AppData\Local\Farloop2"));
        assert_ne!(mine, pipe_name(SID, r"C:\Temp\fl-0a1b2c"));
    }

    #[test]
    fn the_hash_is_the_published_one() {
        // Test vectors from the FNV reference.
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }
}
