//! The `nika` binary: its commands, `attach`, `hook` and `_host`.
#![forbid(unsafe_code)]

mod args;
mod cmd;
mod exit;
mod out;

use std::ffi::OsString;
use std::process::ExitCode;

use crate::args::Command;

/// What a usage error says: one line.
const USAGE_LINE: &str = "usage: nika <status [--json] | spawn <name> <model> <brief> | \
                          attach <name> | projects <list [--json] | add <dir> | remove <key>> | \
                          help | --version>";

/// What `nika help` prints.
const HELP: &str = "\
nika: the agents of this machine, from a terminal

usage:
  nika status [--json]   list the agents; starts the host when none runs
  nika spawn <name> <model> <brief>
                         start an agent in the project of this folder;
                         <brief> is a file, or - to read stdin
  nika attach <name>     show the running agent <name> of this folder's project in this
                         terminal and type to it; Ctrl-] leaves, the agent goes on
  nika projects list [--json]
                         list the projects nika knows
  nika projects add <dir>
                         add a folder as a project
  nika projects remove <key>
                         take a project off the list; its folder stays
  nika help              show this text
  nika --version         show the version
";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let code = match args::parse(&args) {
        Some(Command::Help) => out::stdout(|w| w.write_all(HELP.as_bytes())),
        Some(Command::Version) => {
            out::stdout(|w| writeln!(w, "nika {}", env!("CARGO_PKG_VERSION")))
        }
        Some(Command::Status { json }) => cmd::status::run(json),
        Some(Command::Spawn(args)) => cmd::spawn::run(&args),
        Some(Command::Attach(args)) => cmd::attach::run(&args),
        Some(Command::Projects(command)) => cmd::projects::run(&command),
        Some(Command::Host(timing)) => cmd::host::run(timing),
        Some(Command::Hook(args)) => cmd::hook::run(&args),
        None => {
            out::error(format_args!("{USAGE_LINE}"));
            exit::USAGE
        }
    };
    ExitCode::from(code)
}
