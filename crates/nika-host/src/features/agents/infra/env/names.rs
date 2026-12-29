//! The names of the env lists, and the platform whose list is built.

use std::ffi::OsStr;
use std::path::Path;

/// The variable that names the folders programs are looked for in.
pub(super) const PATH: &str = "PATH";

/// The names of the Unix list (10.3 Q1) and nika's own path names, in the order they are given.
/// `USER` and `LOGNAME` pass only when they are the account's name, `SHELL` is always there and
/// `TERM` is always nika's own value; the others pass as the host has them.
const UNIX_NAMES: [&str; 15] = [
    PATH,
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "TERM",
    "CLAUDE_CONFIG_DIR",
    "NIKA_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
];

/// The names of the Windows list, the E6 starting list of 10.3 Q1, then Claude's folder and
/// nika's own path names: the ones a Windows program needs to start and to find the user's
/// folders.
const WINDOWS_NAMES: [&str; 16] = [
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "USERNAME",
    PATH,
    "CLAUDE_CONFIG_DIR",
    "NIKA_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
];

/// The OS family an env list is built for. [`Platform::current`] is the one this program runs on;
/// the other is only named by tests, so every OS can test both lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Platform {
    /// Unix: names are exact.
    Unix,
    /// Windows: names are compared without case (`Path` and `PATH` are one name).
    Windows,
}

impl Platform {
    /// The platform this program was built for.
    pub(crate) const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }

    /// The names of this platform's list.
    pub(super) fn names(self) -> &'static [&'static str] {
        match self {
            Self::Unix => &UNIX_NAMES,
            Self::Windows => &WINDOWS_NAMES,
        }
    }

    /// Whether `have`, a name of the host's env, is the variable `want`.
    pub(super) fn is_name(self, have: &OsStr, want: &str) -> bool {
        match self {
            Self::Unix => have == OsStr::new(want),
            Self::Windows => have.eq_ignore_ascii_case(want),
        }
    }

    /// Whether `dir` cannot be one entry of this platform's `PATH`: it holds the list's separator
    /// (a colon on Unix, a semicolon on Windows) or a double quote, which Windows quotes entries
    /// by and no folder of nika's needs. Decided here, on every OS, and not left to
    /// `std::env::join_paths`, which refuses a colon on Unix and only a quote on Windows (where a
    /// semicolon is quoted and accepted, so a folder holding one would pass as a single entry).
    pub(super) fn cannot_be_one_path_entry(self, dir: &Path) -> bool {
        let separator = match self {
            Self::Unix => ':',
            Self::Windows => ';',
        };
        // Both characters are ASCII, which a lossy conversion keeps as it is.
        let text = dir.as_os_str().to_string_lossy();
        text.contains(separator) || text.contains('"')
    }
}
