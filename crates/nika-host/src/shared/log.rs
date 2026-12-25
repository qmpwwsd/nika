//! The host's log, `<state>/logs/host.log`: one line per event, rotated at 1 MiB into `host.log.1`
//! and `host.log.2`. An event holds only ids, numbers, enums and constant text, so no body, brief,
//! token, card text, deny message, attachment name or typed text can reach the file (S22).
//!
//! The log never stops the host: a line that cannot be written or rotated is dropped. Only a log
//! that cannot be opened at start is an error ([`HostError::Log`](crate::HostError::Log)), and not
//! even that when the host has failed to harden itself and tries to write why: it then gives the
//! error of the hardening, with or without the line.
//!
//! Every constant text in a line goes through one function that writes each byte outside
//! `[A-Za-z0-9._-]` as `_`, so a field is always one word; a list of them is joined with a `,`
//! that the line adds itself. The events that a client can cause as
//! often as it likes (a refused connection, a forbidden op) carry `suppressed=<n>`, the number of
//! events of their kind that were left out of the log since the previous line of that kind (see
//! `shared::throttle`).

use std::fmt::{self, Write as _};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nika_kernel::ids::{AgentId, AgentName, ModelId, ProjectKey};
use nika_kernel::ops::OpName;
use nika_platform::paths::Paths;
use nika_platform::private_fs::{FsError, ensure_private_dir, open_private_append};
use nika_platform::user::{Owner, current_owner};

/// The log's folder below the state folder.
const LOG_DIR: &str = "logs";

/// The file that is written.
const LOG_FILE: &str = "host.log";

/// The older files, the newer first.
const OLDER_FILES: [&str; 2] = ["host.log.1", "host.log.2"];

/// The most bytes a log file holds: a line that would take it further goes to a new file.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// A file of nika's own that the host writes.
#[derive(Debug, Clone, Copy)]
pub(crate) enum OwnFile {
    Config,
    Kinds,
    Notice,
}

impl OwnFile {
    const fn name(self) -> &'static str {
        match self {
            Self::Config => "config.json",
            Self::Kinds => "kinds.json",
            Self::Notice => "notice.json",
        }
    }
}

/// Told of a file of nika's own that could not be written.
pub(crate) type OnWriteFailed = Arc<dyn Fn(OwnFile, &FsError) + Send + Sync>;

/// The [`OnWriteFailed`] that writes a line to `log`.
pub(crate) fn write_failures(log: Arc<HostLog>) -> OnWriteFailed {
    Arc::new(move |file, error| {
        let why = why(*error);
        log.write(LogEvent::WriteFailed { file, why });
    })
}

/// The kind of `error` as one word: never a path or a text of the OS.
const fn why(error: FsError) -> &'static str {
    match error {
        FsError::Link => "link",
        FsError::ForeignOwner => "owner",
        FsError::NotADir => "not-dir",
        FsError::NotRegular => "not-regular",
        FsError::TooLarge => "too-large",
        FsError::Exists => "exists",
        FsError::BadName => "bad-name",
        FsError::LooseMode => "perms",
        FsError::Escaped => "escaped",
        FsError::Io(_) => "io",
    }
}

/// What the host logs. Every field is an id, a number, an enum or constant text (S22).
pub(crate) enum LogEvent {
    /// The host started.
    Started { version: &'static str, pid: u32 },
    /// The watcher took `what` again: `"socket"` or `"lock"`.
    Rebound { what: &'static str },
    /// A connection was refused. `suppressed` counts the refusals of the same kind that the host
    /// dropped from the log since its previous line (see `shared::throttle`).
    ConnRefused {
        reason: &'static str,
        suppressed: u64,
    },
    /// A caller was not allowed the op it asked for. `suppressed` is as for `ConnRefused`.
    Forbidden {
        op: OpName,
        caller: &'static str,
        suppressed: u64,
    },
    /// An agent started.
    AgentStarted {
        id: AgentId,
        project: ProjectKey,
        name: AgentName,
        model: ModelId,
    },
    /// An agent ended, with its exit code when it has one.
    AgentEnded { id: AgentId, code: Option<i32> },
    /// A hook call was refused with this status, for this constant reason; `suppressed` counts the
    /// refusals the throttle left out since the last line.
    HookRefused {
        status: u16,
        reason: &'static str,
        suppressed: u64,
    },
    /// A held hook call of `agent` was let go.
    HoldReleased { agent: AgentId, why: &'static str },
    /// A spawn found more than the link in the folder an agent's `PATH` starts with: `removed`
    /// files and links were unlinked, `left` entries (folders and the like) were not touched. It
    /// names no entry (T5-8, S5).
    #[cfg_attr(
        all(windows, not(test)),
        expect(
            dead_code,
            reason = "only the Unix folder of links is swept; Windows has none"
        )
    )]
    RunBinSwept { removed: u32, left: u32 },
    /// The hardening the host applied, and Linux's Yama ptrace scope.
    Hardening {
        policy: &'static str,
        yama: Option<u8>,
    },
    /// A notice: on Linux, Yama is off (0) or absent, so it keeps no process of the user out.
    YamaOff,
    /// The host could not harden itself and gives up, with the OS error code when it has one.
    HardeningFailed { code: Option<i32> },
    /// A `config.json` of 0.x was carried over; `dropped` names the settings that no longer exist.
    ConfigMigrated { dropped: Vec<&'static str> },
    /// Loading `config.json` gave `count` warnings; the line holds none of them.
    ConfigWarnings { count: usize },
    /// A file of nika's own could not be written: `why` is the kind of the error.
    WriteFailed { file: OwnFile, why: &'static str },
    /// The list of sessions could not be made. Written for the first failure in a row; the panic's
    /// text is left out, as it could hold a path.
    AgentsTickFailed,
    /// `hidden.json`, or a part of it, is ignored: `why` is constant text.
    HiddenIgnored { why: &'static str },
    /// A usage refresh could not do a part of its work: `why` is the kind, constant text.
    UsageFailed { why: &'static str },
}

impl LogEvent {
    /// The line of this event at `at`, the time since 1970 in UTC: `<seconds>.<3 digits of
    /// milliseconds> <event> <key>=<value> …` and a newline (Ruling L1).
    fn into_line(self, at: Duration) -> String {
        format!("{}.{:03} {self}\n", at.as_secs(), at.subsec_millis())
    }
}

impl fmt::Display for LogEvent {
    /// The event's name in snake case and its fields as `key=value`, in the order declared. A
    /// number that is absent is `none`.
    #[allow(
        clippy::too_many_lines,
        reason = "one arm for each event: a line's shape is read in this one place"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Started { version, pid } => {
                write!(f, "started version={} pid={pid}", Word(version))
            }
            Self::Rebound { what } => write!(f, "rebound what={}", Word(what)),
            Self::ConnRefused { reason, suppressed } => {
                write!(
                    f,
                    "conn_refused reason={} suppressed={suppressed}",
                    Word(reason)
                )
            }
            Self::Forbidden {
                op,
                caller,
                suppressed,
            } => write!(
                f,
                "forbidden op={} caller={} suppressed={suppressed}",
                op.as_str(),
                Word(caller)
            ),
            Self::AgentStarted {
                id,
                project,
                name,
                model,
            } => write!(
                f,
                "agent_started id={} project={} name={} model={}",
                id.as_str(),
                project.as_str(),
                name.as_str(),
                model.as_str()
            ),
            Self::AgentEnded { id, code } => {
                write!(f, "agent_ended id={} code=", id.as_str())?;
                or_none(f, *code)
            }
            Self::HookRefused {
                status,
                reason,
                suppressed,
            } => {
                write!(
                    f,
                    "hook_refused status={status} reason={} suppressed={suppressed}",
                    Word(reason)
                )
            }
            Self::HoldReleased { agent, why } => {
                write!(
                    f,
                    "hold_released agent={} why={}",
                    agent.as_str(),
                    Word(why)
                )
            }
            Self::RunBinSwept { removed, left } => {
                write!(f, "run_bin_swept removed={removed} left={left}")
            }
            Self::Hardening { policy, yama } => {
                write!(f, "hardening policy={} yama=", Word(policy))?;
                or_none(f, *yama)
            }
            Self::YamaOff => f.write_str("yama_off"),
            Self::HardeningFailed { code } => {
                f.write_str("hardening_failed code=")?;
                or_none(f, *code)
            }
            Self::ConfigMigrated { dropped } => {
                f.write_str("config_migrated dropped=")?;
                if dropped.is_empty() {
                    return f.write_str("none");
                }
                for (i, name) in dropped.iter().enumerate() {
                    if i > 0 {
                        f.write_char(',')?;
                    }
                    write!(f, "{}", Word(name))?;
                }
                Ok(())
            }
            Self::ConfigWarnings { count } => write!(f, "config_warnings count={count}"),
            Self::WriteFailed { file, why } => {
                write!(
                    f,
                    "write_failed file={} why={}",
                    Word(file.name()),
                    Word(why)
                )
            }
            Self::AgentsTickFailed => f.write_str("agents_tick_failed"),
            Self::HiddenIgnored { why } => write!(f, "hidden_ignored why={}", Word(why)),
            Self::UsageFailed { why } => write!(f, "usage_failed why={}", Word(why)),
        }
    }
}

/// Constant text as one word of a line: each byte outside `[A-Za-z0-9._-]` is written as `_`, so
/// a space, an equals sign or a line break in a field can neither split it nor fake another field
/// (S22). Every `&'static str` field of a [`LogEvent`] goes through it when the line is made.
struct Word(&'static str);

impl fmt::Display for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0.bytes() {
            let safe = byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-');
            f.write_char(if safe { char::from(byte) } else { '_' })?;
        }
        Ok(())
    }
}

/// Writes `value`, or `none` so that the key of an absent number stays.
fn or_none<T: fmt::Display>(f: &mut fmt::Formatter<'_>, value: Option<T>) -> fmt::Result {
    match value {
        Some(value) => write!(f, "{value}"),
        None => f.write_str("none"),
    }
}

/// The host's log: one writer behind a mutex.
pub(crate) struct HostLog {
    dir: PathBuf,
    owner: Owner,
    writer: Mutex<Option<Current>>,
}

/// The file being written and its length. There is none after a write or a rotation failed, and
/// the next line opens it again.
struct Current {
    file: File,
    len: u64,
}

impl HostLog {
    /// Opens `<state>/logs/host.log`, making both folders private. The state folder is checked
    /// first, so that nothing is made through a link there.
    ///
    /// # Errors
    ///
    /// [`FsError`] when a folder or the file is a link, belongs to another user or is not what it
    /// has to be, or cannot be made or opened.
    pub(crate) fn open(paths: &Paths) -> Result<Self, FsError> {
        let owner = current_owner()?;
        ensure_private_dir(&paths.state, &owner)?;
        let dir = paths.state.join(LOG_DIR);
        ensure_private_dir(&dir, &owner)?;
        let current = open_current(&dir, &owner)?;
        Ok(Self {
            dir,
            owner,
            writer: Mutex::new(Some(current)),
        })
    }

    /// Writes `event` as one line. A line that cannot be written is dropped, as is one when a
    /// writer panicked while it held the lock or the clock is before 1970.
    pub(crate) fn write(&self, event: LogEvent) {
        let Ok(mut current) = self.writer.lock() else {
            return;
        };
        let Ok(at) = SystemTime::now().duration_since(UNIX_EPOCH) else {
            return;
        };
        // Nothing to tell anybody: the log never stops the host.
        let _ = self.append(&mut current, event.into_line(at).as_bytes());
    }

    /// Appends `line`, rotating first when it would take the file past [`MAX_FILE_BYTES`]. On a
    /// failure `current` is left empty.
    fn append(&self, current: &mut Option<Current>, line: &[u8]) -> Result<(), FsError> {
        let more = u64::try_from(line.len()).unwrap_or(u64::MAX);
        let mut open = match current.take() {
            Some(open) => open,
            None => open_current(&self.dir, &self.owner)?,
        };
        if open.len.saturating_add(more) > MAX_FILE_BYTES {
            // Closed before the rename: an open file cannot always be renamed on Windows.
            drop(open);
            rotate(&self.dir)?;
            open = open_current(&self.dir, &self.owner)?;
        }
        open.file.write_all(line)?;
        open.len += more;
        *current = Some(open);
        Ok(())
    }
}

/// Opens `host.log` in `dir` to append and reads how long it is.
fn open_current(dir: &Path, owner: &Owner) -> Result<Current, FsError> {
    let file = open_private_append(&dir.join(LOG_FILE), owner)?;
    let len = file.metadata()?.len();
    Ok(Current { file, len })
}

/// Moves `host.log.1` to `host.log.2`, which drops the oldest file, and `host.log` to
/// `host.log.1`. When the first move fails the second does not run, so no file is written over.
fn rotate(dir: &Path) -> Result<(), FsError> {
    let [newer, older] = OLDER_FILES.map(|name| dir.join(name));
    rename_if_there(&newer, &older)?;
    rename_if_there(&dir.join(LOG_FILE), &newer)
}

/// Renames `from` over `to`. A `from` that is not there is the first rotation, not a failure.
fn rename_if_there(from: &Path, to: &Path) -> Result<(), FsError> {
    match fs::rename(from, to) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        Ok(()) | Err(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::{Path, PathBuf};
    use std::thread;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use nika_kernel::ids::{AgentId, AgentName, ModelId, ProjectKey};
    use nika_kernel::ops::OpName;
    use nika_platform::private_fs::ensure_private_dir;
    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;

    use super::*;

    /// The limit of a log file.
    const MIB: u64 = 1_048_576;

    fn temp_paths() -> (TempDir, Paths) {
        let tmp = TempDir::new().unwrap();
        let state = tmp.path().join("s");
        let paths = Paths {
            config: tmp.path().join("c"),
            run: state.join("run"),
            state,
        };
        (tmp, paths)
    }

    fn logs(paths: &Paths) -> PathBuf {
        paths.state.join("logs")
    }

    /// Makes the private folders that `HostLog::open` would make, so that a test can put a file
    /// in them first.
    fn make_logs_dir(paths: &Paths) {
        let owner = current_owner().unwrap();
        ensure_private_dir(&paths.state, &owner).unwrap();
        ensure_private_dir(&logs(paths), &owner).unwrap();
    }

    fn read(paths: &Paths, name: &str) -> String {
        fs::read_to_string(logs(paths).join(name)).unwrap()
    }

    fn len(paths: &Paths, name: &str) -> u64 {
        fs::metadata(logs(paths).join(name)).unwrap().len()
    }

    fn link_to_file(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(target, link).unwrap();
    }

    fn link_to_dir(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(target, link).unwrap();
    }

    fn agent_id() -> AgentId {
        AgentId::parse("1111111111111111").unwrap()
    }

    fn rebound() -> LogEvent {
        LogEvent::Rebound { what: "socket" }
    }

    fn agent_started() -> LogEvent {
        LogEvent::AgentStarted {
            id: agent_id(),
            project: ProjectKey::parse("2222222222222222").unwrap(),
            name: AgentName::parse("builder-1").unwrap(),
            model: ModelId::parse("claude-sonnet-5-5[1m]").unwrap(),
        }
    }

    /// One event of every kind, and the two that have no number, with the line each gives after
    /// its time.
    fn every_event() -> Vec<(LogEvent, &'static str)> {
        let mut events = host_events();
        events.extend(agent_events());
        events.extend(config_events());
        events
    }

    /// The events about `config.json`.
    fn config_events() -> Vec<(LogEvent, &'static str)> {
        vec![
            (
                LogEvent::ConfigMigrated {
                    dropped: vec!["fit", "panePlacement"],
                },
                "config_migrated dropped=fit,panePlacement",
            ),
            (
                LogEvent::ConfigMigrated {
                    dropped: Vec::new(),
                },
                "config_migrated dropped=none",
            ),
            (
                LogEvent::ConfigWarnings { count: 51 },
                "config_warnings count=51",
            ),
            (
                LogEvent::WriteFailed {
                    file: OwnFile::Config,
                    why: "io",
                },
                "write_failed file=config.json why=io",
            ),
            (
                LogEvent::WriteFailed {
                    file: OwnFile::Kinds,
                    why: "too-large",
                },
                "write_failed file=kinds.json why=too-large",
            ),
            (
                LogEvent::WriteFailed {
                    file: OwnFile::Notice,
                    why: "link",
                },
                "write_failed file=notice.json why=link",
            ),
            (
                LogEvent::HiddenIgnored { why: "shape" },
                "hidden_ignored why=shape",
            ),
            (
                LogEvent::UsageFailed { why: "scan" },
                "usage_failed why=scan",
            ),
        ]
    }

    /// The events about the host and its connections.
    fn host_events() -> Vec<(LogEvent, &'static str)> {
        vec![
            (
                LogEvent::Started {
                    version: "1.2.3",
                    pid: 4242,
                },
                "started version=1.2.3 pid=4242",
            ),
            (rebound(), "rebound what=socket"),
            (
                LogEvent::ConnRefused {
                    reason: "limit",
                    suppressed: 0,
                },
                "conn_refused reason=limit suppressed=0",
            ),
            (
                LogEvent::Forbidden {
                    op: OpName::AgentSpawn,
                    caller: "agent",
                    suppressed: 999,
                },
                "forbidden op=agent.spawn caller=agent suppressed=999",
            ),
            (
                LogEvent::Hardening {
                    policy: "none",
                    yama: Some(1),
                },
                "hardening policy=none yama=1",
            ),
            (
                LogEvent::Hardening {
                    policy: "none",
                    yama: None,
                },
                "hardening policy=none yama=none",
            ),
            (LogEvent::YamaOff, "yama_off"),
            (LogEvent::AgentsTickFailed, "agents_tick_failed"),
            (
                LogEvent::HardeningFailed { code: Some(5) },
                "hardening_failed code=5",
            ),
            (
                LogEvent::HardeningFailed { code: None },
                "hardening_failed code=none",
            ),
        ]
    }

    /// The events about agents and their hooks.
    fn agent_events() -> Vec<(LogEvent, &'static str)> {
        vec![
            (
                agent_started(),
                "agent_started id=1111111111111111 project=2222222222222222 name=builder-1 \
                 model=claude-sonnet-5-5[1m]",
            ),
            (
                LogEvent::AgentEnded {
                    id: agent_id(),
                    code: Some(-1),
                },
                "agent_ended id=1111111111111111 code=-1",
            ),
            (
                LogEvent::AgentEnded {
                    id: agent_id(),
                    code: None,
                },
                "agent_ended id=1111111111111111 code=none",
            ),
            (
                LogEvent::HookRefused {
                    status: 403,
                    reason: "token",
                    suppressed: 3,
                },
                "hook_refused status=403 reason=token suppressed=3",
            ),
            (
                LogEvent::HoldReleased {
                    agent: agent_id(),
                    why: "timeout",
                },
                "hold_released agent=1111111111111111 why=timeout",
            ),
            (
                LogEvent::RunBinSwept {
                    removed: 3,
                    left: 1,
                },
                "run_bin_swept removed=3 left=1",
            ),
        ]
    }

    #[test]
    fn pos_every_kind_of_write_error_has_its_own_word() {
        let words = [
            (FsError::Link, "link"),
            (FsError::ForeignOwner, "owner"),
            (FsError::NotADir, "not-dir"),
            (FsError::NotRegular, "not-regular"),
            (FsError::TooLarge, "too-large"),
            (FsError::Exists, "exists"),
            (FsError::BadName, "bad-name"),
            (FsError::LooseMode, "perms"),
            (FsError::Escaped, "escaped"),
            (FsError::Io(io::ErrorKind::PermissionDenied), "io"),
        ];
        for (error, word) in words {
            assert_eq!(why(error), word, "{error:?}");
        }
    }

    /// `<digits>.<3 digits> <event>( <key>=<value>)*` and a newline (Ruling L1), with names in
    /// snake case and no space inside a value.
    fn is_line(line: &str) -> bool {
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let snake = |text: &str| {
            !text.is_empty() && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        };
        let Some(body) = line.strip_suffix('\n') else {
            return false;
        };
        let mut words = body.split(' ');
        let time = words
            .next()
            .and_then(|word| word.split_once('.'))
            .is_some_and(|(secs, millis)| digits(secs) && millis.len() == 3 && digits(millis));
        let event = words.next().is_some_and(snake);
        let pairs = words.all(|word| {
            word.split_once('=').is_some_and(|(key, value)| {
                snake(key) && !value.is_empty() && !value.contains(char::is_whitespace)
            })
        });
        time && event && pairs
    }

    fn unix_seconds() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    #[test]
    fn pos_the_time_is_unix_seconds_and_three_digits_of_milliseconds() {
        let at = Duration::new(1_700_000_000, 5_999_999);
        assert_eq!(
            rebound().into_line(at),
            "1700000000.005 rebound what=socket\n"
        );
    }

    #[test]
    fn pos_events_are_one_line_each_with_a_timestamp() {
        let (_tmp, paths) = temp_paths();
        let log = HostLog::open(&paths).unwrap();
        let before = unix_seconds();
        let mut bodies = Vec::new();
        for (event, body) in every_event() {
            log.write(event);
            bodies.push(body);
        }
        let after = unix_seconds();

        let text = read(&paths, "host.log");
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        assert_eq!(lines.len(), bodies.len());
        for (line, body) in lines.iter().zip(bodies) {
            assert!(is_line(line), "{line:?}");
            let (time, rest) = line.split_once(' ').unwrap();
            assert_eq!(rest, format!("{body}\n"));
            let seconds: u64 = time.split_once('.').unwrap().0.parse().unwrap();
            assert!((before..=after).contains(&seconds), "{line:?}");
        }
        // The check is strict: each of these is one step from a good line.
        for bad in [
            "1700000000.005 rebound what=socket",
            "1700000000.5 rebound what=socket\n",
            "1700000000 rebound what=socket\n",
            "1700000000.005 Rebound what=socket\n",
            "1700000000.005 rebound what\n",
            "1700000000.005 rebound what=a b\n",
        ] {
            assert!(!is_line(bad), "{bad:?}");
        }
    }

    /// Takes a field that is constant text.
    fn constant(_: &'static str) {}

    /// S22: an event holds only ids, numbers, enums and constant text. The match is exhaustive and
    /// names every field with its type, so a field that could carry text made at run time (a
    /// `String`, a borrowed `str`, a JSON value, a path) does not compile here.
    #[test]
    #[expect(clippy::too_many_lines, reason = "one arm for each event")]
    fn neg_no_event_has_a_field_for_runtime_text() {
        fn fields(event: LogEvent) {
            match event {
                LogEvent::Started { version, pid } => {
                    let _: (&'static str, u32) = (version, pid);
                }
                LogEvent::Rebound { what }
                | LogEvent::HiddenIgnored { why: what }
                | LogEvent::UsageFailed { why: what } => constant(what),
                LogEvent::WriteFailed { file, why } => {
                    let _: (OwnFile, &'static str) = (file, why);
                }
                LogEvent::ConnRefused { reason, suppressed } => {
                    let _: (&'static str, u64) = (reason, suppressed);
                }
                LogEvent::Forbidden {
                    op,
                    caller,
                    suppressed,
                } => {
                    let _: (OpName, &'static str, u64) = (op, caller, suppressed);
                }
                LogEvent::AgentStarted {
                    id,
                    project,
                    name,
                    model,
                } => {
                    let _: (AgentId, ProjectKey, AgentName, ModelId) = (id, project, name, model);
                }
                LogEvent::AgentEnded { id, code } => {
                    let _: (AgentId, Option<i32>) = (id, code);
                }
                LogEvent::HookRefused {
                    status,
                    reason,
                    suppressed,
                } => {
                    let _: (u16, &'static str, u64) = (status, reason, suppressed);
                }
                LogEvent::HoldReleased { agent, why } => {
                    let _: (AgentId, &'static str) = (agent, why);
                }
                LogEvent::RunBinSwept { removed, left } => {
                    let _: (u32, u32) = (removed, left);
                }
                LogEvent::Hardening { policy, yama } => {
                    let _: (&'static str, Option<u8>) = (policy, yama);
                }
                LogEvent::YamaOff | LogEvent::AgentsTickFailed => {}
                LogEvent::HardeningFailed { code } => {
                    let _: Option<i32> = code;
                }
                LogEvent::ConfigMigrated { dropped } => {
                    let _: Vec<&'static str> = dropped;
                }
                LogEvent::ConfigWarnings { count } => {
                    let _: usize = count;
                }
            }
        }
        for (event, _) in every_event() {
            fields(event);
        }
    }

    /// The `&'static str` field of each event that has one, set to `text`, with the line it gives.
    fn events_with_text(text: &'static str) -> Vec<LogEvent> {
        vec![
            LogEvent::Started {
                version: text,
                pid: 1,
            },
            LogEvent::Rebound { what: text },
            LogEvent::ConnRefused {
                reason: text,
                suppressed: 0,
            },
            LogEvent::Forbidden {
                op: OpName::AgentSpawn,
                caller: text,
                suppressed: 0,
            },
            LogEvent::HookRefused {
                status: 403,
                reason: text,
                suppressed: 0,
            },
            LogEvent::HoldReleased {
                agent: agent_id(),
                why: text,
            },
            LogEvent::Hardening {
                policy: text,
                yama: None,
            },
            LogEvent::ConfigMigrated {
                dropped: vec![text],
            },
            LogEvent::HiddenIgnored { why: text },
            LogEvent::UsageFailed { why: text },
        ]
    }

    #[test]
    fn neg_text_with_a_space_or_an_equals_sign_cannot_split_or_fake_a_field() {
        for (text, safe) in [("a b", "a_b"), ("k=v", "k_v"), ("x\ny", "x_y")] {
            for event in events_with_text(text) {
                let line = event.to_string();
                assert!(line.contains(safe), "{line:?}");
                assert!(!line.contains(text), "{line:?}");
            }
        }
    }

    #[test]
    fn pos_text_of_letters_digits_dot_underscore_and_hyphen_is_written_as_it_is() {
        for event in events_with_text("windows-dacl_1.2") {
            assert!(event.to_string().contains("windows-dacl_1.2"));
        }
    }

    #[test]
    fn neg_each_byte_outside_the_safe_set_becomes_one_underscore() {
        // `é` is two bytes in UTF-8, so it gives two underscores.
        let event = LogEvent::Rebound { what: "é\t\"" };
        assert_eq!(event.to_string(), "rebound what=____");
    }

    #[test]
    fn pos_rotation_keeps_three_files_of_at_most_1_mib() {
        let (_tmp, paths) = temp_paths();
        let log = HostLog::open(&paths).unwrap();
        // About 117 bytes a line: more than three full files.
        for _ in 0..30_000 {
            log.write(agent_started());
        }

        let mut names: Vec<String> = fs::read_dir(logs(&paths))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["host.log", "host.log.1", "host.log.2"]);
        for name in &names {
            assert!(len(&paths, name) <= MIB, "{name}: {}", len(&paths, name));
            let text = read(&paths, name);
            assert!(text.split_inclusive('\n').all(is_line), "{name}");
        }
        // A file is left only when the next line would not fit.
        for name in ["host.log.1", "host.log.2"] {
            assert!(len(&paths, name) > MIB - 200, "{name}");
        }
    }

    #[test]
    fn neg_a_line_that_would_take_the_file_past_1_mib_starts_a_new_one() {
        let (_tmp, paths) = temp_paths();
        make_logs_dir(&paths);
        // A rebound line is as long at any time until the seconds get an eleventh digit.
        let line = rebound()
            .into_line(Duration::from_secs(1_700_000_000))
            .len();
        let filled = usize::try_from(MIB).unwrap() - line;
        fs::write(logs(&paths).join("host.log"), vec![b'x'; filled]).unwrap();
        let log = HostLog::open(&paths).unwrap();

        log.write(rebound());

        assert_eq!(len(&paths, "host.log"), MIB);
        assert!(!logs(&paths).join("host.log.1").exists());

        log.write(rebound());

        assert_eq!(len(&paths, "host.log.1"), MIB);
        assert_eq!(len(&paths, "host.log"), u64::try_from(line).unwrap());
    }

    #[test]
    fn neg_a_rotation_that_fails_drops_the_line_and_never_grows_the_file() {
        let (_tmp, paths) = temp_paths();
        make_logs_dir(&paths);
        let full = usize::try_from(MIB).unwrap() - 1;
        fs::write(logs(&paths).join("host.log"), vec![b'x'; full]).unwrap();
        fs::write(logs(&paths).join("host.log.1"), "older").unwrap();
        // A folder that is not empty cannot be written over, so `host.log.1` cannot move there.
        let blocker = logs(&paths).join("host.log.2");
        fs::create_dir(&blocker).unwrap();
        fs::write(blocker.join("keep"), "").unwrap();
        let log = HostLog::open(&paths).unwrap();

        log.write(rebound());

        assert_eq!(len(&paths, "host.log"), MIB - 1);
        assert_eq!(read(&paths, "host.log.1"), "older");

        fs::remove_file(blocker.join("keep")).unwrap();
        fs::remove_dir(&blocker).unwrap();
        log.write(rebound());

        assert_eq!(read(&paths, "host.log.2"), "older");
        assert_eq!(len(&paths, "host.log.1"), MIB - 1);
        assert_eq!(read(&paths, "host.log").lines().count(), 1);
    }

    #[test]
    fn neg_a_write_that_fails_drops_the_line_and_the_next_one_opens_again() {
        let (_tmp, paths) = temp_paths();
        let log = HostLog::open(&paths).unwrap();
        let read_only = File::open(logs(&paths).join("host.log")).unwrap();
        *log.writer.lock().unwrap() = Some(Current {
            file: read_only,
            len: 0,
        });

        log.write(rebound());

        assert_eq!(read(&paths, "host.log"), "");
        log.write(rebound());
        assert_eq!(read(&paths, "host.log").lines().count(), 1);
    }

    #[test]
    fn neg_a_poisoned_log_drops_the_line_and_does_not_panic() {
        let (_tmp, paths) = temp_paths();
        let log = HostLog::open(&paths).unwrap();
        let panicked: thread::Result<()> = catch_unwind(AssertUnwindSafe(|| {
            let _held = log.writer.lock().unwrap();
            panic!("poisons the lock");
        }));
        assert!(panicked.is_err());

        log.write(rebound());

        assert_eq!(read(&paths, "host.log"), "");
    }

    #[test]
    fn neg_log_path_that_is_a_symlink_is_refused() {
        let (tmp, paths) = temp_paths();
        make_logs_dir(&paths);
        let elsewhere = tmp.path().join("elsewhere");
        fs::write(&elsewhere, "keep").unwrap();
        link_to_file(&elsewhere, &logs(&paths).join("host.log"));

        let opened = HostLog::open(&paths).map(drop);

        assert_eq!(opened, Err(FsError::Link));
        assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "keep");
    }

    #[test]
    fn neg_a_linked_state_or_logs_folder_is_refused_and_nothing_is_made_through_it() {
        for linked in ["state", "logs"] {
            let (tmp, paths) = temp_paths();
            let elsewhere = tmp.path().join("elsewhere");
            fs::create_dir(&elsewhere).unwrap();
            if linked == "state" {
                link_to_dir(&elsewhere, &paths.state);
            } else {
                ensure_private_dir(&paths.state, &current_owner().unwrap()).unwrap();
                link_to_dir(&elsewhere, &logs(&paths));
            }

            let opened = HostLog::open(&paths).map(drop);

            assert_eq!(opened, Err(FsError::Link), "{linked}");
            assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0, "{linked}");
        }
    }
}
