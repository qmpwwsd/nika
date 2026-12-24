//! The screen of Claude's auto-mode nudge above the input box, as texts.

pub(crate) const TITLE: &str = "  Teach auto mode about your environment?";
pub(crate) const FOOT: &str = "  Enter to confirm \u{b7} Esc to cancel";
pub(crate) const MODE: &str = "  -- INSERT -- \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)";

pub(crate) fn rule() -> String {
    "\u{2500}".repeat(40)
}

fn owned(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| (*row).to_owned()).collect()
}

/// The nudge above the input box. `inside` are the box rows, `status` the rows between the lower
/// rule and the mode line.
pub(crate) fn nudge_of(inside: &[String], status: &[String], mode_line: &str) -> Vec<String> {
    let rule = rule();
    let top = owned(&[
        "\u{23fa} All done.",
        "",
        &rule,
        TITLE,
        "",
        "  Auto mode works better when it knows your environment.",
        "",
        "  \u{276f} 1. Yes",
        "    2. Not now",
        "    3. Don't show again",
        "",
        FOOT,
        &rule,
    ]);
    [
        &top,
        inside,
        std::slice::from_ref(&rule),
        status,
        &[mode_line.to_owned()],
    ]
    .concat()
}

pub(crate) fn nudge() -> Vec<String> {
    nudge_of(&owned(&["\u{276f}"]), &[], MODE)
}
