//! The `nika` binary: its commands, `attach`, `hook` and `_host`.
#![forbid(unsafe_code)]

mod args;
mod cmd;
mod exit;
mod out;

use std::ffi::OsString;
use std::process::ExitCode;

use nika_kernel::commands::COMMANDS;

use crate::args::Command;

/// What a usage error says: one line.
const USAGE_LINE: &str = "usage: nika <status [--json] | spawn <name> <model> <brief> | \
                          attach <name> | projects <list [--json] | add <dir> | remove <key>> | \
                          help | --version>";

/// The first lines of `nika help`; the command table's lines follow.
const HELP_HEAD: &str = "nika: the agents of this machine, from a terminal\n\nusage:\n";

/// The last line of `nika help`: a flag, which is no word of the table.
const HELP_VERSION: &str = "  nika --version         show the version\n";

/// What `nika help` prints.
fn help_text() -> String {
    let mut text = String::from(HELP_HEAD);
    text.extend(COMMANDS.iter().filter_map(|command| command.usage));
    text.push_str(HELP_VERSION);
    text
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let code = match args::parse(&args) {
        Some(Command::Help) => out::stdout(|w| w.write_all(help_text().as_bytes())),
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

#[cfg(test)]
mod tests {
    use super::{COMMANDS, USAGE_LINE};

    /// The first word of each alternative of `nika <a | b | …>`; a `|` inside an alternative's
    /// own brackets does not split it.
    fn named_words(line: &str) -> Vec<&str> {
        let inner = line
            .strip_prefix("usage: nika <")
            .and_then(|rest| rest.strip_suffix('>'))
            .expect("the usage line is `usage: nika <…>`");
        let mut depth = 0_i32;
        inner
            .split(|c| {
                match c {
                    '<' | '[' => depth += 1,
                    '>' | ']' => depth -= 1,
                    _ => {}
                }
                c == '|' && depth == 0
            })
            .filter_map(|part| part.split_whitespace().next())
            .collect()
    }

    #[test]
    fn pos_the_usage_line_names_every_public_word_of_the_table_and_no_hidden_one() {
        let mut named = named_words(USAGE_LINE);
        // A flag, which is no word of the table.
        named.retain(|word| *word != "--version");
        let public: Vec<_> = COMMANDS
            .iter()
            .filter(|command| command.usage.is_some())
            .map(|command| command.word)
            .collect();

        assert_eq!(named, public);
    }
}
