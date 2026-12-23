//! `nika _host` as a process: one host per state folder, `host.json`, idle exit and the watch over
//! the socket and the lock. Every host runs in its own temp folder (see `common`).

mod common;

use std::fs::{self, File};
use std::thread;
use std::time::Duration;

#[cfg(unix)]
use common::HostProcess;
use common::{DEADLINE, Sandbox, TestResult, hello, wait_until};
use nika_kernel::client::ClientError;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{PROTO, Proto};
use nika_platform::lock::FileLock;
#[cfg(windows)]
use nika_platform::paths::pipe_base_name;
use nika_platform::private_fs::{ensure_private_dir, write_private_atomic};
use nika_platform::procinfo::start_time;
use nika_platform::user::current_owner;
use serde_json::json;

/// The time a second host has to see that it must not run.
const LOSER_DEADLINE: Duration = Duration::from_secs(2);

/// How long a host must be seen to keep running before a test believes it stays up.
const SETTLE: Duration = Duration::from_millis(200);

#[test]
fn pos_host_starts_writes_host_json_and_answers() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":1000}"#)?;
    let record = sandbox.wait_for(&mut host)?;
    let mut client = record.connect()?;
    let reply = hello(&mut client, PROTO)?;
    assert_eq!(reply.host.pid, host.pid());
    assert_eq!(record.pid, reply.host.pid);
    assert_eq!(record.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(record.proto, (1, 0));
    assert_eq!(record.start, start_time(host.pid())?.0);
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(sandbox.host_json())?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(
            record.endpoint,
            sandbox.run_dir().join("host.sock").to_string_lossy()
        );
    }
    // Under `test-fakes` the pipe name is one per state folder, never the user's.
    #[cfg(windows)]
    assert_eq!(
        record.endpoint,
        pipe_base_name(&format!("test:{}", sandbox.state_dir().display()))
    );
    drop(client);
    host.exits_cleanly()
}

#[test]
fn pos_host_start_makes_the_config_folder() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":1000}"#)?;
    sandbox.wait_for(&mut host)?;
    let config = sandbox.root().join("c").join("nika");
    assert!(config.is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&config)?.permissions().mode() & 0o777, 0o700);
    }
    host.exits_cleanly()
}

#[test]
fn pos_two_racing_starts_leave_one_host() -> TestResult {
    let sandbox = Sandbox::new()?;
    let config = r#"{"idle_ms":3000}"#;
    let mut first = sandbox.host(config)?;
    let mut second = sandbox.host(config)?;
    let pids = [first.pid(), second.pid()];
    let record = sandbox.wait_for_one_of(pids)?;
    let mut client = record.connect()?;
    let winner = hello(&mut client, PROTO)?.host.pid;
    let (winner, loser) = if winner == first.pid() {
        (&mut first, &mut second)
    } else {
        assert_eq!(winner, second.pid());
        (&mut second, &mut first)
    };
    let (status, stderr) = loser.exit_within(LOSER_DEADLINE)?;
    assert_eq!(status.code(), Some(0), "stderr: {stderr}");
    assert!(winner.running()?);
    drop(client);
    winner.exits_cleanly()
}

#[test]
fn pos_second_host_exits_0_while_the_lock_is_held() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut first = sandbox.host(r#"{"idle_ms":3000}"#)?;
    let record = sandbox.wait_for(&mut first)?;
    let mut client = record.connect()?;
    hello(&mut client, PROTO)?;
    let mut second = sandbox.host(r#"{"idle_ms":3000}"#)?;
    let (status, stderr) = second.exit_within(LOSER_DEADLINE)?;
    assert_eq!(status.code(), Some(0), "stderr: {stderr}");
    assert_eq!(
        sandbox.record()?.map(|record| record.pid),
        Some(first.pid())
    );
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    drop(client);
    first.exits_cleanly()
}

#[test]
fn neg_second_host_refuses_while_host_json_names_a_live_host() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut first = sandbox.host(r#"{"idle_ms":1000,"inode_ms":600000}"#)?;
    let record = sandbox.wait_for(&mut first)?;
    let mut client = record.connect()?;
    hello(&mut client, PROTO)?;
    // The first host keeps running, but its lock and its socket are no longer at their paths, so
    // only `host.json` can stop a second host.
    fs::rename(sandbox.lock_path(), sandbox.run_dir().join("host.lock.old"))?;
    #[cfg(unix)]
    fs::rename(
        sandbox.run_dir().join("host.sock"),
        sandbox.run_dir().join("host.sock.old"),
    )?;
    let mut second = sandbox.host(r#"{"idle_ms":3000}"#)?;
    let (status, stderr) = second.exit_within(LOSER_DEADLINE)?;
    assert_eq!(status.code(), Some(0), "stderr: {stderr}");
    assert_eq!(
        sandbox.record()?.map(|record| record.pid),
        Some(first.pid())
    );
    #[cfg(unix)]
    assert!(!sandbox.run_dir().join("host.sock").exists());
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    drop(client);
    first.exits_cleanly()
}

/// The pid of a `nika` process that has ended.
fn dead_pid(sandbox: &Sandbox) -> TestResult<u32> {
    let mut child = sandbox.nika(&[]).spawn()?;
    let pid = child.id();
    child.wait()?;
    Ok(pid)
}

#[test]
fn pos_host_json_naming_a_dead_pid_does_not_block() -> TestResult {
    let sandbox = Sandbox::new()?;
    let owner = current_owner()?;
    let stale = json!({
        "pid": dead_pid(&sandbox)?,
        "start": 1,
        "version": "0.0.0",
        "proto": [1, 0],
        "endpoint": "gone",
    });
    ensure_private_dir(&sandbox.run_dir(), &owner)?;
    write_private_atomic(
        &sandbox.run_dir(),
        "host.json",
        stale.to_string().as_bytes(),
        &owner,
    )?;
    let mut host = sandbox.host(r#"{"idle_ms":1000}"#)?;
    let record = sandbox.wait_for(&mut host)?;
    let mut client = record.connect()?;
    assert_eq!(hello(&mut client, PROTO)?.host.pid, host.pid());
    drop(client);
    host.exits_cleanly()
}

/// Unix only: a named pipe has no file that could be moved away.
#[cfg(unix)]
#[test]
fn neg_socket_swap_is_rebound_within_the_check_period() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":3000,"inode_ms":100}"#)?;
    let record = sandbox.wait_for(&mut host)?;
    let mut old = record.connect()?;
    hello(&mut old, PROTO)?;
    let socket = sandbox.run_dir().join("host.sock");
    fs::rename(&socket, sandbox.run_dir().join("host.sock.old"))?;
    let pid = host.pid();
    wait_until(Duration::from_secs(1), || {
        let Ok(mut client) = record.connect() else {
            return Ok(false);
        };
        Ok(hello(&mut client, PROTO)?.host.pid == pid)
    })?;
    assert_eq!(old.call(OpName::Ping, json!({}))?, json!({}));
    drop(old);
    host.exits_cleanly()?;
    assert!(
        !socket.exists(),
        "the host removed the socket it bound again"
    );
    Ok(())
}

/// Unix only: a named pipe has no file that could be moved away. The host's log is where the notice
/// of the rebind goes, in a private folder and file of the state folder.
#[cfg(unix)]
#[test]
fn pos_rebind_notice_is_logged() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":3000,"inode_ms":100}"#)?;
    sandbox.wait_for(&mut host)?;
    fs::rename(
        sandbox.run_dir().join("host.sock"),
        sandbox.run_dir().join("host.sock.old"),
    )?;
    let logs = sandbox.state_dir().join("logs");
    let log = logs.join("host.log");
    wait_until(Duration::from_secs(2), || {
        Ok(fs::read_to_string(&log).is_ok_and(|text| text.contains(" rebound what=socket\n")))
    })?;
    assert_eq!(fs::metadata(&logs)?.permissions().mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(&log)?.permissions().mode() & 0o777, 0o600);
    host.exits_cleanly()
}

/// The events of the host's log so far, each with its time cut off.
fn logged_events(sandbox: &Sandbox) -> Vec<String> {
    let log = sandbox.state_dir().join("logs").join("host.log");
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once(' ').map(|(_, event)| event.to_owned()))
        .collect()
}

/// The policy a real host applies to itself is the one its log names: the DACL on Windows, none
/// elsewhere (the Linux line goes on with the Yama scope, so only the start of it is compared).
/// `started` comes first, and only the host that won the claim writes either line.
#[test]
fn pos_the_log_of_a_real_host_names_its_pid_and_the_policy_it_applied() -> TestResult {
    let policy = if cfg!(windows) {
        "windows-dacl"
    } else {
        "none"
    };
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":3000}"#)?;
    sandbox.wait_for(&mut host)?;
    let hardening = format!("hardening policy={policy} ");
    wait_until(DEADLINE, || {
        Ok(logged_events(&sandbox)
            .iter()
            .any(|event| event.starts_with(&hardening)))
    })?;

    let events = logged_events(&sandbox);
    let started = format!(
        "started version={} pid={}",
        env!("CARGO_PKG_VERSION"),
        host.pid()
    );
    let started_at = events.iter().position(|event| *event == started);
    let hardening_at = events
        .iter()
        .position(|event| event.starts_with(&hardening));
    assert!(
        started_at.is_some() && started_at < hardening_at,
        "started, then hardening: {events:?}"
    );
    host.exits_cleanly()
}

#[test]
fn neg_lock_swap_is_relocked() -> TestResult {
    let sandbox = Sandbox::new()?;
    let owner = current_owner()?;
    let mut host = sandbox.host(r#"{"idle_ms":3000,"inode_ms":100}"#)?;
    let record = sandbox.wait_for(&mut host)?;
    let mut client = record.connect()?;
    hello(&mut client, PROTO)?;
    fs::rename(sandbox.lock_path(), sandbox.run_dir().join("host.lock.old"))?;
    wait_until(Duration::from_secs(1), || Ok(sandbox.lock_path().exists()))?;
    // The host does not end over it, and gets time to take the new file's lock. A fixed wait is
    // the allowed exception here: a probe would take the lock itself and make the host leave.
    thread::sleep(SETTLE);
    assert!(host.running()?);
    assert!(FileLock::try_acquire(&sandbox.lock_path(), &owner)?.is_none());
    drop(client);
    host.exits_cleanly()
}

#[test]
fn neg_host_that_cannot_relock_exits() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":30000,"inode_ms":100}"#)?;
    sandbox.wait_for(&mut host)?;
    // Another holder takes a new lock file and puts it at the lock's path.
    let new = sandbox.run_dir().join("host.lock.new");
    let file = File::create(&new)?;
    file.try_lock()?;
    fs::rename(sandbox.lock_path(), sandbox.run_dir().join("host.lock.old"))?;
    fs::rename(&new, sandbox.lock_path())?;
    let (status, stderr) = host.exit_within(Duration::from_secs(2))?;
    assert_eq!(status.code(), Some(0), "stderr: {stderr}");
    assert!(!sandbox.host_json().exists());
    Ok(())
}

/// Checks that `host` ended with code 1 and one line on stderr.
#[cfg(unix)]
fn assert_failed_with_one_line(host: &mut HostProcess, within: Duration) -> TestResult {
    let (status, stderr) = host.exit_within(within)?;
    assert_eq!(status.code(), Some(1), "stderr: {stderr}");
    assert_eq!(stderr.lines().count(), 1, "stderr: {stderr}");
    assert!(stderr.starts_with("nika: "), "stderr: {stderr}");
    Ok(())
}

/// Unix only: Windows refuses to rename a folder while the lock file in it is open.
#[cfg(unix)]
#[test]
fn neg_host_whose_run_folder_is_removed_exits() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":30000,"inode_ms":100}"#)?;
    sandbox.wait_for(&mut host)?;
    fs::rename(sandbox.run_dir(), sandbox.state_dir().join("run.old"))?;
    assert_failed_with_one_line(&mut host, Duration::from_secs(2))?;
    assert!(!sandbox.run_dir().exists(), "the folder is not made again");
    Ok(())
}

/// Unix only: Windows needs a privilege to make a link.
#[cfg(unix)]
#[test]
fn neg_host_whose_lock_becomes_a_link_exits() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":30000,"inode_ms":100}"#)?;
    sandbox.wait_for(&mut host)?;
    let elsewhere = sandbox.root().join("elsewhere");
    let link = sandbox.run_dir().join("host.lock.link");
    std::os::unix::fs::symlink(&elsewhere, &link)?;
    fs::rename(&link, sandbox.lock_path())?;
    assert_failed_with_one_line(&mut host, Duration::from_secs(2))?;
    assert!(!elsewhere.exists(), "nothing is made through the link");
    Ok(())
}

/// Unix only: Windows needs a privilege to make a link.
#[cfg(unix)]
#[test]
fn neg_linked_run_folder_refuses_to_start() -> TestResult {
    let sandbox = Sandbox::new()?;
    let elsewhere = sandbox.root().join("elsewhere");
    fs::create_dir(&elsewhere)?;
    fs::create_dir_all(sandbox.state_dir())?;
    std::os::unix::fs::symlink(&elsewhere, sandbox.run_dir())?;
    let mut host = sandbox.host(r#"{"idle_ms":1000}"#)?;
    assert_failed_with_one_line(&mut host, DEADLINE)?;
    assert_eq!(fs::read_dir(&elsewhere)?.count(), 0);
    Ok(())
}

#[test]
fn pos_idle_host_exits_and_removes_its_socket_and_host_json() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":200}"#)?;
    sandbox.wait_for(&mut host)?;
    host.exits_cleanly()?;
    assert!(!sandbox.host_json().exists());
    #[cfg(unix)]
    assert!(!sandbox.run_dir().join("host.sock").exists());
    Ok(())
}

#[test]
fn neg_open_connection_keeps_the_host_up() -> TestResult {
    let sandbox = Sandbox::new()?;
    // The limit is also the time this test has to connect, so it is not too short.
    let mut host = sandbox.host(r#"{"idle_ms":500}"#)?;
    let record = sandbox.wait_for(&mut host)?;
    let mut client = record.connect()?;
    hello(&mut client, PROTO)?;
    // Two idle limits pass with the connection open.
    thread::sleep(Duration::from_secs(1));
    assert!(host.running()?);
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    drop(client);
    host.exits_cleanly()
}

#[test]
fn pos_test_config_proto_is_announced() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":1000,"proto":[2,0]}"#)?;
    let record = sandbox.wait_for(&mut host)?;
    assert_eq!(record.proto, (2, 0));
    let mut client = record.connect()?;
    assert_eq!(hello(&mut client, Proto(2, 0))?.proto, Proto(2, 0));
    // A client of another major is told the host's protocol.
    let mut old = record.connect()?;
    assert_eq!(
        hello(&mut old, PROTO),
        Err(ClientError::ProtoMismatch {
            host: Proto(2, 0),
            agents: 0
        })
    );
    drop((client, old));
    host.exits_cleanly()
}

#[test]
fn neg_other_arguments_are_a_usage_error_and_create_nothing() -> TestResult {
    let sandbox = Sandbox::new()?;
    let bad: [&[&str]; 7] = [
        &[],
        &["status", "--ended"],
        &["_host", "extra"],
        &["_host", "--test-config"],
        &["_host", "--test-config", "{bad"],
        &["_host", "--test-config", r#"{"unknown":1}"#],
        &["_host", "--test-config", "{}", "extra"],
    ];
    for args in bad {
        let output = sandbox.nika(args).output()?;
        let stderr = String::from_utf8(output.stderr)?;
        assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
        assert_eq!(stderr.lines().count(), 1, "{args:?}: {stderr}");
    }
    assert!(!sandbox.state_dir().exists());
    Ok(())
}

/// Set only by the test that runs this binary as the prober: the pid of the host to ask.
#[cfg(windows)]
const PROBE_PID_VAR: &str = "NIKA_TEST_PROBE_PID";

/// Windows only: the DACL a real `_host` puts on itself keeps a process of the same user out of
/// its memory. The prober is a copy of this test binary in its own process, which takes the debug
/// privilege out of its token for good (so nothing but the DACL decides) and asks for
/// `PROCESS_VM_READ` on the host and, as a control, on itself.
#[cfg(windows)]
#[test]
fn neg_s3_a_process_without_the_debug_privilege_cannot_read_the_memory_of_a_real_host() -> TestResult
{
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":3000}"#)?;
    sandbox.wait_for(&mut host)?;
    let mut prober = std::process::Command::new(std::env::current_exe()?);
    prober
        .args([
            "--ignored",
            "--exact",
            "helper_probes_the_host",
            "--nocapture",
        ])
        .env_clear()
        .env(PROBE_PID_VAR, host.pid().to_string());
    // A Windows process started with no environment at all may fail to load its libraries.
    if let Some(root) = std::env::var_os("SystemRoot") {
        prober.env("SystemRoot", root);
    }

    let ran = prober.output()?;

    // The words too: a helper that no test name matches exits 0 without having done anything.
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains("probe host=denied own=ok"),
        "{}: {said}{}",
        ran.status,
        String::from_utf8_lossy(&ran.stderr)
    );
    host.exits_cleanly()
}

/// The prober of the test above. It does nothing when no pid is given.
#[cfg(windows)]
#[test]
#[ignore = "helper process of neg_s3_a_process_without_the_debug_privilege_cannot_read_the_memory_of_a_real_host, which starts it"]
fn helper_probes_the_host() -> TestResult {
    use std::io::{self, Write};

    use nika_platform::testing::windows::probe_process;

    let Some(pid) = std::env::var_os(PROBE_PID_VAR) else {
        return Ok(());
    };
    let pid: u32 = pid.into_string().map_err(|_| "not a pid")?.parse()?;
    let host = probe_process("vm-read", pid);
    let own = probe_process("vm-read", std::process::id());
    writeln!(io::stdout(), "probe host={host} own={own}")?;
    Ok(())
}
