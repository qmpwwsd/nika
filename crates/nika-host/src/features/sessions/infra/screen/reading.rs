//! What the parsers of `nika-screen` see, as a [`Reading`]. What they cannot read is `Unread` or
//! `Unknown`, never an idle screen.

use nika_kernel::ids::PermissionMode;
use nika_screen::Term;
use nika_screen::confirm::confirm_shown;
use nika_screen::dialog::{Body, Dialog, Step, dialog, notes_open};
use nika_screen::draft::{BoxMode, Draft, DraftText, draft};
use nika_screen::marks::{follow_up_shown, survey_shown};
use nika_screen::mode::{Footer, Mode, VimMark, footer, vim_mark};
use nika_screen::prompt::{bypass_window, permission_prompt};
use nika_screen::screen::Screen;
use nika_screen::turn::turn_running;

use crate::features::sessions::domain::reading::{
    Ask, BoxRead, BoxText, FooterRead, Reading, VimRead,
};

/// What the last row of Claude's history search says.
const HISTORY_HINT: &str = "Esc i / for slash commands";
/// How many of the non-blank rows at the bottom may hold that hint.
const HISTORY_ROWS: usize = 3;

/// The reading of what `term` shows.
pub(super) fn read(term: &Term) -> Reading {
    let screen = term.screen();
    let (ask, own_sig) = asked(&screen);
    let draft = draft(&screen);
    let unparsed = unparsed_rows(&screen, ask, draft.as_ref());
    let mut reading = Reading {
        footer: footer_read(footer(&screen)),
        vim: vim_mark(&screen).map(|mark| match mark {
            VimMark::Insert => VimRead::Insert,
            VimMark::Normal => VimRead::Normal,
        }),
        busy: turn_running(&screen),
        ask,
        survey: survey_shown(&screen) || follow_up_shown(&screen),
        history: history_shown(&screen),
        bypass_window: bypass_window(&screen),
        input: draft.map(box_read),
        alt: screen.alt,
        paste_mode: term.bracketed_paste(),
        sig: String::new(),
    };
    reading.sig = proof_sig(&reading, &own_sig, &unparsed);
    reading
}

fn footer_read(footer: Footer) -> FooterRead {
    let mode = match footer {
        Footer::Shell => return FooterRead::Shell,
        Footer::Unknown => return FooterRead::Unknown,
        Footer::Mode(mode) => mode,
    };
    FooterRead::Mode(match mode {
        Mode::Manual => PermissionMode::Manual,
        Mode::AcceptEdits => PermissionMode::AcceptEdits,
        Mode::Plan => PermissionMode::Plan,
        Mode::Auto => PermissionMode::Auto,
        Mode::DontAsk => PermissionMode::DontAsk,
        Mode::BypassPermissions => return FooterRead::Bypass,
    })
}

/// What Claude asks, with the signature of the prompt or of the dialog it could read.
fn asked(screen: &Screen) -> (Option<Ask>, String) {
    if let Some(prompt) = permission_prompt(screen) {
        let bypass = prompt.bypass;
        return (Some(Ask::Prompt { bypass }), prompt.sig);
    }
    let notes_open = notes_open(screen);
    match dialog(screen) {
        Some(Dialog::Ready(step)) => {
            let bypass = step.bypass;
            (Some(Ask::Dialog { notes_open, bypass }), step_state(&step))
        }
        Some(Dialog::Unreadable { .. }) => (Some(Ask::Unread { notes_open }), String::new()),
        None if confirm_shown(screen) => (Some(Ask::Confirm), String::new()),
        None => {
            let unread = notes_open.then_some(Ask::Unread { notes_open });
            (unread, String::new())
        }
    }
}

/// The step's own signature and what it leaves out: the pointer, the insert mode, the checks,
/// the text row and, inside the preview's `view`, the preview and its note.
fn step_state(step: &Step) -> String {
    let (checks, text_row, view) = match &step.body {
        Body::Question(question) => (
            question
                .options
                .iter()
                .map(|option| option.checked)
                .collect(),
            question.text_row.as_ref(),
            question
                .preview
                .as_ref()
                .map(|preview| preview.view.as_str()),
        ),
        Body::Plan(plan) => (Vec::new(), plan.text_row.as_ref(), None),
        Body::Review(_) | Body::Switch(_) => (Vec::new(), None, None),
    };
    let text_row = text_row.map(|row| (row.value.as_deref(), row.checked));
    let state = (&step.sig, step.focus, step.insert, checks, text_row, view);
    format!("{state:?}")
}

/// The non-blank rows nika could not parse: all of them under a question it cannot read, which
/// has no known first row and at which Claude waits, else those from the top rule of an
/// unreadable box down.
fn unparsed_rows(screen: &Screen, ask: Option<Ask>, draft: Option<&Draft>) -> Vec<String> {
    let first = if matches!(ask, Some(Ask::Confirm | Ask::Unread { .. })) {
        Some(0)
    } else {
        draft
            .filter(|draft| matches!(draft.text, DraftText::Unreadable(_)))
            .map(|draft| draft.place.top)
    };
    let Some(first) = first else {
        return Vec::new();
    };
    let below = screen.texts().into_iter().skip(first);
    below.filter(|row| !row.trim().is_empty()).collect()
}

fn history_shown(screen: &Screen) -> bool {
    screen
        .texts()
        .iter()
        .rev()
        .filter(|row| !row.trim().is_empty())
        .take(HISTORY_ROWS)
        .any(|row| row.replace('\u{a0}', " ").contains(HISTORY_HINT))
}

fn box_read(draft: Draft) -> BoxRead {
    BoxRead {
        text: match draft.text {
            DraftText::Empty => BoxText::Empty,
            DraftText::Text(text) => BoxText::Text(text),
            DraftText::Unreadable(_) => BoxText::Unreadable,
        },
        shell: draft.mode == BoxMode::Bash,
        sig: draft.sig.unwrap_or_default(),
        cursor_at_end: draft.cursor_at_end,
        ghost: draft.ghost,
    }
}

/// 16 hex over the parsed parts and, where nika could not parse, over the `unparsed` rows. A
/// spinner or scrolled output above a box or a dialog it read changes nothing.
fn proof_sig(reading: &Reading, own_sig: &str, unparsed: &[String]) -> String {
    let input = reading.input.as_ref().map(|input| {
        let held = (input.sig.as_str(), input.shell);
        (held, input.cursor_at_end, input.ghost)
    });
    let parts = (
        reading.footer,
        reading.ask,
        own_sig,
        reading.vim,
        input,
        reading.survey,
        reading.history,
        reading.bypass_window,
        unparsed,
    );
    let mut sig = nika_platform::sha::sha256_hex(format!("{parts:?}").as_bytes());
    sig.truncate(16);
    sig
}

#[cfg(test)]
mod tests;
