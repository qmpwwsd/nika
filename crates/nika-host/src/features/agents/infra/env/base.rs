//! The base list of an agent's env ([`BaseListEnv`], 10.3 Q1).

use std::ffi::{OsStr, OsString};
use std::path::Path;

use super::names::Platform;
use crate::features::agents::domain::{AgentEnv, EnvRefused};

/// The `TERM` an agent's terminal has: the one the PTY emulates.
const TERM_VALUE: &str = "xterm-256color";

/// The `SHELL` of an agent when the host has none.
const DEFAULT_SHELL: &str = "/bin/sh";

/// The variable that must be in a Windows env: a process started without it fails (os error 87).
const SYSTEM_ROOT: &str = "SystemRoot";

/// The env an agent starts in, built from the host's own (10.3 Q1).
#[derive(Debug, Clone)]
pub(crate) struct BaseListEnv {
    base: Vec<(OsString, OsString)>,
}

impl BaseListEnv {
    /// Builds the list for `platform` from the host's env `host`, which the caller reads once.
    /// `HOME` is passed only when it is an absolute path, else it is left out, and never filled
    /// in.
    /// `account` is the name of the user the host runs as (Unix), which `USER` and `LOGNAME` must
    /// equal to be passed; the host's value is never replaced by it.
    ///
    /// # Errors
    ///
    /// [`EnvRefused::NoSystemRoot`] for a Windows env without a `SystemRoot`: a process started
    /// without it fails, so no list is made.
    pub(crate) fn new(
        platform: Platform,
        host: &[(OsString, OsString)],
        account: Option<&str>,
    ) -> Result<Self, EnvRefused> {
        let mut base = Vec::new();
        for name in platform.names() {
            let from_host = host
                .iter()
                .find(|(have, _)| platform.is_name(have, name))
                .map(|(_, value)| value);
            let value = match *name {
                "HOME" => from_host
                    .filter(|value| Path::new(value).is_absolute())
                    .cloned(),
                "USER" | "LOGNAME" => from_host
                    .filter(|value| is_account(value, account))
                    .cloned(),
                "SHELL" => Some(
                    from_host
                        .filter(|value| !value.is_empty())
                        .cloned()
                        .unwrap_or_else(|| OsString::from(DEFAULT_SHELL)),
                ),
                "TERM" => Some(OsString::from(TERM_VALUE)),
                _ => from_host.cloned(),
            };
            base.extend(value.map(|value| (OsString::from(*name), value)));
        }
        let has_system_root = base
            .iter()
            .any(|(name, value)| name == SYSTEM_ROOT && !value.is_empty());
        if platform == Platform::Windows && !has_system_root {
            return Err(EnvRefused::NoSystemRoot);
        }
        Ok(Self { base })
    }

    /// The list of this process's env and account: what the host runs with.
    ///
    /// # Errors
    ///
    /// As [`new`](Self::new).
    pub(crate) fn from_process() -> Result<Self, EnvRefused> {
        let host: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        #[cfg(unix)]
        let account = nika_platform::user::account_name();
        #[cfg(not(unix))]
        let account: Option<String> = None;
        Self::new(Platform::current(), &host, account.as_deref())
    }
}

impl AgentEnv for BaseListEnv {
    fn base(&self) -> Vec<(OsString, OsString)> {
        self.base.clone()
    }
}

/// `value` is the name of the account: not empty, and the same as `account`, which is known.
fn is_account(value: &OsStr, account: Option<&str>) -> bool {
    account.is_some_and(|account| !account.is_empty() && value == OsStr::new(account))
}
