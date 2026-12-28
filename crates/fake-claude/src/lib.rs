//! `fake-claude`: a scripted stand-in for claude in nika's tests. It takes claude's argv, plays the
//! script that the brief names and posts the hooks that the `--settings` JSON lists, over http or
//! as a command. It writes what it did, one line per fact, to stdout and to `fake-claude.out` in
//! its working folder, which tests read because the host reads and drops the PTY output.
//!
//! Dev-only (S21): `nika-cli` builds the binary only with `test-fakes`, and a shipped build holds
//! none of this crate. It may use `std::net`, and only `serde_json` and `sha2` besides `std`.
#![forbid(unsafe_code)]

mod args;
mod hooks;
pub mod machine;
mod net;
mod out;
mod scenario;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod tui;

use std::ffi::OsString;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::hooks::{FromSettings, Hooks};
use crate::out::{Out, Report};
use crate::scenario::{Clock, RealClock, Run};

/// The file in the working folder where every line is also written, created with mode 0600 on
/// Unix and appended to.
pub const OUT_FILE: &str = "fake-claude.out";

/// The exit code of a usage error.
const USAGE: u8 = 2;

/// The exit code of a record that could not be written.
const RECORD_FAILED: u8 = 1;

/// A secret-looking key that the S22 test looks for in nika's log and state. Built from its
/// parts when called, never written as one text, so no source file or scan holds it.
#[must_use]
pub fn canary() -> String {
    let secret = "0123456789abcdef".repeat(2);
    ["sk", "ant", "api03", "nikacanary", secret.as_str()].join("-")
}

/// The line that fake-claude writes for a brief that no scenario names: `brief <length> <sha256>`,
/// the length in bytes and the hash over the same bytes, in lowercase hex.
#[must_use]
pub fn brief_line(brief: &str) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(brief.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in &digest {
        hex.push(char::from(DIGITS[usize::from(byte >> 4)]));
        hex.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    format!("brief {} {hex}", brief.len())
}

/// Runs fake-claude as the process it is: the real argv, folder, stdin, environment, clock and
/// record.
pub fn run() -> ExitCode {
    let argv: Vec<OsString> = std::env::args_os().skip(1).collect();
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            // With no folder there is no record to keep; only stderr can say why.
            let mut out = Report::new(PathBuf::new(), io::sink(), io::stderr());
            out.complain(&format!("no working folder: {error}"));
            return ExitCode::from(RECORD_FAILED);
        }
    };
    let env = |name: &str| std::env::var(name).ok();
    let mut out = Report::new(cwd.join(OUT_FILE), io::stdout(), io::stderr());
    let mut clock = RealClock::start();
    let stdin = io::stdin();
    let code = run_args(
        &argv,
        &cwd,
        &mut stdin.lock(),
        |settings| FromSettings::new(settings, &env),
        &mut clock,
        &mut out,
    );
    ExitCode::from(code)
}

/// The program with its world passed in. `make_hooks` builds the hooks from the `--settings` JSON.
/// Returns the exit code.
pub(crate) fn run_args<H: Hooks>(
    argv: &[OsString],
    cwd: &Path,
    input: &mut dyn BufRead,
    make_hooks: impl FnOnce(Value) -> H,
    clock: &mut dyn Clock,
    out: &mut dyn Out,
) -> u8 {
    let given = match args::parse(argv) {
        Ok(parsed) => parsed,
        Err(why) => {
            out.complain(why);
            return USAGE;
        }
    };
    let mut hooks = make_hooks(given.settings.clone());
    let cwd = cwd.to_string_lossy();
    let plan = scenario::plan(&given.brief);
    let mut run = Run {
        args: &given,
        cwd: &cwd,
        hooks: &mut hooks,
        clock,
        input,
        out,
    };
    match run.play(&plan) {
        Ok(code) => code,
        Err(error) => {
            out.complain(&format!("cannot write the record: {error}"));
            RECORD_FAILED
        }
    }
}
