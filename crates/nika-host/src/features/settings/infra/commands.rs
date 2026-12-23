//! The commands read from Claude's folder, the project's and the plugins'. A scan is kept for
//! ten seconds for each project, and one scan at a time runs for it.

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use nika_claude::commands::{Places, Scan, order, scan};
use nika_claude::dirs::ClaudeDir;
use nika_kernel::ids::PluginName;
use nika_kernel::lru::Lru;
use nika_kernel::view::CommandRow;
use nika_platform::project_fs::ProjectRoot;
use nika_platform::user::Owner;

use crate::features::settings::domain::commands::CommandSource;
use crate::shared::clock::Clock;

/// How long a scan is used.
const FRESH: Duration = Duration::from_secs(10);
/// The most projects whose scan is kept.
const KEPT_MAX: NonZeroUsize = NonZeroUsize::MIN.saturating_add(49);

/// Scans the folders, those of the project in the given root among them.
type ScanFolders = Box<dyn Fn(Option<&Path>) -> Scan + Send + Sync>;

/// The last scan of one project, with the moment it was begun.
type Slot = Arc<Mutex<Option<(Instant, Arc<Scan>)>>>;

/// The commands of this machine.
pub(crate) struct ClaudeCommands {
    scan: ScanFolders,
    clock: Arc<dyn Clock>,
    kept: Mutex<Lru<Option<PathBuf>, Slot>>,
}

impl ClaudeCommands {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 15 of E3.2 wires `commands.list`")
    )]
    pub(crate) fn new(claude: ClaudeDir, owner: Owner, clock: Arc<dyn Clock>) -> Self {
        let folders = move |root: Option<&Path>| {
            // A project that cannot be read has no commands of its own.
            let project = root.and_then(|root| ProjectRoot::open(root, &owner).ok());
            let places = Places {
                claude: &claude,
                project: project.as_ref(),
            };
            scan(&places, &owner)
        };
        Self::over(Box::new(folders), clock)
    }

    fn over(scan: ScanFolders, clock: Arc<dyn Clock>) -> Self {
        Self {
            scan,
            clock,
            kept: Mutex::new(Lru::new(KEPT_MAX)),
        }
    }

    fn slot(&self, root: Option<&Path>) -> Slot {
        let key = root.map(Path::to_path_buf);
        let mut kept = locked(&self.kept);
        if let Some(slot) = kept.get(&key) {
            return Arc::clone(slot);
        }
        let slot = Slot::default();
        kept.insert(key, Arc::clone(&slot));
        slot
    }

    /// The scan of `root`: the kept one while it is fresh, else a new one. Who asks while one
    /// runs waits for it.
    fn scanned(&self, root: Option<&Path>) -> Arc<Scan> {
        let slot = self.slot(root);
        // A scan that panicked left the slot as it was before it.
        let mut last = locked(&slot);
        let now = self.clock.now();
        if let Some((begun, found)) = last.as_ref()
            && now.duration_since(*begun) < FRESH
        {
            return Arc::clone(found);
        }
        let found = Arc::new((self.scan)(root));
        *last = Some((now, Arc::clone(&found)));
        found
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl CommandSource for ClaudeCommands {
    fn list(&self, root: Option<&Path>, applied: &[PluginName]) -> Vec<CommandRow> {
        order(&self.scanned(root), applied)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use nika_platform::paths::real_path;
    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;
    use serde_json::json;

    use super::*;
    use crate::shared::clock::FakeClock;

    /// Claude's folder with a command of the user and one of the plugin `p@m`, and a project
    /// with a command of its own.
    struct Folders {
        _tmp: TempDir,
        claude: PathBuf,
        project: PathBuf,
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn folders() -> Folders {
        let tmp = TempDir::new().unwrap();
        let base = real_path(tmp.path()).unwrap();
        let (claude, project) = (base.join("claude"), base.join("demo"));
        let plugin = claude.join("plugins").join("cache").join("p");
        write(&claude.join("commands").join("mine.md"), "text");
        write(&plugin.join("commands").join("hi.md"), "text");
        let list = json!({"version": 2, "plugins": {
            "p@m": [{"scope": "user", "installPath": plugin}],
        }});
        write(
            &claude.join("plugins").join("installed_plugins.json"),
            &list.to_string(),
        );
        write(
            &project.join(".claude").join("commands").join("theirs.md"),
            "text",
        );
        Folders {
            _tmp: tmp,
            claude,
            project,
        }
    }

    fn source(folders: &Folders, clock: Arc<dyn Clock>) -> ClaudeCommands {
        let claude = ClaudeDir::at(folders.claude.clone());
        ClaudeCommands::new(claude, current_owner().unwrap(), clock)
    }

    /// [`source`], with a count of the scans and a hook that runs in each.
    fn counted(
        folders: &Folders,
        clock: Arc<dyn Clock>,
        in_scan: impl Fn(usize) + Send + Sync + 'static,
    ) -> (ClaudeCommands, Arc<AtomicUsize>) {
        let real = source(folders, clock.clone()).scan;
        let scans = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&scans);
        let scan = move |root: Option<&Path>| {
            in_scan(count.fetch_add(1, Ordering::SeqCst));
            real(root)
        };
        (ClaudeCommands::over(Box::new(scan), clock), scans)
    }

    /// The rows that are not built in, by name.
    fn own(rows: &[CommandRow]) -> Vec<&str> {
        rows.iter()
            .filter(|row| row.source != "builtin")
            .map(|row| row.name.as_str())
            .collect()
    }

    fn plugin() -> Vec<PluginName> {
        vec![PluginName::parse("p@m").unwrap()]
    }

    #[test]
    fn pos_the_rows_are_of_the_project_the_user_and_the_plugins_and_name_no_path() {
        let folders = folders();
        let source = source(&folders, Arc::new(FakeClock::new()));

        let rows = source.list(Some(&folders.project), &plugin());

        assert_eq!(own(&rows), ["theirs", "mine", "p:hi"]);
        let text = serde_json::to_string(&rows).unwrap();
        let base = folders.claude.parent().unwrap().to_str().unwrap();
        assert!(!text.contains(base), "{text}");
    }

    #[test]
    fn neg_a_project_that_cannot_be_read_has_no_rows_of_its_own() {
        let folders = folders();
        let source = source(&folders, Arc::new(FakeClock::new()));

        let rows = source.list(Some(&folders.project.join("gone")), &[]);

        assert_eq!(own(&rows), ["mine", "p:hi"]);
    }

    #[test]
    fn pos_a_scan_is_shared_and_kept_ten_seconds() {
        let folders = folders();
        let clock = Arc::new(FakeClock::new());
        // Long enough for the others to arrive while the first scan runs.
        let (source, scans) = counted(&folders, clock.clone(), |_| {
            thread::sleep(Duration::from_millis(50));
        });
        let root = Some(folders.project.as_path());
        let start = Barrier::new(8);

        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    source.list(root, &[])
                });
            }
        });
        assert_eq!(scans.load(Ordering::SeqCst), 1);

        clock.advance(Duration::from_millis(9_999));
        let unapplied = source.list(root, &[]);
        let applied = source.list(root, &plugin());
        assert_eq!(scans.load(Ordering::SeqCst), 1);
        assert_ne!(unapplied, applied);
        assert_eq!(unapplied.len(), applied.len());

        clock.advance(Duration::from_millis(1));
        source.list(root, &[]);
        assert_eq!(scans.load(Ordering::SeqCst), 2);

        source.list(None, &[]);
        assert_eq!(scans.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn neg_a_scan_that_panics_neither_blocks_nor_spoils_the_next() {
        let folders = folders();
        let (source, scans) = counted(&folders, Arc::new(FakeClock::new()), |turn| {
            assert_ne!(turn, 0, "the first scan fails");
        });

        let first = thread::scope(|scope| scope.spawn(|| source.list(None, &[])).join());
        let second = source.list(None, &[]);

        assert!(first.is_err());
        assert_eq!(own(&second), ["mine", "p:hi"]);
        assert_eq!(scans.load(Ordering::SeqCst), 2);
    }
}
