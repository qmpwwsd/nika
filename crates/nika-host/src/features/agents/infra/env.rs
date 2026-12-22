//! The adapters of the two ports of `domain`: the link to `nika` an agent runs ([`RunBinNika`],
//! S12) and the env it starts in ([`BaseListEnv`], 10.3 Q1), with the function that puts the
//! agent's folder first in its `PATH` ([`agent_env`]).

use std::ffi::{OsStr, OsString};
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::io;
use std::iter;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::{Arc, Mutex, PoisonError};

use nika_platform::paths::Paths;
#[cfg(windows)]
use nika_platform::paths::real_path;
#[cfg(unix)]
use nika_platform::private_fs::{FsError, ensure_private_dir};
#[cfg(unix)]
use nika_platform::rand::random_bytes;
use nika_platform::trust::Untrusted;
use nika_platform::trust::trusted_chain;
use nika_platform::user::Owner;

use crate::features::agents::domain::{
    AgentBin, AgentBinPaths, AgentEnv, AgentEnvBuilder, BinRefused, EnvRefused,
};
#[cfg(unix)]
use crate::shared::log::LogEvent;

/// The folder below the run folder that holds the link, and the link's name.
#[cfg(unix)]
const BIN_DIR: &str = "bin";

/// The name of the link, which is what an agent runs.
#[cfg(unix)]
const LINK_NAME: &str = "nika";

/// The variable that names the folders programs are looked for in.
const PATH: &str = "PATH";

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

/// The `TERM` an agent's terminal has: the one the PTY emulates.
const TERM_VALUE: &str = "xterm-256color";

/// The `SHELL` of an agent when the host has none.
const DEFAULT_SHELL: &str = "/bin/sh";

/// The variable that must be in a Windows env: a process started without it fails (os error 87).
const SYSTEM_ROOT: &str = "SystemRoot";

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
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Unix => &UNIX_NAMES,
            Self::Windows => &WINDOWS_NAMES,
        }
    }

    /// Whether `have`, a name of the host's env, is the variable `want`.
    fn is_name(self, have: &OsStr, want: &str) -> bool {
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
    fn cannot_be_one_path_entry(self, dir: &Path) -> bool {
        let separator = match self {
            Self::Unix => ':',
            Self::Windows => ';',
        };
        // Both characters are ASCII, which a lossy conversion keeps as it is.
        let text = dir.as_os_str().to_string_lossy();
        text.contains(separator) || text.contains('"')
    }
}

/// The env an agent starts in, built from the host's own (10.3 Q1).
#[derive(Debug, Clone)]
pub(crate) struct BaseListEnv {
    base: Vec<(OsString, OsString)>,
}

impl BaseListEnv {
    /// Builds the list for `platform` from the host's env `host`, which the caller reads once.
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

/// The env of an agent: a base list with the folder of `nika` first in its `PATH`
/// ([`agent_env`]). When the base list could not be made, it holds why, and every build says so.
#[derive(Debug, Clone)]
pub(crate) struct PathedEnv {
    base: Result<BaseListEnv, EnvRefused>,
}

impl PathedEnv {
    /// The env that starts from `base`.
    #[cfg(test)]
    pub(crate) const fn new(base: BaseListEnv) -> Self {
        Self { base: Ok(base) }
    }

    /// The env that starts from the list of this process's own env and account. A list that
    /// cannot be made (a Windows env without `SystemRoot`) is kept as the refusal of every build,
    /// so the host still runs and only the start of an agent fails.
    pub(crate) fn of_process() -> Self {
        Self {
            base: BaseListEnv::from_process(),
        }
    }
}

impl AgentEnvBuilder for PathedEnv {
    fn build(&self, path_dir: &Path) -> Result<Vec<(OsString, OsString)>, EnvRefused> {
        match &self.base {
            Ok(base) => agent_env(base.base(), path_dir),
            Err(why) => Err(why.clone()),
        }
    }
}

/// `value` is the name of the account: not empty, and the same as `account`, which is known.
fn is_account(value: &OsStr, account: Option<&str>) -> bool {
    account.is_some_and(|account| !account.is_empty() && value == OsStr::new(account))
}

/// `base` with `PATH` set to `path_dir` first, then the entries of the base's own `PATH`, joined
/// with the OS's separator. An empty entry, which means the current folder (the project's), is
/// not kept. A base without `PATH` gets one that is `path_dir` alone. Everything else stays as it
/// is, in its place.
///
/// # Errors
///
/// [`EnvRefused::PathDir`] when `path_dir` is empty, is not an absolute path (a `PATH` entry that
/// is relative is looked up in the current folder) or holds the platform's separator or a double
/// quote, so that it cannot be one entry. Nothing is sent then, and never a `PATH` without the
/// folder.
pub(crate) fn agent_env(
    base: Vec<(OsString, OsString)>,
    path_dir: &Path,
) -> Result<Vec<(OsString, OsString)>, EnvRefused> {
    agent_env_on(Platform::current(), base, path_dir)
}

/// [`agent_env`] for `platform`: it decides which names are `PATH`.
pub(crate) fn agent_env_on(
    platform: Platform,
    base: Vec<(OsString, OsString)>,
    path_dir: &Path,
) -> Result<Vec<(OsString, OsString)>, EnvRefused> {
    if !path_dir.is_absolute() || platform.cannot_be_one_path_entry(path_dir) {
        return Err(EnvRefused::PathDir);
    }
    let own = base
        .iter()
        .find(|(name, _)| platform.is_name(name, PATH))
        .map(|(_, value)| value);
    let kept = own
        .into_iter()
        .flat_map(|value| std::env::split_paths(value))
        .filter(|entry| !entry.as_os_str().is_empty());
    let entries: Vec<PathBuf> = iter::once(path_dir.to_path_buf()).chain(kept).collect();
    let joined = std::env::join_paths(entries).map_err(|_| EnvRefused::PathDir)?;

    // `PATH` takes the place of the base's first, and a second one (another case on Windows) goes.
    let mut env = Vec::with_capacity(base.len() + 1);
    let mut set = false;
    for (name, value) in base {
        if !platform.is_name(&name, PATH) {
            env.push((name, value));
        } else if !set {
            env.push((OsString::from(PATH), joined.clone()));
            set = true;
        }
    }
    if !set {
        env.push((OsString::from(PATH), joined));
    }
    Ok(env)
}

/// The check of the chain above a path, which tests replace.
#[cfg(unix)]
type TrustCheck = fn(&Path, &Owner) -> Result<(), Untrusted>;

/// Where the adapter says what it swept out of the folder (Unix: Windows has no folder of links).
#[cfg(unix)]
pub(crate) type BinLog = Arc<dyn Fn(LogEvent) + Send + Sync>;

/// The adapter of [`AgentBin`] (S12). Unix: `<state>/run/bin/nika` is a link to the program of
/// this host, in a folder of its own that holds nothing else (T5-8, S5), and an agent gets that
/// folder first in its `PATH`. The program and the folder must have a trusted chain, else no path
/// is given and the spawn is refused. Windows: the program itself at its real path, under the
/// same rule, and the agent gets its folder.
pub(crate) struct RunBinNika {
    /// nika's folders: the folder of the link is below `run`.
    #[cfg(unix)]
    paths: Paths,
    /// The path of the program this host runs. Its real path is what is checked and handed on
    /// (Unix: linked to), so a link here is resolved, not handed on.
    own_exe: PathBuf,
    /// The user the host runs as.
    owner: Owner,
    /// What decides whether a chain is trusted.
    #[cfg(unix)]
    trust: TrustCheck,
    /// Held while the link is made and the folder is swept, so the sweep of one spawn never
    /// removes the temporary link another is about to rename into place.
    #[cfg(unix)]
    one_at_a_time: Mutex<()>,
    /// Told how much a sweep removed.
    #[cfg(unix)]
    log: BinLog,
}

impl std::fmt::Debug for RunBinNika {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunBinNika")
            .field("own_exe", &self.own_exe)
            .finish_non_exhaustive()
    }
}

impl RunBinNika {
    /// `own_exe` is the path of the program this host runs; `owner` is the user it runs as.
    pub(crate) fn new(paths: Paths, own_exe: PathBuf, owner: Owner) -> Self {
        #[cfg(unix)]
        {
            Self {
                paths,
                own_exe,
                owner,
                trust: trusted_chain,
                one_at_a_time: Mutex::new(()),
                log: Arc::new(|_| {}),
            }
        }
        #[cfg(windows)]
        {
            // Windows has no link: nika's folders are not used.
            drop(paths);
            Self { own_exe, owner }
        }
    }

    /// The same adapter that tells `log` what a sweep of the folder removed.
    #[cfg(unix)]
    pub(crate) fn with_log(self, log: BinLog) -> Self {
        Self { log, ..self }
    }

    /// The same adapter with another check of the chain, for tests.
    #[cfg(all(unix, test))]
    pub(crate) fn with_trust(self, trust: TrustCheck) -> Self {
        Self { trust, ..self }
    }

    /// Checks the program and the folder, then makes the link point to the program.
    ///
    /// Both are checked and used as they are on disk (links resolved), never as given: the check
    /// judges the real path, so a link in the given path, in a folder others can write, would be
    /// judged by its target and could be swapped afterwards. The link points to the real program,
    /// and the agent is handed the real folder and the link in it, so no such link is on its way.
    #[cfg(unix)]
    fn link_paths(&self) -> Result<AgentBinPaths, BinRefused> {
        // A program that does not resolve is not trusted. Nothing is made before it is checked.
        let own_exe = fs::canonicalize(&self.own_exe)
            .map_err(|_| BinRefused::Untrusted(self.own_exe.clone()))?;
        (self.trust)(&own_exe, &self.owner)?;
        let given = self.paths.run.join(BIN_DIR);
        ensure_private_dir(&given, &self.owner).map_err(|error| refusal_of(error, &given))?;
        let path_dir = fs::canonicalize(&given).map_err(|error| BinRefused::Io(error.kind()))?;
        // The folder is checked, not the link: the link's real path is the program's again.
        (self.trust)(&path_dir, &self.owner)?;
        let nika = path_dir.join(LINK_NAME);
        // A poisoned lock guards nothing that a panic could have left half done: the folder is
        // what is on disk.
        let _one = self
            .one_at_a_time
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        point_link_to(&nika, &own_exe)?;
        let swept = sweep_strays(&path_dir)?;
        if swept != Swept::default() {
            (self.log)(LogEvent::RunBinSwept {
                removed: swept.removed,
                left: swept.left,
            });
        }
        Ok(AgentBinPaths { path_dir, nika })
    }

    /// Checks the real path of the program and gives it, with its folder. The path as given may
    /// lead through a junction that someone else can point elsewhere afterwards, so it is never
    /// handed on.
    #[cfg(windows)]
    fn real_exe_paths(&self) -> Result<AgentBinPaths, BinRefused> {
        let real =
            real_path(&self.own_exe).map_err(|_| BinRefused::Untrusted(self.own_exe.clone()))?;
        trusted_chain(&real, &self.owner)?;
        exe_folder_paths(&real)
    }
}

impl AgentBin for RunBinNika {
    fn paths(&self) -> Result<AgentBinPaths, BinRefused> {
        #[cfg(unix)]
        {
            self.link_paths()
        }
        #[cfg(windows)]
        {
            self.real_exe_paths()
        }
    }
}

/// The paths where there is no link: the folder of the program and the program itself.
#[cfg(any(windows, test))]
fn exe_folder_paths(own_exe: &Path) -> Result<AgentBinPaths, BinRefused> {
    let folder = own_exe
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .ok_or_else(|| BinRefused::Untrusted(own_exe.to_path_buf()))?;
    Ok(AgentBinPaths {
        path_dir: folder.to_path_buf(),
        nika: own_exe.to_path_buf(),
    })
}

impl From<Untrusted> for BinRefused {
    fn from(untrusted: Untrusted) -> Self {
        let Untrusted::Folder(folder) = untrusted;
        Self::Untrusted(folder)
    }
}

/// What a refusal of the private folder `folder` means: a folder that is not the user's own, is
/// open to others, is outside where it should be or is not a folder is untrusted, anything else
/// is an error.
#[cfg(unix)]
fn refusal_of(error: FsError, folder: &Path) -> BinRefused {
    match error {
        FsError::Link
        | FsError::ForeignOwner
        | FsError::NotADir
        | FsError::NotRegular
        | FsError::LooseMode
        | FsError::Escaped => BinRefused::Untrusted(folder.to_path_buf()),
        FsError::BadName => BinRefused::Io(io::ErrorKind::InvalidInput),
        FsError::Io(kind) => BinRefused::Io(kind),
        FsError::TooLarge | FsError::Exists => BinRefused::Io(io::ErrorKind::Other),
    }
}

/// What a sweep of the folder did: the files and links it unlinked, and the entries of any other
/// kind it left alone.
#[cfg(unix)]
#[derive(Debug, Default, PartialEq, Eq)]
struct Swept {
    removed: u32,
    left: u32,
}

/// Unlinks everything in `folder` but the link, so the folder an agent's `PATH` starts with holds
/// one entry (T5-8, S5). A file, a link or a temporary link a spawn that died left is unlinked,
/// and a link is never followed (`DirEntry::file_type` does not). Anything else (a folder, a pipe,
/// a socket) cannot stand in for a command by its name and may not be nika's to delete: it stays
/// and is counted. A folder that cannot be read, or an entry that cannot be unlinked, refuses the
/// spawn, since what stayed would sit first on the agent's `PATH`.
#[cfg(unix)]
fn sweep_strays(folder: &Path) -> Result<Swept, BinRefused> {
    let io = |error: io::Error| BinRefused::Io(error.kind());
    let mut swept = Swept::default();
    for entry in fs::read_dir(folder).map_err(io)? {
        let entry = entry.map_err(io)?;
        if entry.file_name() == OsStr::new(LINK_NAME) {
            continue;
        }
        let kind = entry.file_type().map_err(io)?;
        if kind.is_file() || kind.is_symlink() {
            match fs::remove_file(entry.path()) {
                Ok(()) => swept.removed = swept.removed.saturating_add(1),
                // Gone already: nothing is left to shadow a command.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(io(error)),
            }
        } else {
            swept.left = swept.left.saturating_add(1);
        }
    }
    Ok(swept)
}

/// Makes `link` a symbolic link to `target`: left as it is when it already points there, else a
/// new link is made beside it under a name of its own and renamed over it, so a spawn that runs
/// at the same time never finds the link missing. A folder in its place stays, and the refusal
/// is the OS's.
#[cfg(unix)]
fn point_link_to(link: &Path, target: &Path) -> Result<(), BinRefused> {
    if fs::read_link(link).is_ok_and(|current| current == target) {
        return Ok(());
    }
    let suffix = random_bytes::<8>().map_err(|error| BinRefused::Io(error.kind()))?;
    let temp = link.with_file_name(format!(
        ".{LINK_NAME}.{:016x}.tmp",
        u64::from_be_bytes(suffix)
    ));
    symlink(target, &temp).map_err(|error| BinRefused::Io(error.kind()))?;
    fs::rename(&temp, link).map_err(|error| {
        // A temp link left behind would be a second entry of the folder.
        let _ = fs::remove_file(&temp);
        BinRefused::Io(error.kind())
    })
}

#[cfg(test)]
mod tests;
