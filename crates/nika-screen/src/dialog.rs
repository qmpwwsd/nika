//! Claude's question dialog, read from the screen whole or not at all.
//!
//! The port of `readDialogScreen` and `stripOf` of `src/dialog.js` of 0.x, for the question
//! step. The review, the plan, "Switch model?" and a step with a preview are recognised and
//! unreadable until Tasks 7 and 8 of E4.1 read them. Every rule that makes a step unreadable is
//! a safety rule: a step is answered only when the screen shows it in full.

mod ask;
mod identity;
mod question;
mod rows;
mod shape;
mod strip;

use std::collections::BTreeSet;

use crate::marks::{follow_up_shown, survey_shown};
use crate::prompt::permission_prompt;
use crate::screen::Screen;

#[cfg(test)]
pub(crate) use identity::identity;
pub use strip::{Strip, strip};

/// The most tabs a strip has.
const TABS_MAX: usize = 8;
/// The highest option number: a digit answers without Enter.
const NUMBER_MAX: u64 = 9;
const HEADER_MAX: usize = 40;
const QUESTION_MAX: usize = 500;
const LABEL_MAX: usize = 200;
const DESC_MAX: usize = 500;
const ANSWER_MAX: usize = 500;
/// A narrower pane is not read.
const MIN_COLS: usize = 20;
/// The most rows from the strip down to the footer.
const SPAN_MAX: usize = 160;
/// Free text in a multi-select question, on its last tab only (live check T0c run B of 0.x).
const MULTI_OTHER: bool = true;

/// Which dialog is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    /// A question of `AskUserQuestion`, or its review.
    Ask,
    /// The plan approval of `ExitPlanMode`.
    Plan,
}

/// Why a step is unreadable. When several hold, the first in this order is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    /// The top is off screen: more rows can show it.
    Cut,
    /// Claude shortened a text with an ellipsis.
    Clipped,
    /// A row may be cut at the pane's edge, or the pane is too narrow.
    Wide,
    /// The options are not numbered 1 to k, or above 9.
    Numbers,
    /// The strip has no single current tab.
    Tab,
    /// A shape nika does not read.
    Layout,
    /// Claude's feedback survey is on screen: it takes digits.
    Survey,
}

/// A dialog on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    /// Not read exactly. `kind` is `None` for the shapes without a form.
    Unreadable {
        /// Which dialog, when known.
        kind: Option<DialogKind>,
        /// The first reason that holds.
        reason: Reason,
    },
    /// Read in full.
    Ready(Box<Step>),
}

/// One step of a dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// 16 hex digits over the content of the step: the focus, the checks, the typed text and
    /// `top` are not in it.
    pub sig: String,
    /// The dialog mentions bypass: it is answered only in the terminal.
    pub bypass: bool,
    /// The row a crop of the terminal view starts at.
    pub top: usize,
    /// Claude's text input is in vim insert mode.
    pub insert: bool,
    /// Where the pointer is.
    pub focus: Option<Focus>,
    /// What the step holds.
    pub body: Body,
}

/// Where the pointer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The numbered row, the text row and the chat row included.
    Option(u8),
    /// The button of a multi-select question.
    Button,
    /// The unnumbered `Chat about this` of a step with a preview.
    Chat,
}

/// The kinds of step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// A question.
    Question(Question),
    /// The review of the answers.
    Review(Review),
    /// The plan approval.
    Plan(Plan),
    /// "Switch model?".
    Switch(Switch),
}

/// The review of the answers. Task 7 of E4.1 fills it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review;

/// The plan approval. Task 7 of E4.1 fills it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan;

/// "Switch model?". Task 7 of E4.1 fills it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switch;

/// The preview of a question step. Task 8 of E4.1 fills it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview;

/// A tab of the strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// Its header.
    pub header: String,
    /// Its question has an answer.
    pub answered: bool,
}

/// An option of a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Its number.
    pub n: u8,
    /// Its label.
    pub label: String,
    /// The rows under the label.
    pub description: Option<String>,
    /// Its box is checked, or a single-select answer is ticked on it.
    pub checked: bool,
}

/// The free-text row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRow {
    /// Its number.
    pub n: u8,
    /// The typed text; `None` while the placeholder shows.
    pub value: Option<String>,
    /// Its box is checked, or it is the ticked answer.
    pub checked: bool,
}

/// The button of a multi-select question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// On every tab but the last.
    Next,
    /// On the last tab.
    Submit,
}

/// A question step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The tabs of the strip.
    pub tabs: Vec<Tab>,
    /// The index of the current tab.
    pub current: usize,
    /// The question's text.
    pub question: String,
    /// Several options can be checked.
    pub multi: bool,
    /// The options.
    pub options: Vec<Choice>,
    /// The free-text row.
    pub text_row: Option<TextRow>,
    /// The number of `Chat about this`.
    pub chat: Option<u8>,
    /// The button of a multi-select question.
    pub button: Option<Button>,
    /// The preview beside the options.
    pub preview: Option<Preview>,
}

impl Question {
    /// Whether the strip has one tab.
    #[must_use]
    pub fn single(&self) -> bool {
        self.tabs.len() == 1
    }

    /// Whether free text may be typed: always in a single-select question, in a multi-select
    /// one only on the last tab (`MULTI_OTHER` of 0.x). Never on a step with a preview.
    #[must_use]
    pub fn other_allowed(&self) -> bool {
        let last = self.current + 1 == self.tabs.len();
        self.preview.is_none() && (!self.multi || (MULTI_OTHER && last))
    }
}

/// The dialog at the bottom of the screen. `None` when there is none, or while a permission
/// prompt parses.
#[must_use]
pub fn dialog(screen: &Screen) -> Option<Dialog> {
    if permission_prompt(screen).is_some() {
        return None;
    }
    let shape = shape::shape_of(screen)?;
    let unreadable = |kind, reason| Some(Dialog::Unreadable { kind, reason });
    match shape.kind {
        shape::Kind::Nudge | shape::Kind::Exit | shape::Kind::Model => {
            unreadable(None, Reason::Layout)
        }
        shape::Kind::Plan => unreadable(Some(DialogKind::Plan), Reason::Layout),
        shape::Kind::Ask(_) | shape::Kind::Review => {
            let mut bad = BTreeSet::new();
            let step = ask::read(screen, &shape, &mut bad);
            if survey_shown(screen) || follow_up_shown(screen) {
                bad.insert(Reason::Survey);
            }
            match (bad.first().copied(), step) {
                (None, Some(step)) => Some(Dialog::Ready(Box::new(step))),
                (reason, _) => unreadable(Some(DialogKind::Ask), reason.unwrap_or(Reason::Layout)),
            }
        }
    }
}

/// Whether the bottom of the screen shows one of Claude's dialogs (`dialogOnScreen` of 0.x).
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the control of E5 asks this; no task of E4.1 does"
    )
)]
pub(crate) fn opt_shape(screen: &Screen) -> bool {
    shape::shape_of(screen).is_some()
}

#[cfg(test)]
mod tests;
