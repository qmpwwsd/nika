//! The `fake-claude` binary: a scripted stand-in for claude in nika's tests. Cargo builds it only
//! with the `test-fakes` feature, so a shipped build never holds it (S21).
#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    fake_claude::run()
}
