//! M10 and M11: what keeps a block of subagent rows on the screen.

use super::subagents::head;
use super::waiting_rows::{LIVE, list, live, pointed, reads_through};
use super::{AUTO, join, last_row, lines, mode};
use crate::mode::{Footer, Mode, footer_of};

#[test]
fn neg_an_activity_row_outside_the_block_is_no_row() {
    let row = live();
    let block = list(&[&row]);
    let with = |change: &dyn Fn(&mut Vec<String>)| {
        let mut rows = block.clone();
        change(&mut rows);
        rows
    };
    let pointer = pointed(&row);
    let bad = [
        ("no main row", with(&|r| drop(r.remove(1)))),
        ("no blank row above main", with(&|r| drop(r.remove(0)))),
        ("the row alone", vec![row.clone()]),
        ("junk for the blank row", with(&|r| r[0] = "junk".into())),
        ("two blank rows", join(&lines(&[""]), &block)),
        ("a blank row inside", with(&|r| r.insert(2, String::new()))),
        ("junk after", with(&|r| r.push("junk".into()))),
        ("junk inside", with(&|r| r.insert(2, "junk".into()))),
        ("the row before main", with(&|r| r.swap(1, 2))),
        (
            "a second screen row",
            with(&|r| r.push("  browser session".into())),
        ),
        (
            "the text on two rows",
            list(&["  \u{25ef} general-purpose  Closing a", "  browser session"]),
        ),
        (
            "main with a suffix",
            with(&|r| r[1] = "  \u{23fa} main (selected)".into()),
        ),
        (
            "main indented",
            with(&|r| r[1] = "    \u{23fa} main".into()),
        ),
        ("two pointer rows", list(&[&pointer, &pointer])),
        (
            "a pointer on main and the row",
            with(&|r| {
                r[1] = "\u{276f} \u{23fa} main".into();
                r[2].clone_from(&pointer);
            }),
        ),
    ];
    for (name, extra) in bad {
        let rows = join(&head(LIVE), &extra);
        assert_eq!(footer_of(&rows), Footer::Unknown, "{name}");
        assert_ne!(last_row(&rows), LIVE, "{name}");
    }
}

#[test]
fn neg_a_block_under_another_row_stays() {
    for above in [
        "Esc to cancel",
        "? for shortcuts",
        "  some dialog row",
        "1. Yes",
        "  Haiku 5.5  acme-api  master",
        "2 shells \u{b7} \u{2193} to manage",
        "",
    ] {
        let top = lines(&["Do you want to proceed?", above]);
        let rows = join(&top, &list(&[&live()]));
        assert_eq!(footer_of(&rows), Footer::Unknown, "{above}");
        assert!(last_row(&rows).contains('\u{25ef}'), "{above}");
    }
    let two_up = join(&lines(&[AUTO, "status line"]), &list(&[&live()]));
    assert_eq!(footer_of(&two_up), Footer::Unknown);
}

#[test]
fn neg_a_row_in_the_transcript_above_the_box_is_only_text() {
    let top = lines(&[&live(), "", "  \u{23fa} main", &live()]);
    reads_through(&join(&top, &head(LIVE)), Mode::Auto, LIVE, "transcript");
}

/// Rows with a wrong glyph or indent, then rows with a wrong type or label.
fn not_activity_rows(row: &str) -> Vec<(&'static str, String)> {
    let swap = |from: &str, to: &str| row.replacen(from, to, 1);
    let mut all = vec![
        ("glyph changed", swap("\u{25ef}", "\u{25cf}")),
        ("glyph is a letter", swap("\u{25ef}", "o")),
        ("main glyph", swap("\u{25ef}", "\u{23fa}")),
        ("indent of one", row.get(1..).unwrap_or_default().to_owned()),
        ("indent of three", format!(" {row}")),
        ("indent of four", format!("  {row}")),
        ("a tab indent", swap("  ", "\t")),
        (
            "a pointer and a no-break space",
            swap("  ", "\u{276f}\u{a0}"),
        ),
        ("a pointer and two spaces", swap("  ", "\u{276f}  ")),
        (
            "no-break space after the glyph",
            swap("\u{25ef} ", "\u{25ef}\u{a0}"),
        ),
    ];
    all.extend(wrong_types());
    all
}

fn wrong_types() -> Vec<(&'static str, String)> {
    vec![
        ("no type", "  \u{25ef}  Closing a browser session".into()),
        (
            "no type, three spaces",
            "  \u{25ef}   Closing a browser session".into(),
        ),
        (
            "only a no-break space",
            "  \u{25ef} general-purpose  \u{a0}".into(),
        ),
        (
            "a line separator",
            "  \u{25ef} general-purpose  Closing\u{2028} a browser session".into(),
        ),
        (
            "a carriage return",
            "  \u{25ef} general-purpose  Closing\r a browser session".into(),
        ),
        ("type only", "  \u{25ef} general-purpose".into()),
        (
            "type only, padded",
            format!("{:<64}", "  \u{25ef} general-purpose"),
        ),
        ("type and two spaces", "  \u{25ef} general-purpose  ".into()),
        (
            "type and no-break spaces",
            "  \u{25ef} general-purpose\u{a0}\u{a0}".into(),
        ),
        (
            "one space after the type",
            "  \u{25ef} general-purpose Closing a browser session".into(),
        ),
        (
            "no-break spaces for the two spaces",
            "  \u{25ef} general-purpose\u{a0}\u{a0}Closing a browser session".into(),
        ),
        (
            "a type with a space",
            "  \u{25ef} general purpose  Closing a browser session".into(),
        ),
    ]
}

#[test]
fn neg_the_activity_row_stays_structural() {
    for (name, one) in not_activity_rows(&live()) {
        let rows = join(&head(LIVE), &list(&[&one]));
        assert_eq!(footer_of(&rows), Footer::Unknown, "{name}");
        assert_ne!(last_row(&rows), LIVE, "{name}");
    }
}

#[test]
fn pos_a_bypass_footer_is_read_through_an_activity_row() {
    let footer = "-- INSERT -- \u{23f5}\u{23f5} bypass permissions on \u{b7} PR #17";
    let rows = join(&head(footer), &list(&[&live()]));
    assert_eq!(footer_of(&rows), mode(Mode::BypassPermissions));
}
