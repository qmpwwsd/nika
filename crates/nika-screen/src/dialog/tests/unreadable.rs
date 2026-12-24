//! Port map row G8, first half: cut, clipped, wide, numbers and tab.

use super::fixtures::{
    Ask, COLS, Mark, Strip, ask, at, checks, opt, opts, reason, reason_at, row_at, strings,
    texts_rows,
};
use super::review_fixture::Review;
use crate::dialog::{Dialog, DialogKind, Reason, dialog};
use crate::fixture::row;
use crate::screen::Row;

fn three() -> Vec<String> {
    strings(&["Project", "Tools", "Mode"])
}

fn clipped_header() -> Ask {
    Ask {
        tabs: strings(&["Project", "To\u{2026}"]),
        ..ask()
    }
}

fn labelled(first: &str) -> Ask {
    let mut options = opts();
    options[0] = opt(first, &["x"]);
    Ask { options, ..ask() }
}

pub(super) fn assert_reason(rows: Vec<Row>, want: Reason) {
    assert_eq!(reason(rows), Some(want));
}

#[test]
fn neg_no_top_rule_or_no_strip_is_cut() {
    let mut blank_top = ask().parts();
    blank_top.top = texts_rows(&[""]);
    let mut no_top = ask().parts();
    no_top.top.clear();
    let mut no_strip = ask().parts();
    no_strip.strip.clear();
    for parts in [blank_top, no_top, no_strip] {
        assert_reason(parts.rows(), Reason::Cut);
    }
    let review = Review::default().rows();
    let rule = row_at(&review, "\u{2500}\u{2500}");
    let mut cut = review;
    cut[rule] = row("");
    assert_reason(cut, Reason::Cut);
}

#[test]
fn neg_a_question_cut_at_the_top_is_unreadable_as_cut() {
    let rows = ask().rows();
    let first = row_at(&rows, "1. acme-api");
    assert_eq!(
        super::fixtures::read(rows[first..].to_vec()),
        Some(Dialog::Unreadable {
            kind: Some(DialogKind::Ask),
            reason: Reason::Cut,
        })
    );
}

#[test]
fn neg_a_text_that_ends_in_an_ellipsis_is_clipped() {
    assert_reason(clipped_header().rows(), Reason::Clipped);
    assert_reason(labelled("acme-ap\u{2026}").rows(), Reason::Clipped);
    let question = super::fixtures::question_rows(&["Which project should I o\u{2026}"]);
    assert_reason(Ask { question, ..ask() }.rows(), Reason::Clipped);
}

#[test]
fn neg_the_cut_top_wins_over_an_ellipsis() {
    let mut header = clipped_header().parts();
    header.top = texts_rows(&[""]);
    assert_reason(header.rows(), Reason::Cut);
    let question = super::fixtures::question_rows(&["Which project should I o\u{2026}"]);
    let mut asked = Ask { question, ..ask() }.parts();
    asked.strip.clear();
    assert_reason(asked.rows(), Reason::Cut);
}

#[test]
fn neg_a_short_pane_that_lost_the_strip_is_cut() {
    let footer = super::fixtures::footer_text("Tab/Arrow keys", false, false);
    let rule = "\u{2500}".repeat(usize::from(COLS));
    let rows14 = texts_rows(&[
        "",
        "Which project should I open?",
        "",
        "\u{276f} 1. acme-api",
        "     Open the acme-api project.",
        "  2. web-shop",
        "     needs.",
        "\u{2193} 3. demo-api",
        "     Open the demo-api project.",
        &rule,
        "  5. Chat about this",
        "",
        &footer,
    ]);
    assert_reason(rows14, Reason::Cut);
    let mut rows10 = Ask {
        tabs: three(),
        ..ask()
    }
    .parts();
    rows10.top.clear();
    rows10.options = texts_rows(&["\u{276f} 1. acme-api", "     Open the acme-api project."]);
    assert_reason(rows10.rows(), Reason::Cut);
}

#[test]
fn neg_a_scrolled_option_list_without_the_top_rule_is_cut() {
    let mut parts = Ask {
        tabs: three(),
        focus: 4,
        ..ask()
    }
    .parts();
    parts.top.clear();
    parts.options = texts_rows(&[
        "\u{2191} 2. web-shop",
        "     Open the web-shop project.",
        "  3. demo-api",
        "     Open the demo-api project.",
        "\u{276f} 4. Type something.",
    ]);
    assert_reason(parts.rows(), Reason::Cut);
}

#[test]
fn neg_a_footer_split_where_claude_would_not_wrap_it_is_layout() {
    let two = Ask {
        cols: 70,
        focus: 4,
        footer: Some(strings(&[
            "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} ctrl+g to edit in Vim",
            "\u{b7} Esc to cancel",
        ])),
        ..ask()
    };
    assert_eq!(reason_at(two.rows(), 70), None);
    assert_eq!(super::fixtures::step_at(two.rows(), 70).sig.len(), 16);
    assert_eq!(reason_at(two.rows(), 90), Some(Reason::Layout));
    let three = Ask {
        cols: 40,
        tabs: strings(&["Project"]),
        focus: 4,
        footer: Some(strings(&[
            "-- INSERT -- \u{b7} Enter to select \u{b7}",
            "\u{2191}/\u{2193} to navigate \u{b7} ctrl+g to",
            "edit in Vim",
        ])),
        ..ask()
    };
    assert_eq!(reason_at(three.rows(), 40), Some(Reason::Layout));
    assert!(dialog(&at(three.rows(), 40)).is_some());
    let wide_pane = Ask {
        cols: 70,
        focus: 4,
        footer: Some(strings(&[
            "-- INSERT -- \u{b7} Enter to select \u{b7}",
            "Tab/Arrow keys to navigate \u{b7} ctrl+g to",
            "edit in Vim",
        ])),
        ..ask()
    };
    assert_eq!(
        super::fixtures::read_at(wide_pane.rows(), 70),
        Some(Dialog::Unreadable {
            kind: Some(DialogKind::Ask),
            reason: Reason::Layout,
        })
    );
}

#[test]
fn neg_a_region_row_as_wide_as_the_pane_is_wide() {
    let width = usize::from(COLS);
    let described = |d: String| {
        let mut options = opts()[..2].to_vec();
        options[0] = opt("acme-api", &[&d]);
        Ask { options, ..ask() }
    };
    assert_reason(described("d".repeat(width - 5)).rows(), Reason::Wide);
    let fits = format!("Open {}", "d".repeat(width - 11));
    let read = super::fixtures::q(described(fits).rows());
    let description = read.options[0].description.as_deref().unwrap_or_default();
    assert_eq!(description.len(), width - 6);
    let question = super::fixtures::question_rows(&[&"q".repeat(width)]);
    assert_reason(Ask { question, ..ask() }.rows(), Reason::Wide);
    let mut strip = ask().parts();
    let long = format!(
        "\u{2190}  \u{2610} Project  {}  \u{2714} Submit  \u{2192}",
        "x".repeat(width)
    );
    strip.strip = vec![row(&long)];
    assert_reason(strip.rows(), Reason::Wide);
}

#[test]
fn neg_a_label_that_may_have_wrapped_is_wide() {
    let row64 = "x".repeat(59);
    let options = vec![
        opt(&row64, &["Opens the project."]),
        opt("web-shop", &["y"]),
    ];
    let long = Ask {
        cols: 70,
        options,
        ..ask()
    };
    assert_eq!(reason_at(long.rows(), 70), Some(Reason::Wide));
    let options = vec![
        opt(
            "web-shop storefront with the long",
            &[
                "checkout and payments service",
                "Open the web-shop project.",
            ],
        ),
        opts()[1].clone(),
    ];
    let wrapped = Ask {
        cols: 40,
        options,
        tabs: strings(&["Project"]),
        ..ask()
    };
    assert_eq!(reason_at(wrapped.rows(), 40), Some(Reason::Wide));
}

#[test]
fn neg_a_pane_narrower_than_twenty_cells_is_wide() {
    for cols in [19, 1, 0] {
        assert_eq!(reason_at(ask().rows(), cols), Some(Reason::Wide), "{cols}");
    }
}

#[test]
fn neg_the_forty_column_capture_is_clipped_never_a_form() {
    let tabs = strings(&["Project", "To\u{2026}", "Mo\u{2026}"]);
    let strip = Strip {
        tabs,
        current: vec![0],
        answered: Vec::new(),
        submit: true,
        mark: Mark::Bg,
        bracket: false,
    };
    let rule = "\u{2500}".repeat(40);
    let mut rows = vec![row(""), row(&rule), strip.row()];
    rows.extend(texts_rows(&[
        "",
        "Which project should I open for the",
        "weekly release review today?",
        "",
        "\u{276f} 1. acme-api",
        "     Open the acme-api project.",
        "  2. web-shop storefront with the long",
        "     checkout and payments service",
        "     Open the web-shop project,",
        "     including the checkout service and",
        "     the payments gateway, with every",
        "     shared library it needs.",
        "  3. demo-api",
        "     Open the demo-api project.",
        "  4. Type something.",
        &rule,
        "  5. Chat about this",
        "",
        "Enter to select \u{b7} Tab/Arrow keys to",
        "navigate \u{b7} Esc to cancel",
    ]));
    assert!(dialog(&at(rows.clone(), 40)).is_some());
    assert_eq!(reason_at(rows, 40), Some(Reason::Clipped));
}

#[test]
fn neg_an_option_number_above_nine_is_numbers() {
    let many = |n: usize| (1..=n).map(|i| opt(&format!("opt{i}"), &["d"])).collect();
    assert_reason(
        Ask {
            options: many(8),
            ..ask()
        }
        .rows(),
        Reason::Numbers,
    );
    let seven = super::fixtures::q(
        Ask {
            options: many(7),
            ..ask()
        }
        .rows(),
    );
    assert_eq!(seven.chat, Some(9));
}

#[test]
fn neg_a_gap_a_wrong_chat_row_or_a_wrong_first_number_is_numbers() {
    let mut gap = ask().rows();
    let third = row_at(&gap, "3. demo-api");
    gap[third] = row("  4. demo-api");
    assert_reason(gap, Reason::Numbers);
    for chat in ["  7. Chat about this", ""] {
        let mut parts = ask().parts();
        parts.chat = texts_rows(&[chat]);
        assert_reason(parts.rows(), Reason::Numbers);
    }
    let mut late = ask().parts();
    late.question = texts_rows(&["Which?"]);
    late.options = texts_rows(&[
        "\u{276f} 2. acme-api",
        "  3. web-shop",
        "  4. Type something.",
    ]);
    assert_reason(late.rows(), Reason::Numbers);
}

#[test]
fn neg_a_button_row_that_does_not_match_the_boxes_is_numbers() {
    let mut single = ask().parts();
    single.options.push(row("     Next"));
    assert_reason(single.rows(), Reason::Numbers);
    let mut multi = Ask {
        multi: true,
        options: checks(),
        ..ask()
    }
    .parts();
    multi.options.pop();
    assert_reason(multi.rows(), Reason::Numbers);
}

#[test]
fn neg_two_faults_report_the_first_reason() {
    let mut rows = ask().rows();
    let third = row_at(&rows, "3. demo-api");
    rows[third] = row("  4. demo-api");
    let first = row_at(&rows, "1. acme-api");
    assert_reason(rows[first..].to_vec(), Reason::Cut);
}

#[test]
fn neg_no_mark_two_marks_or_a_half_marked_token_is_tab() {
    assert_reason(
        Ask {
            mark: Mark::None,
            ..ask()
        }
        .rows(),
        Reason::Tab,
    );
    assert_reason(
        Ask {
            current: vec![0, 1],
            ..ask()
        }
        .rows(),
        Reason::Tab,
    );
    assert_reason(
        Ask {
            current: Vec::new(),
            ..ask()
        }
        .rows(),
        Reason::Tab,
    );
    let mut rows = ask().rows();
    let strip = row_at(&rows, "Project  ");
    rows[strip] = crate::fixture::spans(&[
        ("\u{2190} ", crate::screen::Style::default()),
        (" \u{2610} Pro", Mark::Bg.style()),
        (
            "ject  \u{2610} Tools   \u{2714} Submit  \u{2192}",
            crate::screen::Style::default(),
        ),
    ]);
    assert_reason(rows, Reason::Tab);
}
