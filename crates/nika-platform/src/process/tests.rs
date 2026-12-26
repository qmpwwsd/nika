//! Tests of the detached start. They run on the OS they are built for: macOS locally, Linux and
//! Windows in CI.
//!
//! A detached child has no stdin, stdout or stderr, so it cannot talk to the test. The child is
//! this test binary run again on [`helper_reports_its_env_and_session`], which writes what it
//! sees to a file whose path is the last argument. libtest takes that argument for one more test
//! filter, which matches nothing. The helper does nothing unless the last argument is a file
//! with the name [`REPORT_NAME`], so a plain `--ignored` run is harmless. The test waits for the
//! file's last line, `end`, checking every 20 ms for at most 10 s.

use std::ffi::OsStr;
use std::fs;
use std::io;
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use super::{HOST_ENV_KEEP, WINDOWS_ENV_KEEP, spawn_detached};
use crate::testing::TempDir;

/// The file name of a helper's report.
const REPORT_NAME: &str = "child-report.txt";
/// The last line of a complete report.
const END: &str = "end";

/// Foundation, which `press-and-hold` links into this test binary on macOS, adds this name to the
/// environment of its own process when it loads. nika does not pass it on: it is not on the list
/// a child is given.
const FOUNDATION_NAME: &str = "__CF_USER_TEXT_ENCODING";

/// Whether `name` is one the child gave itself.
fn added_by_the_child(name: &str) -> bool {
    cfg!(all(target_os = "macos", feature = "press-and-hold")) && name == FOUNDATION_NAME
}

/// The detached child's entry point. Started by [`run_helper`] only.
#[test]
#[ignore = "helper process of the process tests, started by them through spawn_detached"]
fn helper_reports_its_env_and_session() {
    let Some(path) = std::env::args_os()
        .next_back()
        .filter(|arg| Path::new(arg).file_name() == Some(OsStr::new(REPORT_NAME)))
    else {
        return;
    };
    // Names only, never values.
    let mut lines: Vec<String> = std::env::vars_os()
        .map(|(name, _)| format!("env={}", name.to_string_lossy()))
        .collect();
    #[cfg(unix)]
    {
        lines.push(format!("pid={}", std::process::id()));
        lines.push(format!("sid={}", session_of_this_process()));
        lines.push(format!("stdio_null={}", stdio_is_null()));
        // Every open descriptor above the standard three, by the file it names.
        lines.extend(
            (3..1024)
                .filter_map(try_fstat)
                .map(|st| format!("open_file={}", file_of(&st))),
        );
    }
    lines.push(END.to_owned());
    fs::write(path, lines.join("\n") + "\n").unwrap();
}

/// The id of the session of this process, from `getsid(0)`.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "getsid is the one call that tells which session a process leads"
)]
fn session_of_this_process() -> i64 {
    // SAFETY: `getsid(0)` takes no pointer and reads only the calling process.
    i64::from(unsafe { libc::getsid(0) })
}

/// The `stat` of the descriptor `fd`, `None` when it is not open.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "fstat fills a struct this function owns, the one way to compare descriptors by what they are"
)]
fn try_fstat(fd: RawFd) -> Option<libc::stat> {
    // SAFETY: an all-zero `stat` is a valid value; `fstat` overwrites it.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: `st` is a live out pointer for the length of the call, and a descriptor that is not
    // open makes `fstat` return an error.
    let rc = unsafe { libc::fstat(fd, &raw mut st) };
    (rc == 0).then_some(st)
}

/// The `stat` of the open descriptor `fd`.
#[cfg(unix)]
fn fstat(fd: RawFd) -> libc::stat {
    try_fstat(fd).unwrap_or_else(|| panic!("fstat({fd}): {}", io::Error::last_os_error()))
}

/// The file a `stat` names: its device and its inode.
#[cfg(unix)]
fn file_of(st: &libc::stat) -> String {
    format!("{}:{}", st.st_dev, st.st_ino)
}

/// A second descriptor of `file`, at 100 or above and without the close-on-exec flag, as a shell
/// leaves one open for every program it starts.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "fcntl(F_DUPFD) is the one way to make a descriptor that a child inherits"
)]
fn inheritable_copy(file: &fs::File) -> OwnedFd {
    // SAFETY: `fcntl(F_DUPFD)` takes an open descriptor, borrowed from `file`, and an integer.
    let fd = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, 100) };
    assert!(fd >= 100, "fcntl(F_DUPFD): {}", io::Error::last_os_error());
    // SAFETY: `fd` was made by the call above and nothing else owns or closes it.
    unsafe { OwnedFd::from_raw_fd(fd) }
}

/// Whether descriptors 0, 1 and 2 of this process are the null device.
#[cfg(unix)]
fn stdio_is_null() -> bool {
    let null_file = fs::File::open("/dev/null").unwrap();
    let null = fstat(null_file.as_raw_fd());
    (0..=2).all(|fd| {
        let st = fstat(fd);
        (st.st_mode & libc::S_IFMT) == libc::S_IFCHR && st.st_rdev == null.st_rdev
    })
}

/// What a helper wrote.
struct Report {
    /// The names of its environment variables.
    env: Vec<String>,
    /// Its process id and the id of its session (Unix).
    #[cfg(unix)]
    pid_and_sid: (i64, i64),
    /// Whether its stdin, stdout and stderr are the null device (Unix).
    #[cfg(unix)]
    stdio_null: bool,
    /// The files of its open descriptors above 2 (Unix).
    #[cfg(unix)]
    open_files: Vec<String>,
}

/// Starts the helper through [`spawn_detached`] with `keep_env`, and waits for its report.
fn run_helper(keep_env: &[&str]) -> Report {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join(REPORT_NAME);
    let exe = std::env::current_exe().unwrap();
    // `nika_platform::process::tests` becomes `process::tests`, the name libtest knows.
    let (_, module) = module_path!().split_once("::").unwrap();
    let name = format!("{module}::helper_reports_its_env_and_session");
    spawn_detached(
        &exe,
        &["--ignored", "--exact", &name, path.to_str().unwrap()],
        keep_env,
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let text = loop {
        match fs::read_to_string(&path) {
            Ok(text) if text.ends_with(&format!("{END}\n")) => break text,
            Ok(_) => {}
            Err(e) => assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}"),
        }
        assert!(
            Instant::now() < deadline,
            "the detached child wrote no complete report within 10 s"
        );
        thread::sleep(Duration::from_millis(20));
    };
    parse(&text)
}

/// The report's lines as names and numbers.
fn parse(text: &str) -> Report {
    let env = text
        .lines()
        .filter_map(|line| line.strip_prefix("env="))
        .map(str::to_owned)
        .collect();
    #[cfg(unix)]
    let number = |key: &str| -> i64 {
        text.lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap()
            .parse()
            .unwrap()
    };
    Report {
        env,
        #[cfg(unix)]
        pid_and_sid: (number("pid="), number("sid=")),
        #[cfg(unix)]
        stdio_null: text.lines().any(|line| line == "stdio_null=true"),
        #[cfg(unix)]
        open_files: text
            .lines()
            .filter_map(|line| line.strip_prefix("open_file="))
            .map(str::to_owned)
            .collect(),
    }
}

/// Whether two variable names are the same on this OS: Windows ignores the case.
fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Whether `name` is one of `names`.
fn has_name<S: AsRef<str>>(names: &[S], name: &str) -> bool {
    names.iter().any(|n| same_name(n.as_ref(), name))
}

#[test]
fn pos_the_windows_keep_list_has_the_claude_config_folder() {
    // `<claude dir>` comes from `CLAUDE_CONFIG_DIR` on every OS, so a host needs it on Windows.
    assert!(WINDOWS_ENV_KEEP.contains(&"CLAUDE_CONFIG_DIR"));
}

#[test]
fn pos_host_env_keep_is_exactly_the_agreed_list() {
    // The base list of the design (10.3, Q1) in its order, then nika's own folders. An added or
    // a dropped name is a change of what a host inherits and must change this test.
    #[cfg(unix)]
    let agreed: &[&str] = &[
        "PATH",
        "HOME",
        "USER",
        "LOGNAME",
        "SHELL",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "TMPDIR",
        "CLAUDE_CONFIG_DIR",
        "NIKA_CONFIG_DIR",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "XDG_RUNTIME_DIR",
    ];
    #[cfg(windows)]
    let agreed: &[&str] = &[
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
        "PATH",
        "CLAUDE_CONFIG_DIR",
        "NIKA_CONFIG_DIR",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "XDG_RUNTIME_DIR",
    ];
    assert_eq!(HOST_ENV_KEEP, agreed);
}

#[test]
fn neg_host_env_keep_holds_no_secret_and_no_repeat() {
    for name in [
        "ANTHROPIC_API_KEY",
        "GITHUB_TOKEN",
        "AWS_SECRET_ACCESS_KEY",
        "SSH_AUTH_SOCK",
        "NPM_TOKEN",
    ] {
        assert!(!has_name(HOST_ENV_KEEP, name), "{name}");
    }
    for (i, a) in HOST_ENV_KEEP.iter().enumerate() {
        assert_ne!(*a, "");
        assert!(!has_name(&HOST_ENV_KEEP[i + 1..], a), "{a} is listed twice");
    }
}

#[test]
fn pos_detached_child_gets_only_the_kept_env() {
    let report = run_helper(HOST_ENV_KEEP);
    // nika hands the child no name of the framework's.
    assert!(!has_name(HOST_ENV_KEEP, FOUNDATION_NAME));
    // Everything the child has is on the list.
    for name in report.env.iter().filter(|name| !added_by_the_child(name)) {
        assert!(has_name(HOST_ENV_KEEP, name), "{name} is not on the list");
    }
    // PATH is on the list and set where the tests run, so the child has it.
    assert!(has_name(&report.env, "PATH"), "{:?}", report.env);
    // The test process has names that are not on the list (cargo sets `CARGO_PKG_NAME` and more
    // for every test run), and the child has none of them.
    let stray: Vec<String> = std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .filter(|name| !has_name(HOST_ENV_KEEP, name) && !added_by_the_child(name))
        .collect();
    assert!(!stray.is_empty(), "the test process has no unlisted name");
    for name in &stray {
        assert!(!has_name(&report.env, name), "{name} reached the child");
    }
}

#[test]
fn neg_detached_child_gets_no_name_that_is_not_set_here() {
    // A name on the list that this process does not have is not invented for the child.
    #[cfg_attr(
        not(windows),
        expect(
            unused_mut,
            reason = "SystemRoot is added on Windows only, where a child with no environment may fail to load"
        )
    )]
    let mut keep = vec!["PATH", "NIKA_TEST_NAME_THAT_IS_NOT_SET"];
    #[cfg(windows)]
    keep.push("SystemRoot");
    assert!(std::env::var_os("NIKA_TEST_NAME_THAT_IS_NOT_SET").is_none());
    let report = run_helper(&keep);
    assert!(has_name(&report.env, "PATH"), "{:?}", report.env);
    assert!(!has_name(&report.env, "NIKA_TEST_NAME_THAT_IS_NOT_SET"));
    assert!(!has_name(&keep, FOUNDATION_NAME));
    for name in report.env.iter().filter(|name| !added_by_the_child(name)) {
        assert!(has_name(&keep, name), "{name} is not on the list");
    }
}

#[cfg(unix)]
#[test]
fn pos_detached_child_is_a_session_leader() {
    let report = run_helper(HOST_ENV_KEEP);
    let (pid, sid) = report.pid_and_sid;
    assert_ne!(pid, i64::from(std::process::id()));
    // It leads a session of its own: its session id is its own process id, and no signal sent to
    // the process group of the caller reaches it.
    assert_eq!(sid, pid);
    assert_ne!(sid, session_of_this_process());
}

#[cfg(unix)]
#[test]
fn pos_detached_child_has_the_null_device_for_stdio() {
    let report = run_helper(HOST_ENV_KEEP);
    // The caller's pipes and terminal are not the child's: it cannot hold them open or write to
    // them after the caller has gone.
    assert!(report.stdio_null);
}

#[cfg(unix)]
#[test]
fn neg_detached_child_gets_no_descriptor_of_the_caller() {
    // Without this, a host would hold the pipe of a caller's shell redirection (`3>&1`) open
    // for as long as it runs.
    let tmp = TempDir::new().unwrap();
    let marker = fs::File::create(tmp.path().join("marker")).unwrap();
    let copy = inheritable_copy(&marker);
    let held = file_of(&fstat(copy.as_raw_fd()));
    let report = run_helper(HOST_ENV_KEEP);
    assert!(
        !report.open_files.contains(&held),
        "the child holds the caller's file {held}: {:?}",
        report.open_files
    );
}

#[test]
fn neg_detached_start_of_a_missing_program_is_an_error() {
    let tmp = TempDir::new().unwrap();
    let missing = tmp.path().join("no-such-program");
    let e = spawn_detached(&missing, &[], HOST_ENV_KEEP).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
}
