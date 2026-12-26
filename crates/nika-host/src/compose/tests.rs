use std::cell::Cell;
use std::fs;
use std::io;

use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use nika_kernel::proc::ProcStart;
use nika_platform::channel::{Endpoint, FakeServerCheck};
use nika_platform::private_fs::ensure_private_dir;
use nika_platform::testing::TempDir;

use super::*;
use crate::features::sessions::PeerFacts;

/// Folders of a host inside `temp`.
pub(super) fn temp_paths(temp: &TempDir) -> Paths {
    let state = temp.path().join("s");
    Paths {
        config: temp.path().join("c"),
        run: state.join("run"),
        state,
    }
}

/// A host inside `temp` that leaves after a moment with no client.
pub(super) fn temp_config(temp: &TempDir) -> HostConfig {
    let paths = temp_paths(temp);
    let endpoint = if cfg!(windows) {
        let name = temp.path().file_name().unwrap().to_string_lossy();
        Endpoint::Pipe(format!(r"\\.\pipe\nika-test-compose-{name}"))
    } else {
        Endpoint::Unix(paths.run.join("host.sock"))
    };
    HostConfig {
        paths,
        endpoint,
        idle_exit: Duration::from_millis(100),
        inode_check_every: Duration::from_secs(60),
        proto: PROTO,
        app_exe: None,
        conn_idle: Duration::from_secs(60),
        hold_timeout: crate::DEFAULT_HOLD_TIMEOUT,
        transport: crate::Transport::H1,
        claude_dir: Some(temp.path().join("claude")),
        #[cfg(feature = "test-fakes")]
        seed_projects: Vec::new(),
        #[cfg(feature = "test-fakes")]
        own_exe: None,
    }
}

/// A check for which no other host runs.
pub(super) fn no_other_host() -> FakeServerCheck {
    FakeServerCheck {
        allowed: Vec::new(),
    }
}

/// A hardening port that answers `result` and notes whether the host's run folder, which the
/// claim makes, was there when it was applied. A test never applies the real one: it would
/// harden the test process.
pub(super) struct FakeHardening {
    run: PathBuf,
    result: Result<(), HardeningError>,
    pub(super) claimed_first: Cell<Option<bool>>,
}

impl FakeHardening {
    pub(super) fn new(config: &HostConfig, result: Result<(), HardeningError>) -> Self {
        Self {
            run: config.paths.run.clone(),
            result,
            claimed_first: Cell::new(None),
        }
    }
}

impl Hardening for FakeHardening {
    fn apply(&self) -> Result<(), HardeningError> {
        self.claimed_first.set(Some(self.run.exists()));
        self.result
    }

    fn policy(&self) -> &'static str {
        "test-policy"
    }
}

/// The events of the host's log, without their times.
pub(super) fn log_events(paths: &Paths) -> Vec<String> {
    let text = fs::read_to_string(paths.state.join("logs").join("host.log")).unwrap();
    text.lines()
        .filter_map(|line| Some(line.split_once(' ')?.1.to_owned()))
        .collect()
}

/// The line the winner of the claim logs first.
pub(super) fn started_line() -> String {
    format!(
        "started version={} pid={}",
        env!("CARGO_PKG_VERSION"),
        std::process::id()
    )
}

/// The ops of the lists.
const LIST_OPS: [OpName; 5] = [
    OpName::ModelsList,
    OpName::ModesList,
    OpName::TemplatesList,
    OpName::KindsList,
    OpName::KindsSave,
];

#[test]
fn pos_a_table_with_the_lists_has_their_ops_and_one_without_has_none() {
    let temp = TempDir::new().unwrap();
    let owner = current_owner().unwrap();
    let lists = settings_lists(&temp_paths(&temp), owner, Arc::new(|_, _| {}));
    let sessions = Arc::new(Sessions::new());

    let with = op_table(
        &sessions,
        PROTO,
        Extras {
            lists: Some(&lists),
            ..Extras::default()
        },
    );
    let without = op_table(&sessions, PROTO, Extras::default());

    for op in LIST_OPS {
        assert!(with.get(op).is_some(), "{}", op.as_str());
        assert!(without.get(op).is_none(), "{}", op.as_str());
    }
}

#[test]
fn pos_a_run_hardens_the_host_before_it_claims_and_logs_it_after_started() {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    let hardening = FakeHardening::new(&config, Ok(()));

    let outcome = run_with(&config, &no_other_host(), &hardening);

    assert!(matches!(outcome, Ok(RunOutcome::Exited)), "{outcome:?}");
    assert_eq!(hardening.claimed_first.get(), Some(false));
    // The policy is the one the port applied, whatever this OS would pick.
    let yama = yama_ptrace_scope();
    let value = yama.map_or_else(|| "none".to_owned(), |v| v.to_string());
    let mut expected = vec![
        started_line(),
        format!("hardening policy=test-policy yama={value}"),
    ];
    if cfg!(target_os = "linux") && matches!(yama, None | Some(0)) {
        expected.push("yama_off".to_owned());
    }
    assert_eq!(log_events(&config.paths), expected);
}

/// The names in `dir`, sorted.
pub(super) fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Ruling F1: a host that cannot harden itself leaves its reason in `host.log`, and makes the
/// logs folder and that file and nothing else: no run folder, lock, socket or `host.json`.
#[test]
fn neg_a_run_that_cannot_harden_claims_nothing_and_leaves_only_its_trace() {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    let refused = HardeningError {
        kind: io::ErrorKind::PermissionDenied,
        code: Some(5),
    };
    let hardening = FakeHardening::new(&config, Err(refused));

    let outcome = run_with(&config, &no_other_host(), &hardening);

    assert!(
        matches!(outcome, Err(HostError::Hardening(e)) if e == refused),
        "{outcome:?}"
    );
    assert!(!config.paths.run.exists(), "nothing was claimed");
    assert_eq!(names_in(&config.paths.state), ["logs"]);
    assert_eq!(
        names_in(&config.paths.state.join("logs")),
        ["host.log"],
        "only the log was made"
    );
    assert_eq!(log_events(&config.paths), ["hardening_failed code=5"]);
}

#[test]
fn neg_a_host_that_loses_the_claim_logs_neither_started_nor_hardening() {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    let terms = Terms {
        proto: PROTO,
        check_every: config.inode_check_every,
        changes: Box::new(|_| {}),
    };
    let first = Instance::claim(
        &config.paths,
        &config.endpoint,
        &no_other_host(),
        Arc::new(|_| {}),
        terms,
    );
    let first = first.unwrap().expect("the first host takes the place");
    let hardening = FakeHardening::new(&config, Ok(()));

    let outcome = run_with(&config, &no_other_host(), &hardening);

    assert!(
        matches!(outcome, Ok(RunOutcome::AnotherHostRunning)),
        "{outcome:?}"
    );
    assert_eq!(log_events(&config.paths), Vec::<String>::new());
    drop(first);
}

#[test]
fn pos_a_linux_host_that_yama_does_not_guard_gets_a_notice() {
    for (yama, value) in [(None, "none"), (Some(0), "0")] {
        let temp = TempDir::new().unwrap();
        let paths = temp_paths(&temp);
        let log = HostLog::open(&paths).unwrap();

        log_hardening(&log, "none", true, yama);

        let hardening = format!("hardening policy=none yama={value}");
        assert_eq!(log_events(&paths), [hardening, "yama_off".to_owned()]);
    }
}

#[test]
fn neg_no_notice_where_yama_guards_or_is_not_what_guards() {
    for (policy, linux, yama, line) in [
        ("none", true, Some(1), "hardening policy=none yama=1"),
        ("none", false, None, "hardening policy=none yama=none"),
        (
            "windows-dacl",
            false,
            None,
            "hardening policy=windows-dacl yama=none",
        ),
    ] {
        let temp = TempDir::new().unwrap();
        let paths = temp_paths(&temp);
        let log = HostLog::open(&paths).unwrap();

        log_hardening(&log, policy, linux, yama);

        assert_eq!(log_events(&paths), [line]);
    }
}

#[test]
fn pos_a_notice_of_the_claim_is_written_to_the_log() {
    let temp = TempDir::new().unwrap();
    let paths = temp_paths(&temp);
    let sink = notice_log(Arc::new(HostLog::open(&paths).unwrap()));

    sink(Notice::Rebound { what: "lock" });
    sink(Notice::Rebound { what: "socket" });

    let text = fs::read_to_string(paths.state.join("logs").join("host.log")).unwrap();
    let events: Vec<&str> = text
        .lines()
        .filter_map(|line| Some(line.split_once(' ')?.1))
        .collect();
    assert_eq!(events, ["rebound what=lock", "rebound what=socket"]);
}

#[test]
fn neg_a_host_whose_log_cannot_be_opened_does_not_claim_its_place() {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    let paths = &config.paths;
    let owner = current_owner().unwrap();
    let logs = paths.state.join("logs");
    ensure_private_dir(&paths.state, &owner).unwrap();
    ensure_private_dir(&logs, &owner).unwrap();
    fs::create_dir(logs.join("host.log")).unwrap();
    let hardening = FakeHardening::new(&config, Ok(()));

    let outcome = run_with(&config, &no_other_host(), &hardening);

    assert!(matches!(outcome, Err(HostError::Log(_))), "{outcome:?}");
    assert!(!paths.run.exists(), "nothing was claimed");
}

/// The folders are made and judged before anything is written below them: a linked config
/// folder stops the run with no log, lock or `host.json`.
#[test]
fn neg_a_linked_config_folder_stops_the_run_before_any_file_is_written() {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    let paths = &config.paths;
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &paths.config).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(&outside, &paths.config).unwrap();
    let hardening = FakeHardening::new(&config, Ok(()));

    let outcome = run_with(&config, &no_other_host(), &hardening);

    assert!(
        matches!(outcome, Err(HostError::Folders(FsError::Link))),
        "{outcome:?}"
    );
    assert!(!paths.state.join("logs").exists(), "no log");
    assert!(!paths.run.join("host.lock").exists(), "no lock");
    assert!(!paths.run.join("host.json").exists(), "no record");
    assert_eq!(names_in(&outside), Vec::<String>::new());
}

/// The app's file name on this OS.
const APP_NAME: &str = if cfg!(windows) {
    "nika-app.exe"
} else {
    "nika-app"
};

#[test]
fn pos_the_app_is_named_next_to_the_host_binary() {
    let host = Path::new("/opt/nika/bin/nika");
    assert_eq!(app_beside(host), Path::new("/opt/nika/bin").join(APP_NAME));
}

#[test]
fn pos_default_app_exe_is_the_sibling_of_the_host_binary() {
    let temp = TempDir::new().unwrap();
    let app = temp.path().join(APP_NAME);
    fs::write(&app, "").unwrap();

    let found = resolved_app(&temp.path().join("nika"));

    assert_eq!(found, Some(fs::canonicalize(&app).unwrap()));
}

#[test]
#[cfg(unix)]
fn pos_a_linked_app_is_named_by_its_real_path() {
    let temp = TempDir::new().unwrap();
    let installed = temp.path().join("installed");
    fs::write(&installed, "").unwrap();
    std::os::unix::fs::symlink(&installed, temp.path().join(APP_NAME)).unwrap();

    let found = resolved_app(&temp.path().join("nika"));

    assert_eq!(found, Some(fs::canonicalize(&installed).unwrap()));
}

#[test]
fn neg_default_app_exe_is_none_when_the_sibling_is_missing() {
    let temp = TempDir::new().unwrap();
    let host = temp.path().join("nika");
    fs::write(&host, "").unwrap();
    // Another name next to the host is not the app.
    fs::write(temp.path().join("nika-app-old"), "").unwrap();

    assert_eq!(resolved_app(&host), None);
}

/// A live client outside every agent's tree that started before its accept and runs `exe`.
fn client_running(exe: PathBuf) -> PeerFacts {
    PeerFacts {
        pid: 900,
        alive: true,
        start: Some(ProcStart(10)),
        accepted_at: ProcStart(20),
        chain: ChainResult::Root,
        outside_claude: false,
        exe: Some(exe),
    }
}

#[test]
fn pos_the_process_that_runs_the_app_is_an_app_peer() {
    let app = own_exe_realpath().unwrap();
    assert!(app_peers(Some(app.clone()))(&client_running(app.clone())));
    // Started in the very tick of the accept.
    let at_accept = PeerFacts {
        start: Some(ProcStart(20)),
        ..client_running(app.clone())
    };
    assert!(app_peers(Some(app))(&at_accept));
}

#[test]
fn neg_no_peer_is_an_app_peer_without_an_app_or_with_another_program() {
    let temp = TempDir::new().unwrap();
    let app = own_exe_realpath().unwrap();
    let other = temp.path().join(APP_NAME);
    assert!(!app_peers(None)(&client_running(app.clone())));
    assert!(!app_peers(Some(other))(&client_running(app.clone())));
    let unnamed = PeerFacts {
        exe: None,
        ..client_running(app.clone())
    };
    assert!(!app_peers(Some(app))(&unnamed));
}

#[test]
fn neg_a_peer_that_the_facts_do_not_prove_is_not_an_app_peer() {
    let app = own_exe_realpath().unwrap();
    let proven = client_running(app.clone());
    let unproven = [
        PeerFacts {
            alive: false,
            ..proven.clone()
        },
        PeerFacts {
            start: None,
            ..proven.clone()
        },
        // Started after the accept: not the process that connected.
        PeerFacts {
            start: Some(ProcStart(21)),
            ..proven.clone()
        },
        PeerFacts {
            chain: ChainResult::Unresolved,
            ..proven.clone()
        },
        PeerFacts {
            chain: ChainResult::Agent(AgentId::from_bytes([1; 8])),
            ..proven
        },
    ];
    for facts in unproven {
        assert!(!app_peers(Some(app.clone()))(&facts), "{facts:?}");
    }
}

#[test]
fn pos_a_shutdown_ends_the_wait_while_a_client_is_connected() {
    let (events, inbox) = mpsc::channel();
    let clock = Arc::new(SystemClock);
    let server = Arc::new(assemble(Owner::Uid(1000), PROTO, os_identity(None), clock));
    events.send(Event::Connection(Connection::Opened)).unwrap();
    events.send(Event::Shutdown).unwrap();
    // Read only by a wait that went past the shutdown; it ends that wait with another outcome.
    events.send(Event::Claim(Change::Replaced)).unwrap();

    let outcome = wait(&inbox, &server, &Sessions::new(), Duration::from_secs(60));

    assert!(matches!(outcome, Ok(RunOutcome::Exited)), "{outcome:?}");
}

#[test]
fn neg_a_host_job_that_cannot_be_made_stops_the_host_as_a_hardening_failure() {
    // 2 is `ENOENT` on Unix and `ERROR_FILE_NOT_FOUND` on Windows: `NotFound` on both.
    assert_eq!(
        host_job_failure(&io::Error::from_raw_os_error(2)),
        HostError::Hardening(HardeningError {
            kind: io::ErrorKind::NotFound,
            code: Some(2),
        })
    );
    assert_eq!(
        host_job_failure(&io::Error::from(io::ErrorKind::PermissionDenied)),
        HostError::Hardening(HardeningError {
            kind: io::ErrorKind::PermissionDenied,
            code: None,
        })
    );
}

/// This process, as a client the host has just accepted.
#[cfg(unix)]
fn this_process() -> crate::features::sessions::AcceptedView {
    crate::features::sessions::AcceptedView {
        pid: std::process::id(),
        at: nika_kernel::proc::ProcStart(u64::MAX),
        start: nika_platform::procinfo::start_time(std::process::id()).ok(),
        exe: None,
    }
}

#[test]
#[cfg(unix)]
fn neg_the_host_reads_a_client_in_its_own_tree_as_unresolved_and_serve_does_not() {
    // The adapter of the running host knows the host's own process: this one.
    let host = host_peers();
    assert_eq!(
        host.facts(&this_process(), &[]).chain,
        ChainResult::Unresolved
    );
    // `serve` starts no agent, so nothing of its process is an agent's stray: the plain
    // adapter reads the same client as the user's.
    assert_eq!(
        os_peers().facts(&this_process(), &[]).chain,
        ChainResult::Root
    );
}

#[test]
fn neg_a_host_with_no_job_is_refused_as_a_hardening_failure_not_taken_for_a_root() {
    assert_eq!(
        require_host_job(None::<u8>),
        Err(HostError::Hardening(HardeningError {
            kind: io::ErrorKind::NotFound,
            code: None,
        }))
    );
    assert_eq!(require_host_job(Some(7_u8)), Ok(7));
}

#[test]
fn pos_the_host_job_is_made_once_and_asking_again_is_not_an_error() {
    // On Windows the first call puts this test process in the job, and the second changes
    // nothing; elsewhere both do nothing.
    assert!(host_job_kill_on_close().is_ok());
    assert!(host_job_kill_on_close().is_ok());
}

#[test]
fn pos_stage_order() {
    let server = assemble(
        Owner::Uid(1000),
        PROTO,
        os_identity(None),
        Arc::new(SystemClock),
    );
    assert_eq!(
        server.stage_names(),
        [
            "decode", "version", "identity", "caps", "rate", "alive", "args"
        ]
    );
}

#[test]
fn pos_the_host_feature_registers_exactly_its_four_ops() {
    let table = Arc::new(host::register(
        OpTable::new(),
        &Arc::new(HostService::new(
            HostInfo {
                version: "1".to_owned(),
                pid: 1,
            },
            Arc::new(Sessions::new()),
            PROTO,
        )),
    ));
    assert_eq!(
        table.ops(),
        [
            OpName::Hello,
            OpName::Ping,
            OpName::Status,
            OpName::Shutdown
        ]
    );
    // The ops of the other features are not among them: they register their own.
    assert!(table.get(OpName::AgentSpawn).is_none());
    assert!(table.get(OpName::HookDeliver).is_none());
}
