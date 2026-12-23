//! Every public reader of the crate, the bounds of what it returns, and how often it found
//! something.

use std::collections::BTreeMap;

use crate::confirm::confirm_shown;
use crate::dialog::{Body, Dialog, PlanOption, Step, Tab, dialog, notes_open, strip, view_sig};
use crate::draft::{Draft, draft, pasted_hint_draft, squashed, survey_box};
use crate::marks::{follow_up_shown, scrolled_up, survey_shown};
use crate::mode::{Footer, footer, vim_mark};
use crate::prompt::{bypass_window, permission_prompt};
use crate::screen::{Screen, Size};
use crate::survey::survey;
use crate::turn::turn_running;

/// The readers that must have found something at least once: all of them.
const FOUND: [&str; 19] = [
    "bypass_window",
    "confirm_shown",
    "dialog",
    "draft",
    "follow_up_shown",
    "footer",
    "notes_open",
    "pasted_hint_draft",
    "permission_prompt",
    "ready_step",
    "scrolled_up",
    "squashed",
    "strip",
    "survey",
    "survey_box",
    "survey_shown",
    "turn_running",
    "view_sig",
    "vim_mark",
];

/// How many screens gave a finding for each reader.
#[derive(Default)]
pub(super) struct Seen(BTreeMap<&'static str, usize>);

impl Seen {
    fn note(&mut self, reader: &'static str, found: bool) {
        *self.0.entry(reader).or_default() += usize::from(found);
    }

    pub(super) fn assert_not_blind(&self) {
        println!("screens with a finding: {:?}", self.0);
        for reader in FOUND {
            let count = self.0.get(reader).copied().unwrap_or(0);
            assert!(count > 0, "{reader} found nothing");
        }
    }
}

/// Calls every reader on `screen` and checks the bounds.
pub(super) fn read_all(screen: &Screen, seen: &mut Seen) {
    assert_eq!(screen.texts().len(), screen.rows.len());
    let _ = Size::new(screen.cols, u16::try_from(screen.rows.len()).unwrap_or(0));
    boxes(screen, seen);
    dialogs(screen, seen);
    marks(screen, seen);
}

fn chars(text: &str, max: usize) {
    let long = text.chars().count();
    assert!(long <= max, "{long} characters, {max} allowed");
}

fn count(n: usize, max: usize) {
    assert!(n <= max, "{n} items, {max} allowed");
}

fn drafted(found: Option<&Draft>) {
    if let Some(suggestion) = found.and_then(|draft| draft.suggestion.as_deref()) {
        chars(suggestion, 200);
    }
}

fn boxes(screen: &Screen, seen: &mut Seen) {
    let typed = draft(screen);
    drafted(typed.as_ref());
    seen.note("draft", typed.is_some());
    let under = survey_box(screen);
    drafted(under.as_ref());
    seen.note("survey_box", under.is_some());
    let pasted = pasted_hint_draft(screen);
    drafted(pasted.as_ref());
    seen.note("pasted_hint_draft", pasted.is_some());
    seen.note("squashed", squashed(screen).is_some());
    let asked = survey(screen, false).is_some();
    seen.note("survey", asked);
    // `vim_normal` changes only the answer on a screen with a survey.
    if asked {
        let _ = survey(screen, true);
    }
}

fn marks(screen: &Screen, seen: &mut Seen) {
    seen.note("footer", footer(screen) != Footer::Unknown);
    seen.note("vim_mark", vim_mark(screen).is_some());
    seen.note("survey_shown", survey_shown(screen));
    seen.note("follow_up_shown", follow_up_shown(screen));
    seen.note("scrolled_up", scrolled_up(screen));
    seen.note("turn_running", turn_running(screen));
    seen.note("bypass_window", bypass_window(screen));
    seen.note("confirm_shown", confirm_shown(screen));
}

fn dialogs(screen: &Screen, seen: &mut Seen) {
    let prompt = permission_prompt(screen);
    seen.note("permission_prompt", prompt.is_some());
    if let Some(prompt) = prompt {
        chars(&prompt.question, 200);
        count(prompt.options.len(), 9);
        prompt.options.iter().for_each(|o| chars(&o.label, 80));
    }
    let tabs = strip(screen);
    seen.note("strip", tabs.is_some());
    if let Some(tabs) = tabs {
        headers(&tabs.tabs);
    }
    seen.note("notes_open", notes_open(screen));
    let found = dialog(screen);
    seen.note("dialog", found.is_some());
    if let Some(Dialog::Ready(step)) = found {
        seen.note("ready_step", true);
        let view = view_sig(&step, Some("a note"));
        seen.note("view_sig", view.is_some());
        bounds(&step);
    }
}

fn headers(tabs: &[Tab]) {
    count(tabs.len(), 8);
    for tab in tabs {
        chars(&tab.header, 40);
    }
}

fn options(list: &[PlanOption]) {
    count(list.len(), 9);
    for option in list {
        chars(&option.label, 200);
    }
}

fn bounds(step: &Step) {
    match &step.body {
        Body::Question(q) => {
            headers(&q.tabs);
            let _ = (q.single(), q.other_allowed());
            chars(&q.question, 500);
            count(q.options.len(), 9);
            for choice in &q.options {
                chars(&choice.label, 200);
                chars(choice.description.as_deref().unwrap_or(""), 500);
            }
            if let Some(preview) = &q.preview {
                count(preview.rows.len(), 120);
                preview.rows.iter().for_each(|row| chars(row, 200));
                chars(preview.note.as_deref().unwrap_or(""), 500);
            }
        }
        Body::Review(review) => {
            headers(&review.tabs);
            for pair in &review.pairs {
                chars(&pair.question, 500);
                chars(&pair.answer, 500);
            }
        }
        Body::Plan(plan) => {
            options(&plan.options);
            count(plan.rows.len(), 400);
        }
        Body::Switch(switch) => {
            options(&switch.options);
            chars(&switch.title, 200);
            switch.paragraphs.iter().for_each(|p| chars(p, 500));
        }
    }
}
