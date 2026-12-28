//! The rule `typing`: every byte for an agent's program goes through the guarded writer. Each
//! way to a terminal's input is named only in the files that may use it.
//!
//! One named exception: `nika-platform/src/pty/cursor_reply.rs` answers `ConPTY`'s first cursor
//! query with `ESC[1;1R` before the program runs (R-9.3). It writes to the pty itself, under none
//! of the names below, and `typing_tests` holds it to that one write.

use std::path::Path;

use super::{Source, TEST_GATES, Violation, is_gated, violation};

const WRITER: &str = "crates/nika-host/src/features/sessions/app/writer.rs";
const TERMINAL: &str = "crates/nika-host/src/features/sessions/app/terminal.rs";
const PTY: &str = "crates/nika-host/src/features/sessions/infra/pty.rs";
const PORTS: &str = "crates/nika-host/src/features/sessions/domain/terminal.rs";
const STATE: &str = "crates/nika-host/src/features/sessions/app/terminal/state.rs";
const VIEWERS: &str = "crates/nika-host/src/features/sessions/app/viewers.rs";
const STREAM: &str = "crates/nika-host/src/features/control/app/stream.rs";

/// Each way to the input, and the files that may name it. An entry that ends in `/` is a folder.
/// The first way that a line names is the one reported.
const WAYS: [(&str, &[&str]); 7] = [
    ("type_raw", &[TERMINAL, WRITER]),
    ("Permit(", &[WRITER]),
    (
        "take_writer",
        &[
            "crates/nika-platform/src/pty.rs",
            "crates/nika-platform/src/pty/",
            PTY,
        ],
    ),
    ("TermInput for ", &[PTY]),
    ("TermInput", &[PORTS, TERMINAL, STATE, PTY]),
    // A person's bytes pass with no check but the end: only a view of a person brings them.
    ("person_typed", &[WRITER, VIEWERS]),
    ("type_from_view", &[VIEWERS, STREAM]),
];

/// Every use of a way to the input outside its files, in the code that a build ships.
pub(super) fn typing(root: &Path, sources: &[Source]) -> Vec<Violation> {
    let mut out = Vec::new();
    for source in sources {
        if is_test_file(source) && is_gated(root, sources, source, &TEST_GATES) {
            continue;
        }
        let file = source.file.to_string_lossy().replace('\\', "/");
        for (n, line) in source.code.lines().enumerate() {
            let outside = WAYS.iter().find(|(way, allowed)| {
                names(line, way) && !allowed.iter().any(|entry| covers(entry, &file))
            });
            if let Some((way, _)) = outside {
                let detail = format!("`{way}` outside the guarded writer's road");
                out.push(violation(&source.file, n + 1, "typing", detail));
            }
        }
    }
    out
}

/// Whether the path says that the file holds tests or a fake.
fn is_test_file(source: &Source) -> bool {
    let Some((name, folders)) = source.parts.split_last() else {
        return false;
    };
    let named = name == "tests" || name == "fake" || name.ends_with("_tests");
    named || folders.iter().any(|folder| folder == "tests")
}

fn covers(entry: &str, file: &str) -> bool {
    file == entry || (entry.ends_with('/') && file.starts_with(entry))
}

/// Whether `line` holds `way` as a word of its own.
fn names(line: &str, way: &str) -> bool {
    let part_of_a_name = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(way).any(|(at, _)| {
        let goes_on =
            way.ends_with(part_of_a_name) && line[at + way.len()..].starts_with(part_of_a_name);
        !line[..at].ends_with(part_of_a_name) && !goes_on
    })
}
