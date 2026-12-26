//! The ways an End goes through: what is sent, in which order, and when it says ended.

use std::sync::atomic::{AtomicBool, Ordering};

use fake_claude::machine::{Act, Scene};

use super::*;
use crate::features::control::app::drawn_tests::{SELECT, question, rule, show, unread};

fn prompt() -> Setup {
    Setup {
        scene: Scene::Prompt {
            question: "Do you want to proceed?".to_owned(),
            options: vec!["Yes".to_owned(), "No".to_owned()],
        },
        ..Setup::default()
    }
}

/// How long the writer's clock went on while `call` ran.
fn took(agent: &Agent, call: impl FnOnce()) -> Duration {
    let writer = writer(agent);
    let since = writer.now();
    call();
    writer.now().saturating_duration_since(since)
}

#[test]
fn pos_an_idle_agent_ends_and_the_answer_waits_for_the_exit() {
    let agent = idle();

    assert_eq!(by_app(&agent), ended(true));

    assert!(!agent.service.sessions.is_live(&agent.id));
    assert_eq!(agent.rig.log(), [&b"/"[..], b"exit", b"\r"]);
    assert!(writer(&agent).exit_typed_at().is_some());
}

#[test]
fn pos_the_command_line_ends_an_idle_agent() {
    let agent = idle();

    assert_eq!(by_command(&agent), ended(true));

    assert_eq!(log(&agent), "/exit\r");
}

#[test]
fn pos_a_busy_agent_is_interrupted_then_ended() {
    for by in [EndBy::App, EndBy::Command] {
        let agent = with(busy());

        let time = took(&agent, || assert_eq!(end(&agent, by), ended(true)));

        assert_eq!(log(&agent), "\x1b/exit\r", "{by:?}");
        // It waits for what the Escape does before it types.
        assert!(time >= Duration::from_secs(1), "{time:?}");
    }
}

#[test]
fn pos_a_busy_agent_in_vim_insert_is_interrupted_then_ended() {
    let agent = with(busy_insert());

    assert_eq!(by_app(&agent), ended(true));

    assert_eq!(log(&agent), "\x1b\x1bi/exit\r");
}

#[test]
fn pos_the_app_declines_a_prompt_first() {
    for turn in [false, true] {
        let agent = with(Setup {
            busy: turn,
            ..prompt()
        });

        assert_eq!(by_app(&agent), ended(true), "{turn}");

        assert_eq!(log(&agent), "\x1b/exit\r", "{turn}");
    }
}

#[test]
fn pos_a_list_of_subagents_below_the_footer_does_not_stop_end() {
    let footer = [
        "  \u{23f8} plan mode on (shift+tab to cycle)",
        "",
        "  \u{23fa} main",
        "  \u{25ef} Explore  scan the repo  5s",
    ];
    let agent = with(Setup {
        scene: Scene::Rows {
            above: Vec::new(),
            footer: footer.map(str::to_owned).to_vec(),
        },
        ..Setup::default()
    });

    assert_eq!(by_app(&agent), ended(true));

    assert_eq!(log(&agent), "/exit\r");
}

#[test]
fn pos_the_app_declines_a_question_first() {
    let agent = idle();
    let rule = rule();
    show(&agent, &question(&rule, SELECT));

    assert_eq!(by_app(&agent), ended(true));

    assert_eq!(log(&agent), "\x1b/exit\r");
}

#[test]
fn pos_the_app_presses_escape_once_on_a_dialog_nika_cannot_read_and_ends() {
    for (name, rows) in unread() {
        let agent = idle();
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        show(&agent, &rows);

        assert_eq!(by_app(&agent), ended(true), "{name}");

        assert_eq!(log(&agent), "\x1b/exit\r", "{name}");
    }
}

#[test]
fn pos_a_screen_that_changes_before_the_escape_is_read_again() {
    let agent = with(prompt());
    agent.rig.after_readings(&writer(&agent), |n| {
        (n == 1).then(|| Act::Rows(vec!["a line of output".to_owned()]))
    });

    assert_eq!(by_app(&agent), ended(true));

    assert_eq!(log(&agent), "\x1b/exit\r");
}

#[test]
fn pos_an_end_after_an_interrupt_types_its_own_exit_and_gives_the_slot_back() {
    let agent = with(busy());
    let writer = writer(&agent);
    let free = Arc::new(AtomicBool::new(false));
    let (machine, seen, probe) = (
        Arc::clone(&agent.rig.machine),
        Arc::clone(&free),
        Arc::clone(&writer),
    );
    agent.rig.after_readings(&writer, move |_| {
        // A reading of the typing: the `/` is out.
        if read(&machine).log().iter().any(|write| write == b"/") {
            seen.fetch_or(probe.interrupt().is_ok(), Ordering::SeqCst);
        }
        None
    });

    assert_eq!(by_app(&agent), ended(true));

    assert!(free.load(Ordering::SeqCst), "a Stop could not run");
    assert_eq!(log(&agent), "\x1b/exit\r");
}
