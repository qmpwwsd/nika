//! Screens that the machine of `fake-claude` cannot draw, fed to the terminal as output of the
//! program: the dialogs of the Stop and End tests.

use super::keys::tests::Agent;
use crate::features::sessions::TerminalSink;

const SPINNER: &str = "\u{273b} Kneading\u{2026} (3s \u{b7} \u{2193} 12 tokens)";

pub(super) const SELECT: &str =
    "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel";

/// A question with its notes field open.
pub(super) fn notes(rule: &str) -> Vec<&str> {
    vec![
        rule,
        "Which shape?",
        "",
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} n to add notes \u{b7} \
         Tab to switch questions \u{b7} ctrl+g to edit in Vim \u{b7} Esc to cancel",
    ]
}

/// Puts `rows` below the row of a running turn on the screen, as output of the program.
pub(super) fn show(agent: &Agent, rows: &[&str]) {
    let all = [&[SPINNER], rows].concat();
    let drawn = format!("\x1b[2J\x1b[H{}", all.join("\r\n"));
    agent.rig.terminal.feed(drawn.as_bytes());
    // A reading that a client may see is there before the call.
    agent.rig.terminal.fresh().unwrap();
}

pub(super) fn rule() -> String {
    "\u{2500}".repeat(120)
}

/// A question step with `footer` as its last row.
pub(super) fn question<'a>(rule: &'a str, footer: &'a str) -> Vec<&'a str> {
    vec![
        rule,
        "\x1b[7m \u{2610} Project \x1b[0m",
        "",
        "Which project should I open?",
        "",
        "\u{276f} 1. acme-api",
        "  2. web-shop",
        "  3. \x1b[2mType something.\x1b[0m",
        rule,
        "  4. Chat about this",
        "",
        footer,
    ]
}

/// The three dialogs that nika cannot read, by name.
pub(super) fn unread() -> [(&'static str, Vec<String>); 3] {
    let rule = rule();
    let title = format!("  {}", "\u{2500}".repeat(116));
    let exit = [
        "Done planning.",
        "",
        &title,
        "   Exit plan mode?",
        "",
        "    Claude wants to exit plan mode",
        "",
        "    \u{276f} 1. Yes, and switch to default (ask each time) for this session",
        "      2. No",
    ];
    let nudge = [
        &rule,
        "  Teach auto mode about your environment?",
        "",
        "  Auto mode works better when it knows your environment.",
        "",
        "  \u{276f} 1. Yes",
        "    2. Not now",
        "    3. Don't show again",
        "",
        "  Enter to confirm \u{b7} Esc to cancel",
        &rule,
        "\u{276f}",
        &rule,
        "  -- INSERT -- \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)",
    ];
    let cut = [
        "  3. Type something.",
        &rule,
        "  4. Chat about this",
        "",
        SELECT,
    ];
    let owned = |rows: &[&str]| rows.iter().map(|&row| row.to_owned()).collect();
    [
        ("the exit question", owned(&exit)),
        ("the nudge", owned(&nudge)),
        ("a question cut off", owned(&cut)),
    ]
}

/// Claude's own question about imports.
pub(super) fn imports(rule: &str) -> Vec<&str> {
    vec![
        rule,
        "  Allow external CLAUDE.md file imports?",
        "  External imports:",
        "    /work/shared/rules/one.md",
        "  \u{276f} No, disable external imports",
        "    Yes, allow external imports",
        "  enter to confirm \u{b7} esc to disable",
    ]
}
