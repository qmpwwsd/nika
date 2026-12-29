//! The words `nika` answers to, in one table (D-85): the command line, its help and the deny list
//! of a sub-orchestrator read them from here.

/// One word `nika` answers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandWord {
    /// The word as typed after `nika`.
    pub word: &'static str,
    /// Its lines in the help, each ending in a newline; `None` hides it.
    pub usage: Option<&'static str>,
    /// Whether a sub-orchestrator may run it.
    pub sub_orchestrator: bool,
}

/// Every word `nika` answers to, in the order of the help. `usage: None` hides it.
pub const COMMANDS: &[CommandWord] = &[
    CommandWord {
        word: "status",
        usage: Some("  nika status [--json]   list the agents; starts the host when none runs\n"),
        sub_orchestrator: true,
    },
    CommandWord {
        word: "spawn",
        usage: Some(concat!(
            "  nika spawn <name> <model> <brief>\n",
            "                         start an agent in the project of this folder;\n",
            "                         <brief> is a file, or - to read stdin\n",
        )),
        sub_orchestrator: true,
    },
    CommandWord {
        word: "attach",
        usage: Some(concat!(
            "  nika attach <name>     show the running agent <name> of this folder's project in this\n",
            "                         terminal and type to it; Ctrl-] leaves, the agent goes on\n",
        )),
        sub_orchestrator: false,
    },
    CommandWord {
        word: "projects",
        usage: Some(concat!(
            "  nika projects list [--json]\n",
            "                         list the projects nika knows\n",
            "  nika projects add <dir>\n",
            "                         add a folder as a project\n",
            "  nika projects remove <key>\n",
            "                         take a project off the list; its folder stays\n",
        )),
        sub_orchestrator: false,
    },
    CommandWord {
        word: "help",
        usage: Some("  nika help              show this text\n"),
        sub_orchestrator: false,
    },
    CommandWord {
        word: "hook",
        usage: None,
        sub_orchestrator: false,
    },
    CommandWord {
        word: "_host",
        usage: None,
        sub_orchestrator: false,
    },
];

/// The words a sub-orchestrator is denied, in table order.
pub fn denied_to_sub_orchestrators() -> impl Iterator<Item = &'static str> {
    COMMANDS
        .iter()
        .filter(|command| !command.sub_orchestrator)
        .map(|command| command.word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_only_spawn_and_status_are_open_to_a_sub_orchestrator() {
        let denied: Vec<_> = denied_to_sub_orchestrators().collect();

        assert_eq!(denied, ["attach", "projects", "help", "hook", "_host"]);
        let open: Vec<_> = COMMANDS
            .iter()
            .filter(|command| command.sub_orchestrator)
            .map(|command| command.word)
            .collect();
        assert_eq!(open, ["status", "spawn"]);
    }

    #[test]
    fn neg_no_word_stands_twice_and_each_is_lower_case_letters_or_underscore() {
        for (index, command) in COMMANDS.iter().enumerate() {
            let word = command.word;
            assert!(
                !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{word:?}"
            );
            assert!(
                COMMANDS
                    .iter()
                    .skip(index + 1)
                    .all(|other| other.word != word),
                "{word} stands twice"
            );
        }
    }
}
