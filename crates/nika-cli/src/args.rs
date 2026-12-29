//! The command line: `status`, `spawn`, `attach`, `projects`, `help` and `--version` for people,
//! and `_host` and `hook`, which the other parts of nika start.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use nika_host::{DEFAULT_CONN_IDLE, DEFAULT_HOLD_TIMEOUT, Transport};
use nika_kernel::commands::COMMANDS;
#[cfg(feature = "test-fakes")]
use nika_kernel::ids::ProjectKey;
use nika_kernel::proto::{PROTO, Proto};

use crate::cmd::projects::ProjectsCmd;
use crate::cmd::{attach, spawn};

/// How long the host stays up with no connection open.
const IDLE_EXIT: Duration = Duration::from_secs(60);

/// How often the host looks whether its lock and its socket are still at their paths.
const INODE_CHECK_EVERY: Duration = Duration::from_secs(5);

/// The host's timing, protocol and desktop app. Only a test build can change them from the command
/// line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Timing {
    pub(crate) idle_exit: Duration,
    pub(crate) inode_check_every: Duration,
    pub(crate) proto: Proto,
    /// A test's stand-in for the desktop app; `None` leaves the installed one.
    pub(crate) app_exe: Option<PathBuf>,
    /// How long a connection that is not the app's may send nothing.
    pub(crate) conn_idle: Duration,
    /// How long the host keeps a permission request of an agent before it lets it go with `{}`.
    pub(crate) hold_timeout: Duration,
    /// How Claude reaches the host with its hooks.
    pub(crate) transport: Transport,
    /// The projects a test gives the host, each with its key and its folder.
    #[cfg(feature = "test-fakes")]
    pub(crate) projects: Vec<(ProjectKey, PathBuf)>,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            idle_exit: IDLE_EXIT,
            inode_check_every: INODE_CHECK_EVERY,
            proto: PROTO,
            app_exe: None,
            conn_idle: DEFAULT_CONN_IDLE,
            hold_timeout: DEFAULT_HOLD_TIMEOUT,
            transport: Transport::H1,
            #[cfg(feature = "test-fakes")]
            projects: Vec::new(),
        }
    }
}

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// List the commands.
    Help,
    /// Print the version.
    Version,
    /// List the agents, as JSON when `json` is set.
    Status { json: bool },
    /// Start an agent.
    Spawn(spawn::Args),
    /// Show a running agent in this terminal and type to it.
    Attach(attach::Args),
    /// List, add or remove projects.
    Projects(ProjectsCmd),
    /// Be the host.
    Host(Timing),
    /// Deliver a hook of Claude to the host. Whatever follows is the command's to read: it is
    /// never a usage error, since Claude takes exit code 2 as a refusal.
    Hook(Vec<OsString>),
}

/// Whether `word` is one of the command table's.
pub(crate) fn is_word(word: &str) -> bool {
    COMMANDS.iter().any(|command| command.word == word)
}

/// Reads the arguments after the program's name; `None` is a usage error.
pub(crate) fn parse(args: &[OsString]) -> Option<Command> {
    let (command, rest) = args.split_first()?;
    let word = command.to_str()?;
    // A flag, not a word of the table.
    if word == "--version" {
        return rest.is_empty().then_some(Command::Version);
    }
    if !is_word(word) {
        return None;
    }
    match word {
        "_host" if rest.is_empty() => Some(Command::Host(Timing::default())),
        "_host" => extras(rest).map(Command::Host),
        "status" => match rest {
            [] => Some(Command::Status { json: false }),
            [option] if option == "--json" => Some(Command::Status { json: true }),
            _ => None,
        },
        "spawn" => match rest {
            [name, model, brief] => Some(Command::Spawn(spawn::Args {
                name: name.clone(),
                model: model.clone(),
                brief: brief.clone(),
            })),
            _ => None,
        },
        "attach" => match rest {
            [name] => Some(Command::Attach(attach::Args { name: name.clone() })),
            _ => None,
        },
        "projects" => projects(rest).map(Command::Projects),
        "hook" => Some(Command::Hook(rest.to_vec())),
        "help" if rest.is_empty() => Some(Command::Help),
        _ => None,
    }
}

/// Reads what follows `projects`.
fn projects(rest: &[OsString]) -> Option<ProjectsCmd> {
    let (verb, rest) = rest.split_first()?;
    match (verb.to_str()?, rest) {
        ("list", []) => Some(ProjectsCmd::List { json: false }),
        ("list", [option]) if option == "--json" => Some(ProjectsCmd::List { json: true }),
        ("add", [dir]) => Some(ProjectsCmd::Add { dir: dir.clone() }),
        // A key that is not text is no key.
        ("remove", [key]) => Some(ProjectsCmd::Remove {
            key: key.to_str()?.to_owned(),
        }),
        _ => None,
    }
}

/// The settings a test build reads after `_host`.
#[cfg(feature = "test-fakes")]
fn extras(rest: &[OsString]) -> Option<Timing> {
    crate::cmd::host_fakes::parse(rest)
}

/// A release build takes nothing after `_host`.
#[cfg(not(feature = "test-fakes"))]
fn extras(_rest: &[OsString]) -> Option<Timing> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn pos_host_takes_the_standard_timing() {
        let timing = Timing {
            idle_exit: Duration::from_secs(60),
            inode_check_every: Duration::from_secs(5),
            proto: Proto(1, 0),
            app_exe: None,
            conn_idle: Duration::from_secs(60),
            hold_timeout: Duration::from_secs(600),
            transport: Transport::H1,
            #[cfg(feature = "test-fakes")]
            projects: Vec::new(),
        };
        assert_eq!(parse(&words(&["_host"])), Some(Command::Host(timing)));
    }

    #[test]
    fn pos_the_commands_for_people_are_read() {
        for (args, command) in [
            (&["help"][..], Command::Help),
            (&["--version"], Command::Version),
            (&["status"], Command::Status { json: false }),
            (&["status", "--json"], Command::Status { json: true }),
        ] {
            assert_eq!(parse(&words(args)), Some(command), "{args:?}");
        }
    }

    #[test]
    fn pos_hook_takes_whatever_follows_it() {
        for args in [&["hook", "Stop"][..], &["hook"], &["hook", "Stop", "x"]] {
            assert_eq!(
                parse(&words(args)),
                Some(Command::Hook(words(&args[1..]))),
                "{args:?}"
            );
        }
    }

    #[test]
    fn pos_spawn_takes_a_name_a_model_and_a_brief() {
        let command = Command::Spawn(spawn::Args {
            name: "demo".into(),
            model: "claude-haiku-5-5".into(),
            brief: "-".into(),
        });

        let parsed = parse(&words(&["spawn", "demo", "claude-haiku-5-5", "-"]));

        assert_eq!(parsed, Some(command));
    }

    #[test]
    fn pos_attach_takes_a_name() {
        let command = Command::Attach(attach::Args {
            name: "demo".into(),
        });

        assert_eq!(parse(&words(&["attach", "demo"])), Some(command));
    }

    #[test]
    fn pos_projects_lists_adds_and_removes() {
        for (args, command) in [
            (&["list"][..], ProjectsCmd::List { json: false }),
            (&["list", "--json"], ProjectsCmd::List { json: true }),
            (&["add", "demo"], ProjectsCmd::Add { dir: "demo".into() }),
            (
                &["remove", "1111111111111111"],
                ProjectsCmd::Remove {
                    key: "1111111111111111".to_owned(),
                },
            ),
        ] {
            let args = [&["projects"], args].concat();

            let parsed = parse(&words(&args));

            assert_eq!(parsed, Some(Command::Projects(command)), "{args:?}");
        }
    }

    /// One command line that `parse` takes for each word of the table.
    fn sample(word: &str) -> &'static [&'static str] {
        match word {
            "status" => &["status"],
            "spawn" => &["spawn", "demo", "claude-haiku-5-5", "-"],
            "attach" => &["attach", "demo"],
            "projects" => &["projects", "list"],
            "help" => &["help"],
            "hook" => &["hook"],
            "_host" => &["_host"],
            _ => &[],
        }
    }

    #[test]
    fn pos_parse_answers_to_every_word_of_the_table() {
        for command in COMMANDS {
            let word = command.word;
            assert!(is_word(word), "{word}");
            assert!(parse(&words(sample(word))).is_some(), "{word}");
        }
    }

    #[test]
    fn neg_parse_answers_to_no_word_outside_the_table() {
        for word in ["serve", "tmux", "Status", "", "_run-agent"] {
            assert!(!is_word(word), "{word:?}");
            assert_eq!(parse(&words(&[word])), None, "{word:?}");
        }
    }

    #[test]
    fn pos_help_lists_every_public_word_and_no_hidden_one() {
        let help = crate::help_text();
        for command in COMMANDS {
            let line = format!("  nika {}", command.word);
            assert_eq!(help.contains(&line), command.usage.is_some(), "{line}");
        }
        assert!(help.contains("  nika --version"), "{help}");
        assert!(!help.contains("_host"), "{help}");
    }

    #[test]
    fn neg_anything_else_is_a_usage_error() {
        for args in [
            &[][..],
            &["host"],
            &["spawn"],
            &["spawn", "a", "b"],
            &["spawn", "a", "b", "c", "d"],
            &["attach"],
            &["attach", "a", "b"],
            &["projects"],
            &["projects", "add"],
            &["projects", "add", "a", "b"],
            &["projects", "remove"],
            &["projects", "remove", "a", "b"],
            &["projects", "list", "-x"],
            &["projects", "zap"],
            &["Status"],
            &["--help"],
            &["version"],
            &["help", "status"],
            &["--version", "x"],
            &["status", "x"],
            &["status", "--ended"],
            &["status", "--json=1"],
            &["status", "--json", "--json"],
            &["_host", "x"],
            &["_host", "_host"],
        ] {
            assert_eq!(parse(&words(args)), None, "{args:?}");
        }
    }
}
