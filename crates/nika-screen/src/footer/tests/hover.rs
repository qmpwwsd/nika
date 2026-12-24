//! M12: Claude's hover pointer on the subagent list.

use super::builders::{Pointer, Subagents};
use super::subagents::head;
use super::{AUTO, MANUAL, PLAN, join, last_row, mode};
use crate::footer::footer_end;
use crate::mode::{Footer, Mode, footer_of};

fn pointed(agents: usize, more: usize, pointer: Pointer) -> Vec<String> {
    Subagents {
        more,
        pointer: Some(pointer),
        ..Subagents::of(agents)
    }
    .rows()
}

/// The block with the first two columns of row `at` replaced by `lead`.
fn with_lead(mut block: Vec<String>, at: usize, lead: &str) -> Vec<String> {
    let rest: String = block[at].chars().skip(2).collect();
    block[at] = format!("{lead}{rest}");
    block
}

#[test]
fn pos_a_pointer_on_main_or_an_agent_row_is_read_through() {
    let plan = format!("-- INSERT -- {PLAN}");
    for cols in [120, 171] {
        for (want, footer) in [
            (Mode::Auto, AUTO),
            (Mode::Manual, MANUAL),
            (Mode::Plan, plan.as_str()),
        ] {
            for pointer in [Pointer::Main, Pointer::Agent(0), Pointer::Agent(2)] {
                let top = head(footer);
                let block = Subagents {
                    cols,
                    pointer: Some(pointer),
                    ..Subagents::of(3)
                };
                let rows = join(&top, &block.rows());
                assert_eq!(footer_of(&rows), mode(want), "{footer} {cols}");
                assert_eq!(last_row(&rows), footer, "{footer} {cols}");
                assert_eq!(footer_end(&rows), top.len(), "{footer} {cols}");
            }
        }
    }
}

#[test]
fn pos_a_pointer_with_the_overflow_row_or_a_busy_footer_is_read_through() {
    let busy = "\u{23f8} manual mode on \u{b7} esc to interrupt \u{b7} \u{2193} to manage";
    let rows = join(&head(AUTO), &pointed(5, 3, Pointer::Agent(4)));
    assert_eq!(footer_of(&rows), mode(Mode::Auto));
    let rows = join(&head(busy), &pointed(2, 0, Pointer::Main));
    assert_eq!(footer_of(&rows), mode(Mode::Manual));
}

#[test]
fn neg_another_glyph_or_spacing_is_no_pointer() {
    let block = Subagents {
        more: 2,
        ..Subagents::of(3)
    }
    .rows();
    let last = block.len() - 1;
    for (name, at, lead) in [
        ("main with \u{203a}", 1, "\u{203a} "),
        ("main with >", 1, "> "),
        ("agent with \u{203a}", 2, "\u{203a} "),
        ("agent with >", 3, "> "),
        ("main, a no-break space", 1, "\u{276f}\u{a0}"),
        ("agent, a no-break space", 2, "\u{276f}\u{a0}"),
        ("main, two spaces", 1, "\u{276f}  "),
        ("agent, two spaces", 2, "\u{276f}  "),
        ("the overflow row", last, "\u{276f} "),
    ] {
        let rows = join(&head(AUTO), &with_lead(block.clone(), at, lead));
        assert_eq!(footer_of(&rows), Footer::Unknown, "{name}");
        assert_ne!(last_row(&rows), AUTO, "{name}");
    }
}

#[test]
fn neg_two_rows_with_the_pointer_are_not_cut() {
    let block = Subagents::of(3).rows();
    let lead = "\u{276f} ";
    let all = (1..block.len()).fold(block.clone(), |b, at| with_lead(b, at, lead));
    for (name, extra) in [
        (
            "main and an agent",
            with_lead(with_lead(block.clone(), 1, lead), 3, lead),
        ),
        (
            "two agents",
            with_lead(with_lead(block.clone(), 2, lead), 4, lead),
        ),
        ("all rows", all),
    ] {
        let rows = join(&head(AUTO), &extra);
        assert_eq!(footer_of(&rows), Footer::Unknown, "{name}");
        assert_ne!(last_row(&rows), AUTO, "{name}");
    }
}

#[test]
fn neg_the_keyboard_hint_in_place_of_the_mode_line_stays_unknown() {
    let main = "\u{2191}/\u{2193} to select";
    let row = "Enter to view \u{b7} x to stop \u{b7} ctrl+x ctrl+k to stop all agents";
    for hint in [main, row] {
        for footer in [hint.to_owned(), format!("-- INSERT -- {hint}")] {
            for pointer in [Pointer::Main, Pointer::Agent(0), Pointer::Agent(1)] {
                let rows = join(&head(&footer), &pointed(2, 0, pointer));
                assert_eq!(footer_of(&rows), Footer::Unknown, "{footer}");
                assert_ne!(last_row(&rows), footer, "{footer}");
            }
        }
    }
}
