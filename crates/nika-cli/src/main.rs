//! The `nika` binary: its commands, `attach`, `hook` and `_host`.
#![forbid(unsafe_code)]

mod args;
mod cmd;
mod exit;
mod out;

use std::ffi::OsString;
use std::process::ExitCode;

use crate::args::Command;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let code = match args::parse(&args) {
        Some(Command::Host(timing)) => cmd::host::run(timing),
        None => {
            out::error(format_args!("usage: nika _host"));
            exit::USAGE
        }
    };
    ExitCode::from(code)
}
