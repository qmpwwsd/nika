//! The host's claim on being the one host of its state folder (S10): the private folders,
//! `host.lock`, the endpoint, `host.json`, and a watcher that takes again what was moved away.
//! Dropping the claim removes the files that are still its own.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nika_kernel::proto::Proto;
#[cfg(windows)]
use nika_platform::channel::bind_pipe_with_fallback;
use nika_platform::channel::{ChannelError, Endpoint, Listener, ServerCheck, forget_pipe_name};
use nika_platform::lock::FileLock;
use nika_platform::paths::Paths;
use nika_platform::private_fs::{
    FileId, FsError, ensure_private_dir, file_identity, read_private_bounded, write_private_atomic,
};
use nika_platform::procinfo::{ProcStart, start_time};
use nika_platform::user::{Owner, current_owner};
use serde::{Deserialize, Serialize};

use crate::HostError;

/// The single-instance lock, in the run folder.
const LOCK_FILE: &str = "host.lock";

/// Where the host says, for information, who and where it is.
const HOST_JSON: &str = "host.json";

/// The most bytes of `host.json` that are read; a longer file is not one a host wrote.
const MAX_HOST_JSON: u64 = 4 * 1024;

/// What `host.json` holds.
#[derive(Serialize)]
struct Record {
    pid: u32,
    start: u64,
    version: &'static str,
    proto: Proto,
    endpoint: String,
}

/// What a claim reads of another host's `host.json`.
#[derive(Deserialize)]
struct Named {
    pid: u32,
    start: u64,
}

/// Something the watcher took again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Notice {
    /// The socket or the lock file at its path was not the host's any more.
    Rebound {
        /// `"socket"` or `"lock"`.
        #[cfg_attr(not(test), allow(dead_code, reason = "E1.3 logs which of the two"))]
        what: &'static str,
    },
}

/// Where notices go.
pub(crate) type NoticeSink = Arc<dyn Fn(Notice) + Send + Sync>;

/// What the watcher tells the host.
#[derive(Debug)]
pub(crate) enum Change {
    /// The socket was bound again: serve this listener too.
    Rebound(Arc<Listener>),
    /// Another holder has the lock file that is now at the path.
    Replaced,
    /// The claim cannot be held.
    Failed(HostError),
}

/// The rest of a claim: what `host.json` announces and how the claim is watched.
pub(crate) struct Terms {
    pub(crate) proto: Proto,
    pub(crate) check_every: Duration,
    pub(crate) changes: Box<dyn Fn(Change) + Send>,
}

/// A held claim. A thread watches the lock and the socket; dropping the claim stops it, which
/// removes the files that are still the claim's and lets go of the lock.
pub(crate) struct Instance {
    listener: Arc<Listener>,
    stop: Option<Sender<()>>,
    watcher: Option<JoinHandle<()>>,
}

impl Instance {
    /// Claims the host's place for `paths` and listens at `endpoint`. `None` means another host
    /// has it: it holds the lock, or `host.json` names it and `check` says it runs.
    ///
    /// # Errors
    ///
    /// A folder that is a link or another user's, a path that cannot be read or written, or an
    /// endpoint that cannot be bound.
    pub(crate) fn claim(
        paths: &Paths,
        endpoint: &Endpoint,
        check: &dyn ServerCheck,
        notice: NoticeSink,
        terms: Terms,
    ) -> Result<Option<Self>, HostError> {
        let owner = current_owner().map_err(FsError::from)?;
        let folders = private_folders(paths, endpoint);
        for folder in &folders {
            ensure_private_dir(folder, &owner)?;
        }
        let lock_path = paths.run.join(LOCK_FILE);
        let Some(lock) = FileLock::try_acquire(&lock_path, &owner)? else {
            return Ok(None);
        };
        if names_a_live_host(&paths.run.join(HOST_JSON), check, &owner) {
            return Ok(None);
        }
        let (listener, name) = bind(endpoint, &paths.run, &owner)?;
        // From here on the claim holds files, and dropping it removes them.
        let mut held = Held {
            owner,
            folders,
            lock_path,
            lock,
            socket: socket_of(endpoint, &listener),
            host_json: None,
            pipe_record: own_suffix(endpoint, &name).map(|name| (paths.run.clone(), name)),
        };
        held.host_json = write_host_json(&paths.run, terms.proto, name, &held.owner)?;
        Self::watched(held, listener, notice, terms).map(Some)
    }

    /// Starts the watcher over `held`.
    fn watched(
        held: Held,
        listener: Listener,
        notice: NoticeSink,
        terms: Terms,
    ) -> Result<Self, HostError> {
        let (stop, stopped) = mpsc::channel();
        let watcher = thread::Builder::new()
            .name("nika-host-watch".to_owned())
            .spawn(move || held.watch(&terms, &notice, &stopped))
            .map_err(|e| HostError::Channel(e.kind()))?;
        Ok(Self {
            listener: Arc::new(listener),
            stop: Some(stop),
            watcher: Some(watcher),
        })
    }

    /// The listener bound by the claim.
    pub(crate) fn listener(&self) -> Arc<Listener> {
        Arc::clone(&self.listener)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(watcher) = self.watcher.take() {
            // A watcher that panicked has dropped what it held: there is nothing left to do.
            let _ = watcher.join();
        }
    }
}

/// What the claim holds. It lives on the watcher's thread.
struct Held {
    owner: Owner,
    /// The folders the claim is in, which have to stay as they are.
    folders: Vec<PathBuf>,
    lock_path: PathBuf,
    lock: FileLock,
    /// The socket's path and the file the listener made there; `None` for a pipe.
    socket: Option<(PathBuf, FileId)>,
    host_json: Option<(PathBuf, FileId)>,
    /// The run folder and the pipe name the host had to take and recorded there; `None` for the
    /// base name and for a socket.
    pipe_record: Option<(PathBuf, String)>,
}

/// The name the host that asked for `endpoint` and got `name` has recorded in `pipe.name`: only
/// a pipe can get another name than asked for (S19).
fn own_suffix(endpoint: &Endpoint, name: &str) -> Option<String> {
    match endpoint {
        Endpoint::Pipe(base) if base != name => Some(name.to_owned()),
        Endpoint::Pipe(_) | Endpoint::Unix(_) => None,
    }
}

impl Held {
    /// Looks at the lock and the socket every `check_every` until the claim is dropped, or until
    /// the claim cannot be held.
    fn watch(mut self, terms: &Terms, notice: &NoticeSink, stopped: &Receiver<()>) {
        while stopped.recv_timeout(terms.check_every) == Err(RecvTimeoutError::Timeout) {
            match self.look(notice) {
                Ok(Some(listener)) => (terms.changes)(Change::Rebound(Arc::new(listener))),
                Ok(None) => {}
                Err(end) => {
                    (terms.changes)(end);
                    return;
                }
            }
        }
    }

    /// One look at the lock, then at the socket. Gives the new listener when the socket was bound
    /// again; `Err` says why the claim ends.
    fn look(&mut self, notice: &NoticeSink) -> Result<Option<Listener>, Change> {
        self.look_at_lock(notice)?;
        self.look_at_socket(notice)
    }

    /// Takes the lock of the file now at the lock's path, when that is not the file held.
    fn look_at_lock(&mut self, notice: &NoticeSink) -> Result<(), Change> {
        if names(&self.lock_path, self.lock.identity().ok()) {
            return Ok(());
        }
        self.check_folders()?;
        match FileLock::try_acquire(&self.lock_path, &self.owner) {
            Ok(Some(lock)) => {
                self.lock = lock;
                notice(Notice::Rebound { what: "lock" });
                Ok(())
            }
            Ok(None) => Err(Change::Replaced),
            Err(e) => Err(Change::Failed(e.into())),
        }
    }

    /// Binds the socket again when the file at its path is not the one the listener made.
    fn look_at_socket(&mut self, notice: &NoticeSink) -> Result<Option<Listener>, Change> {
        let Some((path, id)) = self.socket.clone() else {
            return Ok(None);
        };
        if names(&path, Some(id)) {
            return Ok(None);
        }
        self.check_folders()?;
        let endpoint = Endpoint::Unix(path);
        let listener = Listener::bind(&endpoint).map_err(|e| Change::Failed(channel(e)))?;
        self.socket = socket_of(&endpoint, &listener);
        notice(Notice::Rebound { what: "socket" });
        Ok(Some(listener))
    }

    /// The folders as they were: a missing or a linked one ends the claim, and is never made
    /// again.
    fn check_folders(&self) -> Result<(), Change> {
        self.folders
            .iter()
            .try_for_each(|folder| {
                file_identity(folder)?;
                ensure_private_dir(folder, &self.owner)
            })
            .map_err(|e| Change::Failed(e.into()))
    }
}

impl Drop for Held {
    /// Removes the socket, `host.json` and the recorded pipe name when they are still the
    /// claim's. The lock goes after, with the field.
    fn drop(&mut self) {
        if let Some((run, name)) = &self.pipe_record {
            forget_pipe_name(run, name, &self.owner);
        }
        for (path, id) in [&self.socket, &self.host_json].into_iter().flatten() {
            if names(path, Some(*id)) {
                // Best effort: `drop` cannot report, and the next host removes a stale socket.
                let _ = fs::remove_file(path);
            }
        }
    }
}

/// Whether `path` names the file `id`. A path that cannot be read names no file.
fn names(path: &Path, id: Option<FileId>) -> bool {
    id.is_some() && file_identity(path).ok() == id
}

/// The folders the claim makes private: the state folder, the run folder, and the folder of the
/// socket when that is another one (the fallback for a long path).
fn private_folders(paths: &Paths, endpoint: &Endpoint) -> Vec<PathBuf> {
    let mut folders = vec![paths.state.clone(), paths.run.clone()];
    if let Endpoint::Unix(socket) = endpoint {
        let parent = socket.parent().filter(|parent| *parent != paths.run);
        folders.extend(parent.map(Path::to_path_buf));
    }
    folders
}

/// Whether `host.json` names a nika host that runs now. A file that is missing, a link, too big or
/// no record counts as none, as does a check that fails.
fn names_a_live_host(path: &Path, check: &dyn ServerCheck, owner: &Owner) -> bool {
    read_private_bounded(path, MAX_HOST_JSON, owner)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Named>(&bytes).ok())
        .is_some_and(|named| {
            matches!(
                check.is_live_host(named.pid, ProcStart(named.start)),
                Ok(true)
            )
        })
}

/// Binds `endpoint` and says what `host.json` calls it. A Windows base name that is taken gets a
/// suffix, which is kept in the run folder.
#[cfg(windows)]
fn bind(endpoint: &Endpoint, run: &Path, owner: &Owner) -> Result<(Listener, String), HostError> {
    match endpoint {
        Endpoint::Pipe(base) => bind_pipe_with_fallback(base, run, owner).map_err(channel),
        Endpoint::Unix(_) => Err(channel(ChannelError::Unsupported)),
    }
}

/// Binds `endpoint` and says what `host.json` calls it: the socket's path.
#[cfg(not(windows))]
fn bind(endpoint: &Endpoint, _run: &Path, _owner: &Owner) -> Result<(Listener, String), HostError> {
    let listener = Listener::bind(endpoint).map_err(channel)?;
    let name = match endpoint {
        Endpoint::Unix(path) => path.to_string_lossy().into_owned(),
        Endpoint::Pipe(name) => name.clone(),
    };
    Ok((listener, name))
}

/// The socket's path and the file the listener made there; `None` where there is no file.
fn socket_of(endpoint: &Endpoint, listener: &Listener) -> Option<(PathBuf, FileId)> {
    let Endpoint::Unix(path) = endpoint else {
        return None;
    };
    listener.local_identity().map(|id| (path.clone(), id))
}

/// Writes `host.json`, which tells clients where the host is, and gives its identity.
fn write_host_json(
    run: &Path,
    proto: Proto,
    endpoint: String,
    owner: &Owner,
) -> Result<Option<(PathBuf, FileId)>, HostError> {
    let pid = std::process::id();
    let start = start_time(pid).map_err(|_| FsError::Io(io::ErrorKind::Other))?;
    let record = Record {
        pid,
        start: start.0,
        version: env!("CARGO_PKG_VERSION"),
        proto,
        endpoint,
    };
    let json = serde_json::to_vec(&record).map_err(|_| FsError::Io(io::ErrorKind::InvalidData))?;
    write_private_atomic(run, HOST_JSON, &json, owner)?;
    let path = run.join(HOST_JSON);
    Ok(file_identity(&path).ok().map(|id| (path, id)))
}

/// The host error for a channel that cannot be used.
fn channel(error: ChannelError) -> HostError {
    HostError::Channel(match error {
        ChannelError::Io(kind) | ChannelError::Peer(kind) => kind,
        ChannelError::NotASocketPath => io::ErrorKind::AlreadyExists,
        ChannelError::Unsupported => io::ErrorKind::Unsupported,
        ChannelError::NotRunning => io::ErrorKind::NotFound,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::mpsc::{self, Receiver};

    use nika_kernel::proto::PROTO;
    use nika_platform::channel::FakeServerCheck;
    use nika_platform::lock::FileLock;
    use nika_platform::private_fs::{ensure_private_dir, write_private_atomic};
    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;
    use serde_json::{Value, json};

    use super::*;

    /// The longest a test waits for the watcher.
    const WAIT: Duration = Duration::from_secs(5);

    /// A claim in a temp folder of its own, and what it reports.
    struct Setup {
        _tmp: TempDir,
        paths: Paths,
        endpoint: Endpoint,
    }

    struct Watched {
        instance: Option<Instance>,
        notices: Receiver<Notice>,
        changes: Receiver<Change>,
    }

    impl Setup {
        fn new() -> Self {
            let tmp = TempDir::new().unwrap();
            let state = tmp.path().join("s");
            let run = state.join("run");
            let endpoint = if cfg!(windows) {
                let name = tmp
                    .path()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                Endpoint::Pipe(format!(r"\\.\pipe\nika-test-instance-{name}"))
            } else {
                Endpoint::Unix(run.join("host.sock"))
            };
            Self {
                paths: Paths {
                    config: tmp.path().join("c"),
                    state,
                    run,
                },
                endpoint,
                _tmp: tmp,
            }
        }

        fn file(&self, name: &str) -> PathBuf {
            self.paths.run.join(name)
        }

        fn claim(&self, live: &[u32]) -> Watched {
            let (notice_in, notices) = mpsc::channel();
            let (change_in, changes) = mpsc::channel();
            let check = FakeServerCheck {
                allowed: live.to_vec(),
            };
            let sink: NoticeSink = Arc::new(move |notice| {
                let _ = notice_in.send(notice);
            });
            let terms = Terms {
                proto: PROTO,
                check_every: Duration::from_millis(20),
                changes: Box::new(move |change| drop(change_in.send(change))),
            };
            let instance =
                Instance::claim(&self.paths, &self.endpoint, &check, sink, terms).unwrap();
            Watched {
                instance,
                notices,
                changes,
            }
        }

        /// Puts `bytes` where the claim looks for another host's record.
        fn leave_host_json(&self, bytes: &[u8]) {
            let owner = current_owner().unwrap();
            ensure_private_dir(&self.paths.run, &owner).unwrap();
            write_private_atomic(&self.paths.run, "host.json", bytes, &owner).unwrap();
        }
    }

    #[test]
    fn pos_claim_writes_host_json_and_drop_removes_its_files() {
        let setup = Setup::new();
        let watched = setup.claim(&[]);
        assert!(watched.instance.is_some());
        let record: Value =
            serde_json::from_slice(&fs::read(setup.file("host.json")).unwrap()).unwrap();
        assert_eq!(record["pid"], json!(std::process::id()));
        assert_eq!(record["proto"], json!([1, 0]));
        drop(watched);
        assert!(!setup.file("host.json").exists());
        assert!(!setup.file("host.sock").exists());
        // The lock is free again.
        let owner = current_owner().unwrap();
        let lock = FileLock::try_acquire(&setup.file("host.lock"), &owner).unwrap();
        assert!(lock.is_some());
    }

    #[test]
    fn neg_claim_gives_none_while_host_json_names_a_live_host() {
        let setup = Setup::new();
        let record = br#"{"pid": 4242, "start": 7}"#;
        setup.leave_host_json(record);
        assert!(setup.claim(&[4242]).instance.is_none());
        assert_eq!(fs::read(setup.file("host.json")).unwrap(), record);
        assert!(!setup.file("host.sock").exists());
    }

    #[test]
    fn pos_claim_goes_on_over_a_host_json_that_names_no_live_host() {
        let oversize = format!(
            r#"{{"pid": 4242, "start": 7, "x": "{}"}}"#,
            "a".repeat(5000)
        );
        for bytes in ["not json", "{}", r#"{"pid": 4242, "start": 7}"#, &oversize] {
            let setup = Setup::new();
            setup.leave_host_json(bytes.as_bytes());
            // Only the oversize record names a pid the check would call alive.
            let live: &[u32] = if bytes.len() > 4096 { &[4242] } else { &[] };
            assert!(setup.claim(live).instance.is_some(), "{bytes:.40}");
        }
    }

    #[test]
    fn neg_drop_leaves_a_host_json_that_is_not_its_own() {
        let setup = Setup::new();
        let watched = setup.claim(&[]);
        setup.leave_host_json(b"another host's");
        drop(watched);
        assert_eq!(
            fs::read(setup.file("host.json")).unwrap(),
            b"another host's"
        );
    }

    #[test]
    fn pos_a_moved_lock_and_socket_are_taken_again_and_reported() {
        let setup = Setup::new();
        let watched = setup.claim(&[]);
        fs::rename(setup.file("host.lock"), setup.file("old.lock")).unwrap();
        let notice = watched.notices.recv_timeout(WAIT).unwrap();
        assert_eq!(notice, Notice::Rebound { what: "lock" });
        #[cfg(unix)]
        {
            fs::rename(setup.file("host.sock"), setup.file("old.sock")).unwrap();
            let notice = watched.notices.recv_timeout(WAIT).unwrap();
            assert_eq!(notice, Notice::Rebound { what: "socket" });
            let change = watched.changes.recv_timeout(WAIT).unwrap();
            assert!(matches!(change, Change::Rebound(_)), "{change:?}");
        }
        // A pipe has no file, so nothing is ever bound again.
        #[cfg(windows)]
        assert!(watched.changes.try_recv().is_err());
        assert!(watched.instance.is_some());
    }

    /// What a claim holds, with no socket and no `host.json` of its own, but with `pipe_name`
    /// recorded.
    fn held(setup: &Setup, pipe_name: Option<&str>) -> Held {
        let owner = current_owner().unwrap();
        let lock_path = setup.file("host.lock");
        let lock = FileLock::try_acquire(&lock_path, &owner).unwrap().unwrap();
        Held {
            folders: Vec::new(),
            lock_path,
            lock,
            socket: None,
            host_json: None,
            pipe_record: pipe_name.map(|name| (setup.paths.run.clone(), name.to_owned())),
            owner,
        }
    }

    /// Puts `name` in `pipe.name`, as a host with a suffixed pipe does.
    fn leave_pipe_name(setup: &Setup, name: &str) {
        let owner = current_owner().unwrap();
        ensure_private_dir(&setup.paths.run, &owner).unwrap();
        write_private_atomic(&setup.paths.run, "pipe.name", name.as_bytes(), &owner).unwrap();
    }

    #[test]
    fn pos_a_pipe_that_got_another_name_is_the_record_of_the_host() {
        let base = Endpoint::Pipe("base".to_owned());
        assert_eq!(
            own_suffix(&base, "base-0123456789abcdef"),
            Some("base-0123456789abcdef".to_owned())
        );
    }

    #[test]
    fn neg_a_base_name_and_a_socket_leave_no_record() {
        assert_eq!(own_suffix(&Endpoint::Pipe("base".to_owned()), "base"), None);
        let socket = Endpoint::Unix(PathBuf::from("host.sock"));
        assert_eq!(own_suffix(&socket, "host.sock"), None);
    }

    #[test]
    fn pos_dropping_a_claim_removes_the_pipe_name_it_recorded() {
        let setup = Setup::new();
        leave_pipe_name(&setup, "own-name");
        drop(held(&setup, Some("own-name")));
        assert!(!setup.file("pipe.name").exists());
    }

    #[test]
    fn neg_dropping_a_claim_keeps_a_pipe_name_that_is_not_its_own() {
        for recorded in [Some("own-name"), None] {
            let setup = Setup::new();
            leave_pipe_name(&setup, "newer-name");
            drop(held(&setup, recorded));
            assert_eq!(fs::read(setup.file("pipe.name")).unwrap(), b"newer-name");
        }
    }

    #[cfg(windows)]
    #[test]
    fn pos_a_claim_on_a_taken_pipe_name_removes_its_record_when_it_ends() {
        let setup = Setup::new();
        let _squatter = Listener::bind(&setup.endpoint).unwrap();
        let watched = setup.claim(&[]);
        assert!(setup.file("pipe.name").exists());
        drop(watched);
        assert!(!setup.file("pipe.name").exists());
    }

    #[test]
    fn pos_channel_errors_keep_their_kind() {
        let denied = io::ErrorKind::PermissionDenied;
        for (error, kind) in [
            (ChannelError::Io(denied), denied),
            (ChannelError::Peer(denied), denied),
            (ChannelError::NotASocketPath, io::ErrorKind::AlreadyExists),
            (ChannelError::Unsupported, io::ErrorKind::Unsupported),
            (ChannelError::NotRunning, io::ErrorKind::NotFound),
        ] {
            let mapped = channel(error);
            assert!(
                matches!(mapped, HostError::Channel(k) if k == kind),
                "{error:?}: {mapped:?}"
            );
        }
    }
}
