//! The real program refuses to start with an injected loader variable.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// The variables that name a folder the app could write to.
const FOLDERS: &[&str] = &[
    "HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    "NIKA_CONFIG_DIR",
    "CLAUDE_CONFIG_DIR",
    "TMPDIR",
    "TEMP",
    "TMP",
];

/// Ends the program when the test ends, also when an assertion fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct TempFolder(PathBuf);

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What one start of the program did.
struct Start {
    code: Option<i32>,
    last_line: String,
    made: Vec<String>,
}

fn start(case: usize, name: &str, value: &str) -> std::io::Result<Start> {
    let temp = TempFolder(
        std::env::temp_dir().join(format!("nika-app-guard-{}-{case}", std::process::id())),
    );
    fs::create_dir(&temp.0)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_nika-app"));
    // Nothing is inherited: cargo itself sets `DYLD_FALLBACK_LIBRARY_PATH`.
    command.env_clear();
    // Windows cannot load a program without it.
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    for folder in FOLDERS {
        command.env(folder, temp.0.join(folder));
    }
    command
        .env(name, value)
        .current_dir(&temp.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut running = Running(command.spawn()?);
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = running.0.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            break None;
        }
        thread::sleep(Duration::from_millis(10));
    };
    let mut errors = String::new();
    if status.is_some()
        && let Some(mut stderr) = running.0.stderr.take()
    {
        stderr.read_to_string(&mut errors)?;
    }
    Ok(Start {
        code: status.and_then(|status| status.code()),
        last_line: errors.lines().last().unwrap_or_default().to_owned(),
        made: names_in(&temp.0)?,
    })
}

fn names_in(dir: &Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    Ok(names)
}

#[test]
fn neg_the_app_refuses_injected_variables() {
    let cases = [
        // Empty: with a path the Linux loader prints its own line first.
        ("LD_PRELOAD", "", "LD_PRELOAD"),
        ("WEBVIEW2_X", "1", "WEBVIEW2_*"),
        ("LD_LIBRARY_PATH", "/x", "LD_LIBRARY_PATH"),
        // Empty for the same reason as `LD_PRELOAD`.
        ("LD_AUDIT", "", "LD_AUDIT"),
        ("DYLD_FALLBACK_LIBRARY_PATH", "/x", "DYLD_*"),
    ];
    for (case, (name, value, shown)) in cases.into_iter().enumerate() {
        let started = start(case, name, value);
        let Ok(started) = started else {
            unreachable!("{name}: the program starts")
        };
        assert_eq!(started.code, Some(1), "{name}");
        assert_eq!(
            started.last_line,
            format!("nika: refusing to start: {shown} is set"),
            "{name}"
        );
        assert_eq!(started.made, Vec::<String>::new(), "{name}");
    }
}
