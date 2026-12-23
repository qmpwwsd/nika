//! The `sig` and the `view` of a preview step, open notes and `note_room` (port map rows G12
//! and G13).

use serde_json::json;

use super::fixtures::{COLS, ask, at, step};
use super::others::{Preview, pv_52, pv_80};
use super::preview::{preview, question, read_pv, screen_of, step_of};
use super::preview_layout::reason_of;
use crate::dialog::{
    Body, Dialog, Focus, Reason, Step, dialog, identity, notes_open, strip, view_sig,
};
use crate::screen::{Color, Row};
use crate::text::{sig16, width};

fn sig_of(pv: &Preview) -> String {
    step_of(pv).sig
}

fn view_of(pv: &Preview) -> String {
    read_pv(pv).view
}

fn narrow(cols: u16) -> Preview {
    Preview {
        cols,
        w: 30,
        ..Preview::default()
    }
}

fn base_variants() -> Vec<Preview> {
    let base = Preview::default;
    let rows = |text: &str| vec![text.to_owned()];
    vec![
        Preview {
            focus: 2,
            rows: rows("[ box ]"),
            ..base()
        },
        Preview {
            hidden: 5,
            ..base()
        },
        Preview {
            fallback: true,
            ..base()
        },
        Preview {
            note: Some("hi".to_owned()),
            editing: true,
            ..base()
        },
        Preview {
            chat: true,
            focus: 3,
            ..base()
        },
    ]
}

#[test]
fn pos_the_view_is_over_the_documented_bytes() {
    assert_eq!(
        sig16(br#"["aa6868fd788a30e8",1,["a","b"],0,false,null]"#),
        "98d77c8b3849bd8b"
    );
}

/// A step built by hand, with a preview of rows `a` and `b`.
fn built(focus: Option<Focus>, sig: &str) -> Step {
    let mut step = step_of(&Preview {
        rows: vec!["a".to_owned(), "b".to_owned()],
        ..Preview::default()
    });
    step.sig = sig.to_owned();
    step.focus = focus;
    step
}

#[test]
fn pos_view_sig_is_over_the_sig_the_focus_and_the_preview() {
    let step = built(Some(Focus::Option(1)), "aa6868fd788a30e8");
    assert_eq!(view_sig(&step, None).as_deref(), Some("98d77c8b3849bd8b"));
    let none = built(None, "aa6868fd788a30e8");
    let bytes = json!(["aa6868fd788a30e8", null, ["a", "b"], 0, false, "n"]).to_string();
    assert_eq!(view_sig(&none, Some("n")), Some(sig16(bytes.as_bytes())));
}

#[test]
fn pos_a_read_view_is_view_sig_with_the_steps_own_note() {
    for pv in base_variants() {
        let step = step_of(&pv);
        let shown = preview(&step);
        assert_eq!(
            view_sig(&step, shown.note.as_deref()).as_ref(),
            Some(&shown.view)
        );
    }
}

#[test]
fn neg_a_step_without_a_preview_has_no_view() {
    assert_eq!(view_sig(&step(ask().rows()), None), None);
    assert!(!notes_open(&at(ask().rows(), COLS)));
}

#[test]
fn neg_the_preview_text_changes_the_view_and_not_the_sig() {
    let other = Preview {
        rows: vec![
            "( oval )".to_owned(),
            String::new(),
            "  long and roune".to_owned(),
        ],
        ..Preview::default()
    };
    assert_eq!(sig_of(&other), sig_of(&Preview::default()));
    assert_ne!(view_of(&other), view_of(&Preview::default()));
}

#[test]
fn pos_the_focus_on_chat_is_read_and_is_in_the_view() {
    let pv = Preview {
        chat: true,
        ..Preview::default()
    };
    let step = step_of(&pv);
    assert_eq!(step.focus, Some(Focus::Chat));
    let shown = preview(&step);
    let bytes = json!([step.sig, "chat", shown.rows, 0, false, null]).to_string();
    assert_eq!(shown.view, sig16(bytes.as_bytes()));
    assert_ne!(shown.view, view_of(&Preview::default()), "focus 1");
}

#[test]
fn pos_the_sig_is_the_same_on_every_state_of_one_step() {
    let base = sig_of(&Preview::default());
    for pv in base_variants() {
        assert_eq!(sig_of(&pv), base);
    }
    let step = step_of(&Preview::default());
    let mut plain = step.clone();
    if let Body::Question(q) = &mut plain.body {
        q.preview = None;
    }
    assert_ne!(identity(&step), identity(&plain), "not a plain step");
    let fewer = Preview {
        labels: vec!["Oval".to_owned(), "Box".to_owned()],
        ..Preview::default()
    };
    assert_ne!(sig_of(&fewer), base);
}

#[test]
fn pos_the_view_changes_with_what_is_shown_and_not_with_colours() {
    let base = view_of(&Preview::default());
    assert_eq!(base.len(), 16);
    assert!(base.bytes().all(|b| b.is_ascii_hexdigit()));
    let mut changes = base_variants();
    changes.push(Preview {
        focus: 2,
        ..Preview::default()
    });
    changes.push(Preview {
        note: Some("x".to_owned()),
        ..Preview::default()
    });
    changes.push(Preview {
        chat: true,
        ..Preview::default()
    });
    changes.push(Preview {
        labels: vec!["Oval".to_owned(), "Box".to_owned()],
        ..Preview::default()
    });
    for pv in changes {
        assert_ne!(view_of(&pv), base);
    }
    assert_eq!(view_of(&Preview::default()), base);
    let recoloured: Vec<Row> = Preview::default()
        .rows()
        .into_iter()
        .map(|r| {
            let cells = r.cells().iter().cloned().map(|mut cell| {
                cell.style.fg = Color::Index(196);
                cell.style.bold = true;
                cell
            });
            Row::new(cells.collect())
        })
        .collect();
    let other = super::fixtures::step_at(recoloured, 119);
    assert_eq!(preview(&other).view, base);
}

#[test]
fn pos_a_preview_step_has_no_text_row_and_allows_no_other() {
    let step = step_of(&Preview::default());
    let q = question(&step);
    assert!(!q.other_allowed());
    assert!(q.text_row.is_none() && !q.multi);
    assert_eq!(q.tabs.len(), 3);
}

#[test]
fn neg_the_debug_of_a_preview_prints_neither_the_rows_nor_the_note() {
    let shown = read_pv(&Preview {
        rows: vec!["secretrow".to_owned()],
        note: Some("secretnote".to_owned()),
        ..Preview::default()
    });
    let printed = format!("{shown:?}");
    assert!(!printed.contains("secretrow"), "{printed}");
    assert!(!printed.contains("secretnote"), "{printed}");
    assert!(printed.contains(&shown.view), "{printed}");
    let step = step_of(&Preview {
        note: Some("secretnote".to_owned()),
        ..Preview::default()
    });
    assert!(!format!("{step:?}").contains("secretnote"));
}

#[test]
fn pos_bypass_in_the_preview_or_the_note_is_seen() {
    let rows = Preview {
        rows: vec!["bypass permissions".to_owned()],
        ..Preview::default()
    };
    assert!(step_of(&rows).bypass);
    let note = Preview {
        note: Some("no bypass please".to_owned()),
        editing: true,
        ..Preview::default()
    };
    assert!(step_of(&note).bypass);
    assert!(!step_of(&Preview::default()).bypass);
}

#[test]
fn pos_the_strip_of_a_preview_step_says_notes_and_editing() {
    let read = |pv: &Preview| strip(&screen_of(pv)).expect("a strip");
    let closed = read(&Preview::default());
    assert_eq!(
        (closed.input, closed.notes, closed.editing),
        (false, true, false)
    );
    let open = read(&Preview {
        note: Some(String::new()),
        editing: true,
        ..Preview::default()
    });
    assert_eq!((open.input, open.notes, open.editing), (false, true, true));
}

#[test]
fn pos_notes_open_is_true_only_with_the_editor_hint_on_a_preview_step() {
    let editing = |pv: Preview| Preview {
        note: Some(String::new()),
        editing: true,
        ..pv
    };
    assert!(notes_open(&screen_of(&editing(Preview::default()))));
    assert!(notes_open(&screen_of(&editing(Preview {
        cols: 80,
        ..Preview::default()
    }))));
    let clipped = editing(Preview {
        labels: vec!["Oval\u{2026}".to_owned(), "Box".to_owned()],
        ..Preview::default()
    });
    assert_eq!(reason_of(&clipped), Some(Reason::Clipped));
    assert!(notes_open(&screen_of(&clipped)));
    assert!(!notes_open(&screen_of(&Preview::default())));
    let plain = super::fixtures::Ask {
        tabs: super::fixtures::strings(&["Project", "Tools", "Scope"]),
        focus: 4,
        ..ask()
    };
    assert!(!notes_open(&at(plain.rows(), COLS)), "a text row's hint");
    assert!(!notes_open(&crate::fixture::screen_of(&["hello"])));
}

/// Port map row G13.
#[test]
fn pos_note_room_is_true_when_the_open_field_ends_inside_the_pane() {
    assert!(read_pv(&narrow(67)).note_room);
    for pv in [
        pv_80(),
        Preview {
            cols: 106,
            ..Preview::default()
        },
        Preview::default(),
    ] {
        assert!(read_pv(&pv).note_room, "{} columns", pv.cols);
    }
}

#[test]
fn neg_note_room_is_false_when_the_open_field_would_reach_the_width() {
    assert!(!read_pv(&narrow(66)).note_room);
    assert!(!read_pv(&pv_52()).note_room);
    let sixty = Preview {
        cols: 62,
        w: 26,
        ..Preview::default()
    };
    assert!(!read_pv(&sixty).note_room);
}

#[test]
fn pos_note_room_is_the_readers_own_bound() {
    let open = |cols| Preview {
        note: Some(String::new()),
        editing: true,
        ..narrow(cols)
    };
    assert_eq!(read_pv(&open(67)).note.as_deref(), Some(""));
    assert_eq!(reason_of(&open(66)), Some(Reason::Wide));
    assert_eq!(width("Notes: Add notes on this design\u{2026}"), 32);
}

#[test]
fn neg_note_room_is_not_in_the_sig_or_the_view() {
    let wide = step_of(&Preview::default());
    let tight = step_of(&narrow(66));
    assert!(preview(&wide).note_room && !preview(&tight).note_room);
    assert_eq!(wide.sig, tight.sig);
    assert_eq!(preview(&wide).view, preview(&tight).view);
    assert_eq!(identity(&wide), identity(&tight));
}

#[test]
fn neg_a_plain_step_and_an_unreadable_preview_have_no_preview() {
    assert!(question(&step(ask().rows())).preview.is_none());
    let pv = Preview {
        w: 200,
        ..Preview::default()
    };
    assert!(matches!(
        dialog(&screen_of(&pv)),
        Some(Dialog::Unreadable { .. })
    ));
}
