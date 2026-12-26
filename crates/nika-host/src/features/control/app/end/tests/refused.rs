//! What End refuses, and what of it has been sent by then.

use fake_claude::machine::{Act, ModeLine, Scene};
use nika_kernel::error::ErrorCode;

use super::*;
use crate::features::control::app::drawn_tests::{
    SELECT, imports, notes, question, rule, show, unread,
};
use crate::features::sessions::{Ask, Reading, TerminalSink, Wait};

/// An agent whose screen is `rows`, which read as `premise` says.
fn drawn(rows: &[&str], premise: impl Fn(&Reading) -> bool) -> Agent {
    let agent = idle();
    show(&agent, rows);
    let reading = agent.rig.terminal.last().unwrap();
    assert!(premise(&reading), "{reading:?}");
    agent
}

fn notes_open(reading: &Reading) -> bool {
    matches!(
        reading.ask,
        Some(
            Ask::Dialog {
                notes_open: true,
                ..
            } | Ask::Unread { notes_open: true }
        )
    )
}

/// The box with a footer that nika does not know.
fn unknown_footer(setup: Setup) -> Setup {
    Setup {
        scene: Scene::Rows {
            above: Vec::new(),
            footer: vec!["  status".to_owned()],
        },
        ..setup
    }
}

fn drafted(setup: Setup) -> Setup {
    Setup {
        draft: "my own words".to_owned(),
        ..setup
    }
}

fn confirm_screen() -> Agent {
    let rule = rule();
    drawn(&imports(&rule), |r| r.ask == Some(Ask::Confirm))
}

fn unreadable_footer_without_a_box() -> Agent {
    let rule = rule();
    let title = format!("{} tidy the notes \u{2500}", "\u{2500}".repeat(20));
    let rows = [
        &title,
        "\u{276f}\u{a0}\x1b[2mMessage @demo-type\u{2026}\x1b[0m",
        &rule,
        "  \u{2191}/\u{2193} to select",
    ];
    drawn(&rows, |r| r.ask.is_none() && r.input.is_none())
}

#[test]
fn neg_confirm_and_an_unknown_screen_get_no_key_from_the_app() {
    for agent in [confirm_screen(), unreadable_footer_without_a_box()] {
        assert_eq!(refused(by_app(&agent)), untouched("mode-unknown"));
        assert_eq!(log(&agent), "");
    }
}

#[test]
fn neg_the_command_line_does_not_end_over_anything_open() {
    let rule = rule();
    let (title, rows) = &unread()[0];
    let exit: Vec<&str> = rows.iter().map(String::as_str).collect();
    let prompt = idle();
    prompt.rig.prompt("Do you want to proceed?");
    let screens = [
        ("a prompt", prompt),
        ("a question", drawn(&question(&rule, SELECT), Reading::asks)),
        ("open notes", drawn(&notes(&rule), notes_open)),
        (*title, drawn(&exit, Reading::asks)),
        ("a confirm", confirm_screen()),
        ("an unknown footer", with(unknown_footer(Setup::default()))),
        ("an unknown footer while busy", with(unknown_footer(busy()))),
    ];
    for (name, agent) in screens {
        assert_eq!(
            refused(by_command(&agent)),
            untouched("prompt-open"),
            "{name}"
        );
        assert_eq!(log(&agent), "", "{name}");
    }
}

#[test]
fn neg_open_notes_get_no_key_from_the_app() {
    let rule = rule();
    let agent = drawn(&notes(&rule), notes_open);

    assert_eq!(refused(by_app(&agent)), untouched("notes-open"));

    assert_eq!(log(&agent), "");
}

#[test]
fn neg_notes_that_open_after_the_first_reading_get_no_key() {
    let agent = idle();
    let rule = rule();
    show(&agent, &question(&rule, SELECT));
    let terminal = Arc::clone(&agent.rig.terminal);
    agent.rig.after_readings(&writer(&agent), move |n| {
        if n == 1 {
            let rows = notes(&rule);
            let drawn = format!("\x1b[2J\x1b[H{}", rows.join("\r\n"));
            terminal.feed(drawn.as_bytes());
        }
        None
    });

    assert_eq!(refused(by_app(&agent)), untouched("notes-open"));

    assert_eq!(log(&agent), "");
}

#[test]
fn neg_the_command_line_looks_again_before_the_escape_of_a_turn() {
    let agent = with(busy());
    agent.rig.after_readings(&writer(&agent), |n| {
        (n == 1).then(|| Act::Scene(unknown_footer(Setup::default()).scene))
    });

    assert_eq!(refused(by_command(&agent)), untouched("prompt-open"));

    assert_eq!(log(&agent), "");
}

#[test]
fn neg_a_box_with_text_types_nothing() {
    let agent = with(drafted(Setup::default()));

    assert_eq!(refused(by_app(&agent)), untouched("input-not-empty"));

    assert_eq!(log(&agent), "");
    assert_eq!(writer(&agent).exit_typed_at(), None);
}

#[test]
fn neg_a_box_with_text_after_the_escape_says_of_the_escape() {
    let agent = with(drafted(busy()));

    assert_eq!(refused(by_app(&agent)), pressed("input-not-empty", 1));

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_turn_that_starts_between_the_two_looks_gets_no_command() {
    let agent = idle();
    agent
        .rig
        .after_readings(&writer(&agent), |n| (n == 2).then_some(Act::Busy(true)));

    assert_eq!(refused(by_app(&agent)), untouched("not-idle"));

    assert_eq!(log(&agent), "");
}

#[test]
fn neg_a_screen_that_differs_between_the_two_looks_gets_no_command() {
    let agent = idle();
    agent.rig.after_readings(&writer(&agent), |n| {
        (n == 2).then_some(Act::Mode(ModeLine::Plan))
    });

    assert_eq!(refused(by_app(&agent)), untouched("not-idle"));

    assert_eq!(log(&agent), "");
}

#[test]
fn neg_a_dialog_that_stays_gets_one_escape_and_no_command() {
    let agent = quirky(Setup::default(), vec![Quirk::Swallow { nth: 1 }]);
    let (name, rows) = &unread()[1];
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    show(&agent, &rows);

    assert_eq!(refused(by_app(&agent)), pressed("not-idle", 1), "{name}");

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_screen_that_nika_cannot_read_after_the_escape_gets_no_command() {
    let agent = with(busy());
    let (terminal, machine) = (
        Arc::clone(&agent.rig.terminal),
        Arc::clone(&agent.rig.machine),
    );
    // End waits after its Escape, on a clock that only goes on between two steps: the screen
    // changes during that wait, once the program has drawn what the Escape did.
    let mut drawn = false;
    let step = move || {
        let pressed = !read(&machine).log().is_empty();
        if !drawn && pressed && !terminal.fresh().unwrap().busy {
            let rule = rule();
            let screen = format!("\x1b[2J\x1b[H{}", imports(&rule).join("\r\n"));
            terminal.feed(screen.as_bytes());
            drawn = true;
        }
    };

    let answer = drive_with(&agent, step, |service, id| service.end(id, EndBy::App));

    assert_eq!(refused(answer), pressed("mode-unknown", 1));
    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_turn_that_an_escape_does_not_end_gets_no_command() {
    let agent = quirky(busy(), vec![Quirk::Swallow { nth: 1 }]);

    assert_eq!(refused(by_app(&agent)), pressed("not-idle", 1));

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_an_insert_marker_that_stays_after_the_escape_gets_no_second_key() {
    let agent = quirky(busy_insert(), vec![Quirk::Swallow { nth: 1 }]);

    assert_eq!(refused(by_app(&agent)), pressed("mode-unknown", 1));

    assert_eq!(log(&agent), ESC);
}

#[test]
fn pos_a_refused_end_leaves_the_lock_free_for_the_next_one() {
    let agent = idle();
    let writer = writer(&agent);
    let slot = writer.interrupt().unwrap();
    assert_eq!(refused(by_app(&agent)), untouched("not-idle"));
    drop(slot);

    assert_eq!(by_app(&agent), ended(true));
}

#[test]
fn neg_no_escape_while_a_rating_could_be_taken_back() {
    let agent = with(busy());
    writer(&agent).hold_undo();

    assert_eq!(refused(by_app(&agent)), untouched("survey-undo"));

    assert_eq!(log(&agent), "");
}

#[test]
fn neg_a_stop_that_runs_keeps_end_out() {
    let agent = idle();
    let writer = writer(&agent);
    let slot = writer.interrupt().unwrap();

    assert_eq!(refused(by_app(&agent)), untouched("not-idle"));

    drop(slot);
    assert_eq!(log(&agent), "");
}

#[test]
fn neg_a_stop_of_the_user_between_the_lock_and_the_interrupt_ends_the_end() {
    let agent = with(busy());
    let writer = writer(&agent);

    let answer = drive(&agent, move |service, id| {
        let held = writer.hold(Wait::No).unwrap();
        service.stop(id).unwrap();
        service.end_held(id, &writer, held, EndBy::App)
    });

    assert_eq!(refused(answer), untouched("not-idle"));
    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_another_who_types_keeps_end_out() {
    let agent = idle();
    let writer = writer(&agent);
    let held = writer.hold(Wait::No).unwrap();

    assert_eq!(refused(by_app(&agent)), untouched("busy-switching"));

    drop(held);
    assert_eq!(log(&agent), "");
}

#[test]
fn neg_too_many_requests_end_nothing() {
    let agent = idle();
    while writer(&agent).count_request().is_ok() {}

    let error = by_app(&agent).unwrap_err();

    assert_eq!(error.code, ErrorCode::RateLimited);
    assert_eq!(log(&agent), "");
}

#[test]
fn neg_an_agent_that_the_table_does_not_know_or_that_ended_is_refused() {
    let agent = idle();
    let other = AgentId::from_bytes([0x66; 8]);
    let unknown = agent.service.end(&other, EndBy::App).unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);

    agent.rig.terminal.end();
    assert_eq!(refused(by_app(&agent)), untouched("ended"));
}

#[test]
fn neg_text_that_is_left_in_the_terminal_is_said() {
    let agent = quirky(
        Setup::default(),
        vec![Quirk::Then {
            nth: 2,
            act: Act::Type("x".to_owned()),
        }],
    );

    let (reason, detail) = refused(by_app(&agent));

    assert_eq!(reason, "not-at-prompt");
    assert_eq!(detail, Some(json!({"left": true})));
    assert!(!log(&agent).contains('\r'));
}

#[test]
fn neg_an_agent_that_stays_is_not_reported_ended() {
    // The third write is the Enter: the machine ignores it and stays.
    let agent = quirky(Setup::default(), vec![Quirk::Swallow { nth: 3 }]);

    assert_eq!(by_app(&agent), ended(false));

    assert!(agent.service.sessions.is_live(&agent.id));
    assert_eq!(log(&agent), "/exit\r");
    assert!(writer(&agent).exit_typed_at().is_some());
}
