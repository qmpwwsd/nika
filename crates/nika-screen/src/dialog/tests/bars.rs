//! Port map row G18: the bar of a long question and the rows as wide as the pane.

use super::fixtures::{
    Ask, Opt, ask, at, opt, plain_style, q_at, question_rows, read_at, reason_at, row_at, rule,
    step_at, strings,
};
use crate::dialog::Reason;
use crate::fixture::{row, spans, tasks::Tasks};
use crate::screen::{Row, Style};
use crate::text::width;

const C: u16 = 64;

/// A made-up text of exactly `n` characters that ends in a letter.
fn words(n: usize) -> String {
    let mut text: String = "amber river quiet maple stone cedar hazel "
        .repeat(8)
        .chars()
        .take(n)
        .collect();
    if text.ends_with(' ') {
        text.pop();
        text.push('x');
    }
    text
}

fn bar(text: &str) -> Row {
    let dim = Style {
        dim: true,
        ..Style::default()
    };
    let bold = Style {
        bold: true,
        ..Style::default()
    };
    spans(&[("\u{2502}", dim), (" ", plain_style()), (text, bold)])
}

fn barred(texts: &[String]) -> Vec<Row> {
    texts.iter().map(|t| bar(t)).collect()
}

fn plain(texts: &[String]) -> Vec<Row> {
    texts.iter().flat_map(|t| question_rows(&[t])).collect()
}

fn question() -> [String; 3] {
    [words(62), words(60), words(31)]
}

fn wrapped_options() -> Vec<Opt> {
    vec![
        opt("Night start", &[&words(59), &words(53)]),
        opt("Day start", &[&words(55)]),
    ]
}

fn make(question: Vec<Row>, options: Vec<Opt>) -> Ask {
    Ask {
        cols: C,
        tabs: strings(&["Plan"]),
        question,
        options,
        ..ask()
    }
}

fn barred_ask() -> Ask {
    make(barred(&question()), wrapped_options())
}

fn reason_of(question: Vec<Row>) -> Option<Reason> {
    reason_at(make(question, wrapped_options()).rows(), C)
}

#[test]
fn pos_the_fixture_has_a_pane_wide_question_row_and_description_row() {
    let rows = barred_ask().rows();
    let question = row_at(&rows, "\u{2502} ");
    assert_eq!(width(&rows[question].text()), usize::from(C));
    assert!(rows.iter().any(|r| {
        let text = r.text();
        width(&text) == usize::from(C) && text.starts_with("     ")
    }));
    assert_eq!(
        rows.iter().map(|r| width(&r.text())).max(),
        Some(usize::from(C))
    );
}

#[test]
fn pos_a_bar_on_every_question_row_is_left_out() {
    let read = q_at(barred_ask().rows(), C);
    assert_eq!(read.question, question().join(" "));
    let short = [words(40), words(31)];
    let without = step_at(make(plain(&short), wrapped_options()).rows(), C);
    let with = step_at(make(barred(&short), wrapped_options()).rows(), C);
    assert_eq!(with, without);
}

#[test]
fn pos_one_barred_row_reads_when_it_does_not_fill_the_pane() {
    let one = |cols| Ask {
        cols,
        tabs: strings(&["Plan"]),
        question: barred(&[words(89)]),
        ..ask()
    };
    assert_eq!(super::fixtures::q(one(120).rows()).question, words(89));
    assert_eq!(reason_at(one(91).rows(), 91), Some(Reason::Wide));
}

#[test]
fn pos_a_wide_row_reads_when_the_next_row_continues_it() {
    let read = q_at(barred_ask().rows(), C);
    let description = read.options[0].description.clone();
    assert_eq!(description, Some(format!("{} {}", words(59), words(53))));
    let read = q_at(make(plain(&question()), wrapped_options()).rows(), C);
    assert_eq!(read.question, question().join(" "));
}

#[test]
fn pos_the_task_list_under_the_footer_changes_nothing() {
    let dialog = barred_ask().rows();
    let tasks = Tasks {
        cols: usize::from(C),
        doing: 1,
        open: 0,
        shown_done: 0,
        hidden_done: 0,
        labels: vec!["bake one loaf"],
        ..Tasks::named(false)
    };
    let mut both = dialog.clone();
    both.extend(tasks.rows().iter().map(|t| row(t)));
    let want = step_at(dialog, C);
    assert_eq!(step_at(both, C), want);
}

#[test]
fn neg_a_bar_on_some_question_rows_only_is_layout() {
    let rows_for = |flags: [bool; 3]| -> Vec<Row> {
        question()
            .iter()
            .zip(flags)
            .flat_map(|(t, on)| {
                if on {
                    vec![bar(t)]
                } else {
                    question_rows(&[t])
                }
            })
            .collect()
    };
    for flags in [
        [true, false, false],
        [false, false, true],
        [false, true, false],
        [true, true, false],
        [false, true, true],
    ] {
        assert_eq!(
            reason_of(rows_for(flags)),
            Some(Reason::Layout),
            "{flags:?}"
        );
    }
    assert_eq!(reason_of(rows_for([true, true, true])), None);
    assert_eq!(reason_of(rows_for([false, false, false])), None);
    let lone = vec![bar(&words(40)), bar("").clone(), bar(&words(30))];
    assert_eq!(reason_of(lone), Some(Reason::Layout));
}

#[test]
fn neg_a_wide_question_row_with_nothing_continuing_it_is_wide() {
    assert_eq!(
        reason_of(barred(&[words(40), words(62)])),
        Some(Reason::Wide)
    );
    assert_eq!(
        reason_of(plain(&[words(40), words(64)])),
        Some(Reason::Wide)
    );
    assert_eq!(reason_of(barred(&[words(62), words(31)])), None, "control");
    let mut gap = barred(&[words(62)]);
    gap.push(row(""));
    gap.extend(barred(&[words(31)]));
    assert_eq!(reason_of(gap), Some(Reason::Wide));
    assert_eq!(reason_of(barred(&[words(62)])), Some(Reason::Wide));
}

#[test]
fn neg_a_wide_last_description_row_is_wide() {
    for (first, second) in [
        (vec![words(53), words(59)], vec![words(55)]),
        (vec![words(53)], vec![words(55), words(59)]),
        (vec![words(59)], vec![words(55)]),
    ] {
        let described = |label: &str, d: &[String]| Opt {
            label: label.to_owned(),
            desc: d.to_vec(),
        };
        let options = vec![
            described("Night start", &first),
            described("Day start", &second),
        ];
        let ask = make(barred(&question()), options);
        assert_eq!(reason_at(ask.rows(), C), Some(Reason::Wide), "{first:?}");
    }
}

#[test]
fn neg_a_wide_option_row_is_wide_with_or_without_a_description() {
    let label = words(usize::from(C) - 5);
    let with = vec![opt(&label, &[&words(40)]), opt("Day start", &[&words(55)])];
    let without = vec![opt(&label, &[]), opt("Day start", &[])];
    for options in [with, without] {
        let ask = make(barred(&question()), options);
        assert_eq!(reason_at(ask.rows(), C), Some(Reason::Wide));
    }
}

#[test]
fn neg_the_sig_depends_on_the_question_text_not_on_the_bar() {
    let sig_of = |question| step_at(make(question, wrapped_options()).rows(), C).sig;
    let base = sig_of(plain(&["Which step comes next?".to_owned()]));
    let barred_one = sig_of(barred(&["Which step comes next?".to_owned()]));
    assert_eq!(base, barred_one);
    assert_ne!(
        sig_of(barred(&["Which step comes first?".to_owned()])),
        barred_one
    );
    let rows = make(vec![rule(C)], wrapped_options()).rows();
    assert!(read_at(rows.clone(), C).is_some() && crate::dialog::opt_shape(&at(rows, C)));
}
