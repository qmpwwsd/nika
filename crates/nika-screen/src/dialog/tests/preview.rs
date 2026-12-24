//! Port map row G12, first half: a question step with a preview that is read. The other halves
//! are `preview_layout.rs` (what is refused) and `preview_view.rs` (the sig, the view and notes).

use super::fixtures::{question_rows, read_at, reason_at, step_at, strings};
use super::others::{Preview, pv_52, pv_80};
use crate::dialog::{Body, Dialog, Focus, Preview as Read, Question, Step, notes_open};
use crate::screen::Screen;
use crate::text::width;

pub(super) const BOX: [&str; 3] = ["( oval )", "", "  long and round"];
const ELL: &str = "\u{2026}";

pub(super) fn screen_of(pv: &Preview) -> Screen {
    super::fixtures::at(pv.rows(), pv.cols)
}

pub(super) fn step_of(pv: &Preview) -> Step {
    step_at(pv.rows(), pv.cols)
}

pub(super) fn question(step: &Step) -> &Question {
    match &step.body {
        Body::Question(q) => q,
        _ => panic!("not a question"),
    }
}

pub(super) fn preview(step: &Step) -> &Read {
    question(step).preview.as_ref().expect("a preview")
}

/// The preview of a readable step.
pub(super) fn read_pv(pv: &Preview) -> Read {
    preview(&step_of(pv)).clone()
}

pub(super) fn labels(step: &Step) -> Vec<&str> {
    question(step)
        .options
        .iter()
        .map(|c| c.label.as_str())
        .collect()
}

#[test]
fn pos_a_full_step_has_the_focus_the_box_rows_and_no_note() {
    let step = step_of(&Preview::default());
    let q = question(&step);
    assert_eq!(
        (q.current, q.question.as_str(), step.focus),
        (1, "Pick a shape", Some(Focus::Option(1)))
    );
    assert_eq!(labels(&step), ["Oval", "Box", "Star"]);
    let shown = preview(&step);
    assert_eq!(shown.rows, BOX);
    assert_eq!(
        (shown.hidden, shown.fallback, shown.note.as_deref()),
        (0, false, None)
    );
    assert!(!notes_open(&screen_of(&Preview::default())));
    assert_eq!((q.single(), q.multi, q.chat), (false, false, None));
    assert!(q.text_row.is_none() && q.button.is_none());
    assert!(!step.insert && !step.bypass);
    assert!(
        q.options
            .iter()
            .all(|c| c.description.is_none() && !c.checked)
    );
}

#[test]
fn pos_the_same_step_reads_at_80_and_at_52_columns() {
    let at80 = read_pv(&pv_80());
    assert_eq!((at80.hidden, at80.note.as_deref()), (4, None));
    let at52 = read_pv(&pv_52());
    assert_eq!(at52.rows, ["+-------------", "---+", "|"]);
    assert_eq!((at52.hidden, at52.fallback), (10, false));
    assert_eq!(at52.note, None, "the wrapped hint reads as the hint");
}

#[test]
fn pos_hidden_is_read_from_a_one_row_and_a_two_row_divider() {
    let with = |hidden| Preview {
        hidden,
        ..Preview::default()
    };
    assert_eq!(read_pv(&with(12)).hidden, 12);
    let two = Preview {
        rows: strings(&["( oval )", "", " long"]),
        note_rows: Some(strings(&["Notes: press n to add", "notes"])),
        cols: 52,
        x: 29,
        w: 18,
        divider: 2,
        ..with(12)
    };
    assert_eq!(read_pv(&two).hidden, 12);
    assert_eq!(read_pv(&with(1)).hidden, 1);
    assert_eq!(read_pv(&with(99_999)).hidden, 99_999);
}

/// The divider row from the box's column on.
pub(super) fn divider_width(pv: &Preview) -> usize {
    let row = pv
        .rows()
        .iter()
        .map(crate::screen::Row::text)
        .find(|t| t.contains('\u{2702}'))
        .expect("a divider");
    let from: String = row.chars().skip(pv.x).collect();
    width(&from)
}

#[test]
fn pos_the_one_row_divider_is_as_wide_as_the_box() {
    let cases = [
        (
            "119 columns",
            Preview {
                hidden: 3,
                ..Preview::default()
            },
        ),
        ("80 columns", pv_80()),
        (
            "1 line",
            Preview {
                hidden: 1,
                ..Preview::default()
            },
        ),
        (
            "5 digits",
            Preview {
                hidden: 99_999,
                ..Preview::default()
            },
        ),
    ];
    for (name, pv) in cases {
        assert_eq!(divider_width(&pv), pv.w, "{name}");
        assert_eq!(
            read_pv(&pv).hidden,
            u32::try_from(pv.hidden).expect("count"),
            "{name}"
        );
    }
}

#[test]
fn pos_the_fallback_line_gives_no_rows_and_no_hidden_count() {
    let shown = read_pv(&Preview {
        fallback: true,
        ..Preview::default()
    });
    assert!(shown.fallback);
    assert_eq!(shown.rows, Vec::<String>::new());
    assert_eq!(shown.hidden, 0);
}

#[test]
fn pos_the_note_is_none_empty_the_text_or_joined_rows() {
    let with = |note: Option<&str>, editing| Preview {
        note: note.map(str::to_owned),
        editing,
        ..Preview::default()
    };
    let seen = |pv: &Preview| (read_pv(pv).note, notes_open(&screen_of(pv)));
    assert_eq!(seen(&Preview::default()).0, None);
    assert_eq!(seen(&with(Some(""), true)), (Some(String::new()), true));
    let text = Some("make it round".to_owned());
    assert_eq!(
        seen(&with(Some("make it round"), true)),
        (text.clone(), true)
    );
    assert_eq!(
        seen(&with(Some("make it round"), false)),
        (text, false),
        "a saved note, the field closed"
    );
    let wrapped = Preview {
        note_rows: Some(strings(&["Notes: make it very round and", "smooth"])),
        ..Preview::default()
    };
    assert_eq!(
        read_pv(&wrapped).note.as_deref(),
        Some("make it very round and smooth")
    );
}

#[test]
fn pos_the_pointer_on_chat_wins_over_the_one_an_option_keeps() {
    let pv = Preview {
        chat: true,
        focus: 3,
        rows: strings(&["* star *"]),
        ..Preview::default()
    };
    let step = step_of(&pv);
    assert_eq!(step.focus, Some(Focus::Chat));
    assert_eq!(preview(&step).rows, ["* star *"]);
    let first = Preview {
        chat: true,
        ..Preview::default()
    };
    assert_eq!(step_of(&first).focus, Some(Focus::Chat));
}

#[test]
fn pos_two_and_seven_options_and_a_tick() {
    let two = step_of(&Preview {
        labels: strings(&["One", "Two"]),
        ..Preview::default()
    });
    assert_eq!(labels(&two), ["One", "Two"]);
    let seven = step_of(&Preview {
        labels: strings(&["A1", "B2", "C3", "D4", "E5", "F6", "G7"]),
        focus: 7,
        ..Preview::default()
    });
    assert_eq!(labels(&seven).len(), 7);
    assert_eq!(seven.focus, Some(Focus::Option(7)));
    let ticked = step_of(&Preview {
        ticks: vec![2],
        ..Preview::default()
    });
    let marks: Vec<bool> = question(&ticked)
        .options
        .iter()
        .map(|c| c.checked)
        .collect();
    assert_eq!(marks, [false, true, false]);
}

#[test]
fn pos_a_long_preview_on_a_tall_pane_reads() {
    let rows = (1..=100).map(|i| format!("line {i}")).collect();
    let shown = read_pv(&Preview {
        rows,
        ..Preview::default()
    });
    assert_eq!(shown.rows.len(), 100);
}

/// Decision D-30: a wide character takes two cells and one character, so every column after it
/// differs between the two counts.
#[test]
fn pos_wide_characters_left_of_and_inside_the_box_are_counted_in_cells() {
    let wide = "\u{6f22}\u{5b57}";
    let beside = step_of(&Preview {
        labels: strings(&[wide, "Box", "Star"]),
        ..Preview::default()
    });
    assert_eq!(labels(&beside), [wide, "Box", "Star"]);
    assert_eq!(preview(&beside).rows, BOX);
    let full = format!("{}{}", "a".repeat(38), "\u{6f22}");
    let inside = read_pv(&Preview {
        rows: vec![format!("{wide} oval"), full.clone()],
        ..Preview::default()
    });
    assert_eq!(inside.rows, [format!("{wide} oval"), full]);
}

#[test]
fn neg_a_clipped_question_row_of_a_preview_step_is_clipped() {
    let row1 = "Which of the pewter kettles on the north shelf";
    let row2 = "should go to the tea room first?";
    let row3 = "and which one stays behind?";
    let with = |rows: &[&str]| Preview {
        question: question_rows(rows),
        ..Preview::default()
    };
    let cut1 = format!("{row1}{ELL}");
    let cut2 = format!("{row2}{ELL}");
    for rows in [vec![cut1.as_str(), row2], vec![row1, cut2.as_str(), row3]] {
        let pv = with(&rows);
        assert_eq!(
            reason_at(pv.rows(), pv.cols),
            Some(crate::dialog::Reason::Clipped)
        );
    }
}

#[test]
fn pos_a_preview_question_over_several_rows_joins_and_an_inner_ellipsis_is_text() {
    let row1 = "Which of the pewter kettles on the north shelf";
    let row2 = "should go to the tea room first?";
    let row3 = "and which one stays behind?";
    let mid = format!("Which of the pewter{ELL} kettles on the north shelf");
    for rows in [
        vec![row1, row2],
        vec![row1, row2, row3],
        vec![mid.as_str(), row2],
    ] {
        let pv = Preview {
            question: question_rows(&rows),
            ..Preview::default()
        };
        let read = read_at(pv.rows(), pv.cols);
        assert!(matches!(read, Some(Dialog::Ready(_))), "{rows:?}");
        assert_eq!(question(&step_of(&pv)).question, rows.join(" "));
    }
}
