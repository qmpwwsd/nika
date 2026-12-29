//! The link to `nika` an agent runs ([`RunBinNika`], S12).

#[cfg(unix)]
use std::ffi::OsStr;
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::io;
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

use crate::features::agents::domain::{AgentBin, AgentBinPaths, BinRefused};
#[cfg(unix)]
use crate::shared::log::LogEvent;

/// The folder below the run folder that holds the link, and the link's name.
#[cfg(unix)]
const BIN_DIR: &str = "bin";

/// The name of the link, which is what an agent runs.
#[cfg(unix)]
const LINK_NAME: &str = "nika";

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
pub(super) fn exe_folder_paths(own_exe: &Path) -> Result<AgentBinPaths, BinRefused> {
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
pub(super) fn refusal_of(error: FsError, folder: &Path) -> BinRefused {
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
pub(super) struct Swept {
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
pub(super) fn sweep_strays(folder: &Path) -> Result<Swept, BinRefused> {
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
