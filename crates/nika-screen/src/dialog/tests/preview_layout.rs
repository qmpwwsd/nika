//! Port map row G12, second half: a preview step that is not read, and what may reach the
//! pane's edge.

use super::fixtures::{reason_at, strings};
use super::others::{Preview, pv_52, pv_80};
use super::preview::{divider_width, screen_of};
use crate::dialog::{Dialog, Reason, dialog, notes_open, strip};
use crate::fixture::row;
use crate::screen::Row;

pub(super) fn reason_of(pv: &Preview) -> Option<Reason> {
    reason_at(pv.rows(), pv.cols)
}

/// The rows of `pv`, each row that holds `needle` replaced by `change` of its text.
pub(super) fn edited(pv: &Preview, needle: &str, change: impl Fn(&str) -> String) -> Vec<Row> {
    let rows = pv.rows();
    assert!(
        rows.iter().any(|r| r.text().contains(needle)),
        "no row with {needle}"
    );
    rows.into_iter()
        .map(|r| {
            let text = r.text();
            if text.contains(needle) {
                row(&change(&text))
            } else {
                r
            }
        })
        .collect()
}

fn assert_edit(pv: &Preview, needle: &str, change: impl Fn(&str) -> String, want: Reason) {
    assert_eq!(
        reason_at(edited(pv, needle, change), pv.cols),
        Some(want),
        "{needle}"
    );
}

fn replaced(from: &'static str, to: &'static str) -> impl Fn(&str) -> String {
    move |t| t.replace(from, to)
}

/// `text` with the last character before the final border changed by one cell.
fn narrower(text: &str) -> String {
    text.replacen("\u{2500}\u{2524}", "\u{2524}", 1)
}

fn wider(text: &str) -> String {
    text.replace('\u{2524}', "\u{2500}\u{2524}")
}

#[test]
fn neg_a_one_row_divider_one_cell_off_the_box_width_is_layout() {
    let wide = Preview {
        hidden: 3,
        ..Preview::default()
    };
    for (name, pv) in [("119 columns", wide), ("80 columns", pv_80())] {
        assert_eq!(divider_width(&pv), 44, "{name}");
        assert_edit(&pv, "\u{2702}", narrower, Reason::Layout);
        assert_edit(&pv, "\u{2702}", wider, Reason::Layout);
    }
}

/// The rows of `pv` with the divider and the row above it swapped.
pub(super) fn divider_raised(pv: &Preview) -> Vec<Row> {
    let mut rows = pv.rows();
    let at = rows
        .iter()
        .position(|r| r.text().contains('\u{2702}'))
        .expect("a divider");
    let box_above: String = rows[at - 1].text().chars().skip(pv.x).collect();
    let box_here: String = rows[at].text().chars().skip(pv.x).collect();
    let left = |r: &Row| r.text().chars().take(pv.x).collect::<String>();
    let (upper, lower) = (left(&rows[at - 1]), left(&rows[at]));
    rows[at - 1] = row(&format!("{upper:<width$}{box_here}", width = pv.x));
    rows[at] = row(&format!("{lower:<width$}{box_above}", width = pv.x));
    rows
}

#[test]
fn neg_a_box_that_is_not_as_captured_is_layout() {
    let hidden = Preview {
        hidden: 3,
        ..Preview::default()
    };
    assert_eq!(
        reason_at(divider_raised(&hidden), 119),
        Some(Reason::Layout),
        "the divider off the border"
    );
    let base = Preview::default();
    assert_edit(
        &base,
        "long and round",
        |t| t.trim_end_matches('\u{2502}').to_owned(),
        Reason::Layout,
    );
    assert_edit(
        &base,
        "\u{250c}",
        |t| t.chars().take_while(|&c| c != '\u{250c}').collect(),
        Reason::Layout,
    );
    let closed_field = Preview {
        note: Some(String::new()),
        ..Preview::default()
    };
    assert_eq!(reason_of(&closed_field), Some(Reason::Layout));
    let open_hint = Preview {
        editing: true,
        ..Preview::default()
    };
    assert_eq!(reason_of(&open_hint), Some(Reason::Layout));
}

#[test]
fn neg_two_pointers_a_checkbox_a_description_or_eight_options_are_layout() {
    let base = Preview::default();
    assert_edit(
        &base,
        "2. Box",
        |t| t.replacen("  2.", "\u{276f} 2.", 1),
        Reason::Layout,
    );
    assert_edit(
        &base,
        "1. Oval",
        replaced("1. Oval    ", "1. [ ] Oval"),
        Reason::Layout,
    );
    let mut rows = base.rows();
    let at = rows
        .iter()
        .position(|r| r.text().starts_with("  3. Star"))
        .expect("option 3");
    rows.insert(at + 1, row("     Describes the star."));
    assert_eq!(reason_at(rows, 119), Some(Reason::Layout), "a description");
    let eight = Preview {
        labels: strings(&["A1", "B2", "C3", "D4", "E5", "F6", "G7", "H8"]),
        ..Preview::default()
    };
    assert_eq!(reason_of(&eight), Some(Reason::Layout), "eight options");
}

#[test]
fn neg_each_border_and_each_part_of_the_tail_is_checked() {
    let base = Preview::default();
    let layout = Reason::Layout;
    let last_border = |to: &'static str| {
        move |t: &str| format!("{}{to}", t.strip_suffix('\u{2502}').unwrap_or(t))
    };
    assert_edit(&base, "long and round", last_border("|"), layout);
    let left_border = |t: &str| {
        t.chars()
            .enumerate()
            .map(|(i, c)| if i == 34 { '|' } else { c })
            .collect()
    };
    assert_edit(&base, "long and round", left_border, layout);
    assert_edit(&base, "long and round", last_border("ab\u{2502}"), layout);
    assert_edit(
        &base,
        "Notes:",
        |t| format!("{}{}", " ".repeat(32), t.trim_start()),
        layout,
    );
    assert_edit(
        &pv_52(),
        "notes",
        |t| match t.trim_start() {
            "notes" => format!("{}notes", " ".repeat(34)),
            _ => t.to_owned(),
        },
        layout,
    );
    let beside = |t: &str| format!("   x {}", t.chars().skip(5).collect::<String>());
    assert_edit(&base, "long and round", beside, layout);
    assert_edit(
        &base,
        "2. Box",
        replaced("2. Box", "3. Box"),
        Reason::Numbers,
    );
    let mut rows = base.rows();
    let at = rows
        .iter()
        .rposition(|r| r.text().starts_with(&"\u{2500}".repeat(20)) && !r.text().contains("demo"))
        .expect("the rule above Chat");
    rows[at] = row(&"-".repeat(119));
    assert_eq!(reason_at(rows, 119), Some(layout), "a row that is no rule");
    let stray = Preview {
        gap5: strings(&["stray row"]),
        ..Preview::default()
    };
    assert_eq!(reason_of(&stray), Some(layout), "a row under Chat");
}

#[test]
fn neg_a_long_row_too_many_rows_a_long_note_or_a_wrong_gap_is_layout() {
    let long = Preview {
        cols: 300,
        w: 250,
        rows: vec!["x".repeat(201)],
        ..Preview::default()
    };
    assert_eq!(reason_of(&long), Some(Reason::Layout), "201 characters");
    let many = Preview {
        rows: (0..121).map(|i| format!("l{i}")).collect(),
        ..Preview::default()
    };
    assert_eq!(reason_of(&many), Some(Reason::Layout), "121 rows");
    let mut note_rows = vec![format!("Notes: {}", "a".repeat(60))];
    note_rows.extend(["b", "c", "d", "e", "f"].map(|c| c.repeat(60)));
    let note = Preview {
        note_rows: Some(note_rows),
        editing: true,
        ..Preview::default()
    };
    assert_eq!(reason_of(&note), Some(Reason::Layout), "a long note");
    let no_gap = Preview {
        gap4: Vec::new(),
        ..Preview::default()
    };
    assert_eq!(reason_of(&no_gap), Some(Reason::Layout), "no blank row");
    let two_gaps = Preview {
        gap5: strings(&["", ""]),
        ..Preview::default()
    };
    assert_eq!(reason_of(&two_gaps), Some(Reason::Layout), "two blank rows");
}

#[test]
fn pos_the_box_and_a_wrapped_notes_row_may_reach_the_edge() {
    let boxed = Preview {
        cols: 80,
        w: 46,
        rows: strings(&["( oval )"]),
        ..Preview::default()
    };
    assert_eq!(reason_of(&boxed), None, "box rows are as wide as the pane");
    let wrapped = [format!("Notes: {}", "a".repeat(39)), "tail".to_owned()];
    let notes = |rows: &[String]| Preview {
        cols: 80,
        w: 40,
        note_rows: Some(rows.to_vec()),
        ..Preview::default()
    };
    assert_eq!(reason_of(&notes(&wrapped)), None, "continued below");
    assert_eq!(
        reason_of(&notes(&wrapped[..1])),
        Some(Reason::Wide),
        "it may have been cut"
    );
}

#[test]
fn neg_a_wide_character_over_the_box_s_inner_edge_is_layout() {
    let over = |t: &str| {
        let left: String = t.chars().take(34).collect();
        format!("{left}\u{2502} {}\u{6f22}\u{2502}", "a".repeat(39))
    };
    assert_edit(&Preview::default(), "long and round", over, Reason::Layout);
}

#[test]
fn neg_a_box_wider_than_the_pane_is_layout() {
    let pv = Preview {
        cols: 60,
        ..Preview::default()
    };
    assert_eq!(reason_of(&pv), Some(Reason::Layout));
}

#[test]
fn neg_a_preview_with_one_tab_and_no_submit_is_layout() {
    let pv = Preview {
        tabs: strings(&["Shape"]),
        current: 0,
        ..Preview::default()
    };
    assert_eq!(reason_of(&pv), Some(Reason::Layout));
}

#[test]
fn neg_no_reader_panics_on_a_broken_preview_step() {
    let rows = Preview::default().rows();
    for cut in 1..rows.len() {
        let screen = super::fixtures::at(rows[..cut].to_vec(), 119);
        let _ = (dialog(&screen), strip(&screen), notes_open(&screen));
    }
}

#[test]
fn neg_a_preview_with_a_text_row_or_eight_options_is_unreadable() {
    let mut rows = Preview::default().rows();
    let at = rows
        .iter()
        .position(|r| r.text().starts_with("  3. Star"))
        .expect("option 3");
    rows.insert(at + 1, row("  4. Type something."));
    assert_eq!(reason_at(rows, 119), Some(Reason::Layout), "a text row");
    let eight = Preview {
        labels: strings(&["A1", "B2", "C3", "D4", "E5", "F6", "G7", "H8"]),
        ..Preview::default()
    };
    assert_eq!(reason_of(&eight), Some(Reason::Layout));
}

#[test]
fn pos_the_hidden_count_is_read_only_above_the_bottom_border() {
    let pv = Preview {
        hidden: 12,
        ..Preview::default()
    };
    assert_eq!(super::preview::read_pv(&pv).hidden, 12);
    assert_eq!(reason_at(divider_raised(&pv), 119), Some(Reason::Layout));
}

#[test]
fn pos_open_notes_are_seen_on_a_step_that_cannot_be_read() {
    let pv = Preview {
        note: Some(String::new()),
        editing: true,
        ..Preview::default()
    };
    let rows = edited(&pv, "long and round", |t| {
        t.trim_end_matches('\u{2502}').to_owned()
    });
    let screen = super::fixtures::at(rows.clone(), 119);
    assert!(matches!(dialog(&screen), Some(Dialog::Unreadable { .. })));
    assert!(notes_open(&screen));
    assert!(notes_open(&screen_of(&pv)), "a readable one too");
}

/// A box wide enough for a row longer than the 200 units a preview row may have.
fn long_row(text: String) -> Preview {
    Preview {
        cols: 400,
        w: 300,
        rows: vec![text],
        ..Preview::default()
    }
}

#[test]
fn neg_a_preview_row_longer_than_200_is_not_cut_at_a_space() {
    let pv = long_row(format!("{} more", "a".repeat(200)));
    assert_eq!(reason_of(&pv), Some(Reason::Layout));
}

#[test]
fn pos_a_preview_row_of_200_and_spaces_is_read() {
    let pv = long_row(format!("{}{}", "a".repeat(200), " ".repeat(60)));
    assert_eq!(super::preview::read_pv(&pv).rows, ["a".repeat(200)]);
}

#[test]
fn neg_a_wide_character_across_the_box_left_column_is_layout() {
    // The box's left column is 34: the character takes 33 and 34.
    assert_edit(
        &Preview::default(),
        "long and round",
        |t| {
            let rest: String = t.chars().skip(35).collect();
            format!("{}\u{65e5}{rest}", " ".repeat(33))
        },
        Reason::Layout,
    );
}

#[test]
fn neg_a_hidden_count_of_6_digits_is_layout() {
    let pv = Preview {
        hidden: 100_000,
        ..Preview::default()
    };
    assert_eq!(reason_of(&pv), Some(Reason::Layout));
}

#[test]
fn pos_a_box_of_the_least_width_reads() {
    let pv = Preview {
        w: 4,
        rows: vec![String::new()],
        ..Preview::default()
    };
    assert_eq!(super::preview::read_pv(&pv).rows, [""]);
}
