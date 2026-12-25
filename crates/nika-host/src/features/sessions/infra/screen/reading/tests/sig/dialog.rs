//! The state of a dialog step in the signature.

use super::super::{Ask, Reading, read, rule};
use super::pointer;
use crate::features::sessions::domain::terminal::{Screens, TermSize};
use crate::features::sessions::infra::screen::VtScreens;

/// The footer of a question step, on one row.
const FOOTER: &str = "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel";

/// A question step with one tab.
struct Question {
    title: &'static str,
    multi: bool,
    /// The option, or the text row (3), with the pointer.
    focus: usize,
    /// The first option is checked.
    checked: bool,
    typed: Option<&'static str>,
    text_checked: bool,
    footer: Vec<&'static str>,
    cols: u16,
}

impl Default for Question {
    fn default() -> Self {
        Self {
            cols: 120,
            title: "Which project should I open?",
            multi: false,
            focus: 1,
            checked: false,
            typed: None,
            text_checked: false,
            footer: vec![FOOTER],
        }
    }
}

impl Question {
    fn row(&self, n: usize, on: bool, label: &str) -> String {
        let check = match (self.multi, on) {
            (false, _) => "",
            (true, true) => "[\u{2714}] ",
            (true, false) => "[ ] ",
        };
        format!("{} {n}. {check}{label}", pointer(self.focus == n))
    }

    fn read(&self) -> Reading {
        let strip = if self.multi {
            "\u{2190} \x1b[7m \u{2610} Project \x1b[0m  \u{2714} Submit  \u{2192}"
        } else {
            "\x1b[7m \u{2610} Project \x1b[0m"
        };
        let placeholder = if self.multi {
            "\x1b[2mType something\x1b[0m"
        } else {
            "\x1b[2mType something.\x1b[0m"
        };
        let line = "\u{2500}".repeat(usize::from(self.cols));
        let mut rows = vec![
            "\u{23fa} I have a question first.".to_owned(),
            String::new(),
            line.clone(),
            strip.to_owned(),
            String::new(),
            self.title.to_owned(),
            String::new(),
            self.row(1, self.checked, "acme-api"),
            self.row(2, false, "web-shop"),
            self.row(3, self.text_checked, self.typed.unwrap_or(placeholder)),
        ];
        if self.multi {
            rows.push("     Submit".to_owned());
        }
        rows.extend([line, "  4. Chat about this".to_owned(), String::new()]);
        rows.extend(self.footer.iter().map(|&row| row.to_owned()));
        let mut screen = VtScreens.open();
        screen.resize(TermSize::new(self.cols, 40).expect("a size"));
        screen.feed(rows.join("\r\n").as_bytes());
        screen.reading()
    }
}

const DIALOG: Option<Ask> = Some(Ask::Dialog {
    notes_open: false,
    bypass: false,
});

/// Both drawings are dialogs nika reads and their signatures differ.
fn apart(one: &Question, other: &Question) {
    let (one, other) = (one.read(), other.read());
    assert_eq!((one.ask, other.ask), (DIALOG, DIALOG));
    assert_ne!(one.sig, other.sig);
}

#[test]
fn pos_the_sig_names_the_question() {
    let other = Question {
        title: "Which tool should I open?",
        ..Question::default()
    };
    apart(&Question::default(), &other);
    assert_eq!(
        Question::default().read().sig,
        Question::default().read().sig
    );
}

#[test]
fn pos_the_sig_changes_with_the_pointer_of_a_dialog() {
    let other = Question {
        focus: 2,
        ..Question::default()
    };
    apart(&Question::default(), &other);
}

#[test]
fn pos_the_sig_changes_with_the_vim_insert_of_a_wrapped_dialog_footer() {
    // In 40 columns each first row has no room for the next word, as Claude wraps it.
    let wrapped = |footer| Question {
        footer,
        cols: 40,
        ..Question::default()
    };
    let plain = wrapped(vec![
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc",
        "to cancel",
    ]);
    let insert = wrapped(vec![
        "-- INSERT -- \u{b7} Enter to select \u{b7} \u{2191}/\u{2193} to",
        "navigate",
    ]);
    assert_eq!((plain.read().vim, insert.read().vim), (None, None));
    apart(&plain, &insert);
}

#[test]
fn pos_the_sig_changes_with_a_checked_option() {
    let multi = |checked| Question {
        multi: true,
        checked,
        ..Question::default()
    };
    apart(&multi(false), &multi(true));
}

#[test]
fn pos_the_sig_changes_with_the_typed_text_of_the_text_row() {
    let typed = |typed| Question {
        focus: 3,
        typed,
        ..Question::default()
    };
    apart(&typed(Some("alpha")), &typed(Some("beta")));
    apart(&typed(None), &typed(Some("alpha")));
}

#[test]
fn pos_the_sig_changes_with_the_check_of_the_text_row() {
    let multi = |text_checked| Question {
        multi: true,
        typed: Some("alpha"),
        text_checked,
        ..Question::default()
    };
    apart(&multi(false), &multi(true));
}

/// A step with a preview beside its options, with `preview` in the box and `note` on the Notes
/// row.
fn with_preview(preview: &str, note: &str) -> Reading {
    let beside = |left: &str, right: String| format!("{left:<34}{right}");
    let dash = "\u{2500}".repeat(42);
    let line = rule();
    let rows = [
        "\u{23fa} I have a question first.".to_owned(),
        String::new(),
        line.clone(),
        "\u{2190} \x1b[48;5;153m\x1b[38;5;16m \u{2610} Shape \x1b[0m  \u{2610} Size  \
         \u{2714} Submit  \u{2192}"
            .to_owned(),
        String::new(),
        "Pick a shape".to_owned(),
        String::new(),
        beside("\u{276f} 1. Oval", format!("\u{250c}{dash}\u{2510}")),
        beside("  2. Box", format!("\u{2502} {preview:<40} \u{2502}")),
        beside("  3. Star", format!("\u{2514}{dash}\u{2518}")),
        String::new(),
        beside("", format!("Notes: {note}")),
        String::new(),
        line,
        "  Chat about this".to_owned(),
        String::new(),
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} n to add notes \u{b7} \
         Tab to switch questions \u{b7} Esc to cancel"
            .to_owned(),
    ];
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let reading = read(&rows);
    assert_eq!(reading.ask, DIALOG);
    reading
}

#[test]
fn pos_the_sig_changes_with_the_preview_and_with_its_note() {
    let base = with_preview("( oval )", "press n to add notes").sig;
    assert_ne!(base, with_preview("[ box ]", "press n to add notes").sig);
    assert_ne!(base, with_preview("( oval )", "round, please").sig);
    assert_eq!(base, with_preview("( oval )", "press n to add notes").sig);
}
