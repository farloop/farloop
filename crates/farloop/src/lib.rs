//! The Farloop daemon and its command line. The rules that decide what is intercepted and
//! what is replayed live in `farloop-core`; this crate is everything around them.

//!
//! What differs between systems is kept behind three seams, each with the same names on
//! every system: `local` (how the daemon is reached), `paths` (where its files are and who
//! may read them) and `platform` (processes, signals, the browser, the terminal).

pub mod browser;
pub mod client;
pub mod daemon;
pub mod dns;
pub mod ipc;
pub mod journal;
pub mod local;
pub mod machine;
pub mod paths;
pub mod platform;
pub mod relay_link;
pub mod replay;
pub mod sddl;
pub mod simphone;
pub mod tunnel;
#[cfg(windows)]
pub mod win;
