//! Everything OS-specific: paths, safe reads and writes, PTY, local channel, processes and locks.
//!
//! The only crate that may use `unsafe`, and only in small OS modules, each with
//! `#[allow(unsafe_code, reason = "…")]` and a `// SAFETY:` comment.

pub mod backup;
pub mod channel;
pub mod console;
pub mod fsrules;
pub mod hardening;
pub mod host_place;
pub mod lock;
pub mod paths;
#[cfg(feature = "press-and-hold")]
pub mod press_and_hold;
pub mod private_fs;
pub mod process;
pub mod procinfo;
pub mod project_fs;
pub mod pty;
pub mod rand;
pub mod safe_read;
pub mod sha;
pub mod shell_open;
#[cfg(any(test, feature = "test-fakes"))]
pub mod testing;
pub mod trust;
pub mod user;
