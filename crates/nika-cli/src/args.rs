//! The command line. This version has one command, `_host`, which the other parts of nika start;
//! the commands for people come next.

use std::ffi::OsString;
use std::time::Duration;

use nika_kernel::proto::{PROTO, Proto};

/// How long the host stays up with no connection open.
const IDLE_EXIT: Duration = Duration::from_secs(60);

/// How often the host looks whether its lock and its socket are still at their paths.
const INODE_CHECK_EVERY: Duration = Duration::from_secs(5);

/// The host's timing and protocol. Only a test build can change them from the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Timing {
    pub(crate) idle_exit: Duration,
    pub(crate) inode_check_every: Duration,
    pub(crate) proto: Proto,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            idle_exit: IDLE_EXIT,
            inode_check_every: INODE_CHECK_EVERY,
            proto: PROTO,
        }
    }
}

/// What the command line asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    /// Be the host.
    Host(Timing),
}

/// Reads the arguments after the program's name; `None` is a usage error.
pub(crate) fn parse(args: &[OsString]) -> Option<Command> {
    let (command, rest) = args.split_first()?;
    if command != "_host" {
        return None;
    }
    let timing = if rest.is_empty() {
        Timing::default()
    } else {
        extras(rest)?
    };
    Some(Command::Host(timing))
}

/// The settings a test build reads after `_host`.
#[cfg(feature = "test-fakes")]
fn extras(rest: &[OsString]) -> Option<Timing> {
    crate::cmd::host_fakes::parse(rest)
}

/// A release build takes nothing after `_host`.
#[cfg(not(feature = "test-fakes"))]
fn extras(_rest: &[OsString]) -> Option<Timing> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn pos_host_takes_the_standard_timing() {
        let timing = Timing {
            idle_exit: Duration::from_secs(60),
            inode_check_every: Duration::from_secs(5),
            proto: Proto(1, 0),
        };
        assert_eq!(parse(&words(&["_host"])), Some(Command::Host(timing)));
    }

    #[test]
    fn neg_anything_else_is_a_usage_error() {
        for args in [
            &[][..],
            &["host"],
            &["status"],
            &["--version"],
            &["_host", "x"],
            &["_host", "_host"],
        ] {
            assert_eq!(parse(&words(args)), None, "{args:?}");
        }
    }
}
