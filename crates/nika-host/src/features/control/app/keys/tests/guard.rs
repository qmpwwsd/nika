//! The bypass guard over `session.keys`: the cases of the keys route of 0.x.

use super::*;
use crate::features::sessions::{FakeScreen, Terminal};
use crate::shared::clock::FakeClock;

const BYPASS: &str = "Enable bypass permissions?";

/// The asks that can answer a question, one of each kind.
fn answers() -> [KeysAsk; 4] {
    [
        keys(&[NamedKey::Enter]),
        keys(&[NamedKey::BTab]),
        text("2"),
        paste("x"),
    ]
}

/// A screen whose box and mode line stand between `above` and `footer`.
fn rows(above: &[&str], footer: &[&str]) -> Setup {
    let owned = |rows: &[&str]| rows.iter().map(|&row| row.to_owned()).collect();
    Setup {
        scene: Scene::Rows {
            above: owned(above),
            footer: owned(footer),
        },
        ..Setup::default()
    }
}

/// Every answer is refused for `reason` and nothing goes out.
fn refused_all(agent: &Agent, reason: &str) {
    for ask in answers() {
        let shown = format!("{ask:?}");
        let refused = refusal(agent.keys(ask));
        assert_eq!(refused, (reason.to_owned(), json!(0)), "{shown}");
    }
    assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn neg_enter_a_digit_and_a_paste_are_refused_at_a_bypass_prompt() {
    for question in [BYPASS, "Do you want to bypass the check?"] {
        let agent = Agent::idle();
        agent.rig.prompt(question);
        for ask in [
            keys(&[NamedKey::Enter]),
            text("1"),
            text("git log -3"),
            text("abc9"),
            paste("one line"),
            KeysAsk {
                keys: vec![NamedKey::Enter],
                ..text("ok1")
            },
        ] {
            let refused = refusal(agent.keys(ask));
            assert_eq!(refused, ("bypass-prompt".to_owned(), json!(0)));
        }
        assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new());
    }
}

#[test]
fn neg_shift_tab_at_a_bypass_prompt_is_refused() {
    let agent = Agent::idle();
    agent.rig.prompt(BYPASS);

    let alone = refusal(agent.keys(keys(&[NamedKey::BTab])));
    let after_up = refusal(agent.keys(keys(&[NamedKey::Up, NamedKey::BTab])));

    assert_eq!(alone, ("bypass-prompt".to_owned(), json!(0)));
    assert_eq!(after_up, ("bypass-prompt".to_owned(), json!(1)));
    assert_eq!(agent.rig.log(), [b"\x1b[A".to_vec()]);
}

/// The one-line paste of a program with no paste mode is as much an answer as any other.
#[test]
fn neg_a_paste_without_paste_mode_is_refused_at_a_bypass_prompt() {
    let agent = Agent::with(Setup {
        paste_mode: false,
        ..Setup::default()
    });
    agent.rig.prompt(BYPASS);

    let refused = refusal(agent.keys(paste("yes please")));

    assert_eq!(refused, ("bypass-prompt".to_owned(), json!(0)));
    assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn pos_a_prompt_that_does_not_mention_bypass_takes_every_answer() {
    for ask in [
        keys(&[NamedKey::Enter]),
        keys(&[NamedKey::Up, NamedKey::BTab]),
        text("2"),
        text("git log -3"),
        paste("one\ntwo"),
        KeysAsk {
            keys: vec![NamedKey::Enter],
            ..text("x")
        },
    ] {
        let agent = Agent::idle();
        agent.rig.prompt("Do you want to proceed?");
        let shown = format!("{ask:?}");

        assert!(agent.keys(ask).is_ok(), "{shown}");
    }
}

#[test]
fn pos_letters_arrows_escape_and_the_like_pass_at_a_bypass_prompt() {
    for ask in [
        text("hello world"),
        keys(&[
            NamedKey::Up,
            NamedKey::Down,
            NamedKey::Left,
            NamedKey::Right,
        ]),
        keys(&[NamedKey::CtrlU, NamedKey::Tab]),
        KeysAsk {
            keys: vec![NamedKey::CtrlC],
            ..text("abc")
        },
        keys(&[NamedKey::Escape]),
    ] {
        let agent = Agent::idle();
        agent.rig.prompt(BYPASS);
        let shown = format!("{ask:?}");

        assert!(agent.keys(ask).is_ok(), "{shown}");
        assert!(!agent.rig.log().is_empty(), "{shown}");
    }
}

#[test]
fn pos_enter_and_shift_tab_go_out_with_no_prompt_on_the_screen() {
    let agent = Agent::idle();

    assert_eq!(agent.keys(keys(&[NamedKey::Enter])), sent(1));
    assert_eq!(agent.keys(keys(&[NamedKey::BTab])), sent(1));

    assert_eq!(agent.rig.log(), [b"\r".to_vec(), b"\x1b[Z".to_vec()]);
}

#[test]
fn pos_shift_tab_leaves_the_bypass_mode() {
    let agent = Agent::with(Setup {
        mode: ModeLine::Bypass,
        ..Setup::default()
    });

    assert_eq!(agent.keys(keys(&[NamedKey::BTab])), sent(1));

    assert_eq!(agent.rig.log(), [b"\x1b[Z".to_vec()]);
}

/// The footer of the bypass mode is not a prompt: that session is still typed to.
#[test]
fn pos_a_session_in_bypass_mode_with_no_prompt_takes_enter_and_a_digit() {
    let agent = Agent::with(Setup {
        mode: ModeLine::Bypass,
        ..Setup::default()
    });

    assert_eq!(agent.keys(keys(&[NamedKey::Enter])), sent(1));
    assert_eq!(agent.keys(text("git log -3")), sent(1));
}

#[test]
fn neg_answers_at_a_confirm_dialog_that_mentions_bypass_are_refused() {
    let footer = [
        "Allow bypass permissions for this folder?",
        " Enter to confirm \u{b7} Esc to cancel",
    ];
    refused_all(&Agent::with(rows(&[], &footer)), "screen-unclear");
}

#[test]
fn neg_answers_under_a_slash_menu_that_names_bypass_are_refused() {
    let footer = [
        "  /bypass-cache   Skip the cache for one run",
        "  /bypass-ci      Rerun without CI",
    ];
    let setup = Setup {
        draft: "/byp".to_owned(),
        ..rows(&[], &footer)
    };
    refused_all(&Agent::with(setup), "screen-unclear");
}

#[test]
fn neg_answers_under_an_unknown_footer_that_names_bypass_are_refused() {
    let footer = ["something new about bypass"];
    refused_all(&Agent::with(rows(&[], &footer)), "screen-unclear");
}

#[test]
fn pos_an_unread_dialog_without_the_word_takes_enter() {
    let footer = [
        "Trust the files in this folder?",
        " Enter to confirm \u{b7} Esc to cancel",
    ];
    let agent = Agent::with(rows(&[], &footer));

    assert_eq!(agent.keys(keys(&[NamedKey::Enter])), sent(1));
}

#[test]
fn pos_the_word_in_plain_output_over_a_readable_footer_passes() {
    let agent = Agent::with(rows(
        &["the notes talk about bypass permissions"],
        &["  \u{23f5}\u{23f5} plan mode on (shift+tab to cycle)"],
    ));

    assert_eq!(agent.keys(keys(&[NamedKey::Enter])), sent(1));
}

#[test]
fn pos_the_word_above_the_window_of_a_prompt_does_not_count() {
    let agent = Agent::idle();
    let notes = "the notes talk about bypass permissions".to_owned();
    let filler = (0..16).map(|n| format!("output row {n}"));
    agent
        .rig
        .act(Act::Rows([notes].into_iter().chain(filler).collect()));
    agent.rig.prompt("Do you want to proceed?");

    assert_eq!(agent.keys(keys(&[NamedKey::Enter])), sent(1));
}

#[test]
fn neg_the_word_inside_the_window_of_a_prompt_counts() {
    let agent = Agent::idle();
    let notes = "the notes talk about bypass permissions".to_owned();
    agent.rig.act(Act::Rows(vec![notes]));
    agent.rig.prompt("Do you want to proceed?");

    let refused = refusal(agent.keys(keys(&[NamedKey::Enter])));

    assert_eq!(refused, ("bypass-prompt".to_owned(), json!(0)));
}

#[test]
fn neg_an_unreadable_screen_refuses_enter() {
    let id = AgentId::from_bytes([0x55; 8]);
    let screen = Box::new(FakeScreen::default().panic_on(b"boom"));
    let terminal = Terminal::start(&id, screen, Waits::default()).unwrap();
    let sessions = Arc::new(Sessions::new());
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new());
    sessions.add_terminal(id.clone(), Arc::clone(&terminal), Arc::clone(&clock));
    let activity = Activity::new(EventBus::new(), clock);
    let service = ControlService::new(sessions, activity);
    terminal.feed(b"boom");
    let since = Instant::now();
    while terminal.last().is_some() || terminal.fresh().is_ok() {
        assert!(since.elapsed() < WAIT, "the screen was not lost");
        thread::sleep(Duration::from_millis(5));
    }

    let refused = refusal(service.keys(&id, keys(&[NamedKey::Enter])));

    assert_eq!(refused, ("unavailable".to_owned(), json!(0)));
    assert_eq!(terminal.unwritten(), 0);
    terminal.end();
}

#[test]
fn neg_requests_that_wait_for_the_lock_have_counted() {
    let agent = Agent::idle();
    let writer = agent.service.sessions.writer(&agent.id).unwrap();
    let held = writer.hold(Wait::No).unwrap();
    let (done, answers) = mpsc::channel();
    for _ in 0..21 {
        let (service, id) = (Arc::clone(&agent.service), agent.id.clone());
        let done = done.clone();
        thread::spawn(move || done.send(service.keys(&id, keys(&[NamedKey::Up]))));
    }

    // The 21st, whichever it is, does not wait for the lock.
    let first = answers.recv_timeout(WAIT).expect("one answers at once");

    assert_eq!(refusal(first).0, "rate_limited");
    let since = Instant::now();
    let mut left = 20;
    while left > 0 {
        assert!(since.elapsed() < WAIT, "{left} still wait");
        agent.rig.advance(5000);
        if let Ok(answer) = answers.recv_timeout(Duration::from_millis(20)) {
            assert_eq!(refusal(answer).0, "busy-switching");
            left -= 1;
        }
    }
    drop(held);
    assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new());
}
