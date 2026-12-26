//! What `session.keys` types: the order, the pieces, the limits and where it stops. The agent is
//! the writer's rig, a real terminal whose program is the machine of `fake-claude`.

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use fake_claude::machine::{Act, ModeLine, Quirk, Scene, Setup};
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::AgentId;
use serde_json::{Value, json};

use super::*;
use crate::features::control::app::Activity;
use crate::features::sessions::{Rig, Sessions, TermIoError, TerminalSink, Waits, read};
use crate::shared::clock::Clock;
use crate::shared::events::EventBus;

mod guard;
pub(in crate::features::control::app) mod wait;

/// The longest a test waits for something that must happen.
const WAIT: Duration = Duration::from_secs(5);

/// A rig, and the service whose one agent has the rig's terminal.
pub(in super::super) struct Agent {
    pub(in super::super) rig: Rig,
    pub(in super::super) service: Arc<ControlService>,
    pub(in super::super) id: AgentId,
}

impl Agent {
    pub(in super::super) fn over(rig: Rig) -> Self {
        let sessions = Arc::new(Sessions::new());
        let id = AgentId::from_bytes([0x33; 8]);
        let clock: Arc<dyn Clock> = rig.clock.clone();
        sessions.add_terminal(id.clone(), Arc::clone(&rig.terminal), Arc::clone(&clock));
        let activity = Activity::new(EventBus::new(), clock);
        let service = Arc::new(ControlService::new(sessions, activity));
        Self { rig, service, id }
    }

    pub(in super::super) fn idle() -> Self {
        Self::over(Rig::idle())
    }

    pub(in super::super) fn with(setup: Setup) -> Self {
        Self::over(Rig::new(setup))
    }

    pub(in super::super) fn keys(&self, ask: KeysAsk) -> Result<Value, ErrorBody> {
        self.service.keys(&self.id, ask)
    }

    /// [`keys`](Self::keys) on a thread of its own.
    fn later(&self, ask: KeysAsk) -> mpsc::Receiver<Result<Value, ErrorBody>> {
        let (done, answer) = mpsc::channel();
        let (service, id) = (Arc::clone(&self.service), self.id.clone());
        thread::spawn(move || done.send(service.keys(&id, ask)));
        answer
    }
}

fn text(text: &str) -> KeysAsk {
    KeysAsk {
        text: Some(text.to_owned()),
        ..KeysAsk::default()
    }
}

fn paste(text: &str) -> KeysAsk {
    KeysAsk {
        paste: Some(text.to_owned()),
        ..KeysAsk::default()
    }
}

fn keys(keys: &[NamedKey]) -> KeysAsk {
    KeysAsk {
        keys: keys.to_vec(),
        ..KeysAsk::default()
    }
}

/// The reason of a refusal, or its code, and how many parts went out before it.
pub(in super::super) fn refusal(answer: Result<Value, ErrorBody>) -> (String, Value) {
    let error = answer.expect_err("a refusal");
    let code = error.code.as_str().to_owned();
    let sent = error.detail.map_or(Value::Null, |d| d["sent"].clone());
    (error.reason.unwrap_or(code), sent)
}

/// The answer of a request whose `n` writes all went out.
#[expect(clippy::unnecessary_wraps, reason = "compared with the op's answer")]
fn sent(n: usize) -> Result<Value, ErrorBody> {
    Ok(json!({"sent": n}))
}

#[test]
fn pos_text_then_keys_go_out_in_order() {
    let agent = Agent::idle();

    let answer = agent.keys(KeysAsk {
        keys: vec![NamedKey::Left, NamedKey::Enter],
        ..text("ab")
    });

    assert_eq!(answer, sent(3));
    // The terminal may join writes that wait, so the bytes are compared.
    assert_eq!(agent.rig.log().concat(), b"ab\x1b[D\r");
}

#[test]
fn pos_a_text_that_looks_like_options_is_one_write_of_itself() {
    let agent = Agent::idle();
    let typed = "-x --help; $(rm) \u{65e5}";

    assert_eq!(agent.keys(text(typed)), sent(1));

    assert_eq!(agent.rig.log(), [typed.as_bytes().to_vec()]);
}

#[test]
fn pos_the_keys_go_out_in_order_after_the_text() {
    let agent = Agent::idle();

    let answer = agent.keys(KeysAsk {
        keys: vec![NamedKey::Enter, NamedKey::CtrlC, NamedKey::BTab],
        ..text("ls")
    });

    assert_eq!(answer, sent(4));
    assert_eq!(agent.rig.log().concat(), b"ls\r\x03\x1b[Z");
}

#[test]
fn pos_every_named_key_is_sent_as_its_bytes() {
    let agent = Agent::idle();
    for key in NamedKey::ALL {
        assert_eq!(agent.keys(keys(&[key])), sent(1), "{}", key.as_str());
        // The gap of an Escape counts from its write, so the write comes first; then the
        // second of the rate passes.
        agent.rig.log();
        agent.rig.advance(1000);
    }

    let bytes = NamedKey::ALL.map(NamedKey::bytes).concat();
    assert_eq!(agent.rig.log().concat(), bytes);
}

#[test]
fn pos_the_key_after_an_escape_waits_40_ms() {
    let agent = Agent::idle();

    let answer = agent.later(keys(&[NamedKey::Escape, NamedKey::Left]));

    assert!(answer.recv_timeout(Duration::from_millis(100)).is_err());
    assert_eq!(agent.rig.log(), [b"\x1b".to_vec()]);
    agent.rig.advance(40);
    assert_eq!(answer.recv_timeout(WAIT).unwrap(), sent(2));
}

#[test]
fn pos_700_characters_are_one_write_and_701_are_two_and_then_the_key() {
    let agent = Agent::idle();
    assert_eq!(agent.keys(text(&"x".repeat(700))), sent(1));
    assert_eq!(agent.rig.log().len(), 1);

    let long = format!("{}k", "abcdefghij".repeat(70));
    let answer = agent.keys(KeysAsk {
        keys: vec![NamedKey::Enter],
        ..text(&long)
    });

    assert_eq!(answer, sent(3));
    let writes = agent.rig.log();
    assert_eq!(writes[1], long.as_bytes()[..700]);
    assert_eq!(writes[2..].concat(), b"k\r");
}

#[test]
fn pos_long_text_goes_out_in_two_chunks_300_ms_apart() {
    let agent = Agent::idle();
    let since = Instant::now();

    assert_eq!(agent.keys(text(&"a".repeat(1024))), sent(2));

    assert!(since.elapsed() >= Duration::from_millis(300));
    let lengths: Vec<usize> = agent.rig.log().iter().map(Vec::len).collect();
    assert_eq!(lengths, [700, 324]);
}

#[test]
fn pos_long_text_with_spaces_joins_to_itself_before_the_keys() {
    let agent = Agent::idle();
    let words: String = "alpha beta gamma delta ".repeat(60)[..1024].to_owned();

    let answer = agent.keys(KeysAsk {
        keys: vec![NamedKey::Enter, NamedKey::Up],
        ..text(&words)
    });

    assert_eq!(answer, sent(4));
    let log = agent.rig.log();
    assert_eq!(log.concat(), [words.as_bytes(), b"\r\x1b[A"].concat());
}

#[test]
fn pos_a_paste_is_one_write_between_its_marks_and_the_keys_follow() {
    let agent = Agent::idle();

    let answer = agent.keys(KeysAsk {
        keys: vec![NamedKey::Enter, NamedKey::Up],
        ..paste("line one\nline two\n\tindented")
    });

    assert_eq!(answer, sent(3));
    let bytes = b"\x1b[200~line one\nline two\n\tindented\x1b[201~\r\x1b[A";
    assert_eq!(agent.rig.log().concat(), bytes);
}

#[test]
fn pos_a_paste_of_16_kib_goes_out_whole() {
    let agent = Agent::idle();

    assert_eq!(agent.keys(paste(&"abc\n".repeat(4096))), sent(1));

    assert_eq!(agent.rig.log().concat().len(), 16384 + 12);
}

#[test]
fn pos_a_paste_of_one_line_without_paste_mode_is_the_text_alone() {
    let agent = Agent::with(Setup {
        paste_mode: false,
        ..Setup::default()
    });

    assert_eq!(agent.keys(paste("hello there")), sent(1));

    assert_eq!(agent.rig.log(), [b"hello there".to_vec()]);
}

#[test]
fn neg_a_paste_of_two_lines_without_paste_mode_is_refused() {
    let agent = Agent::with(Setup {
        paste_mode: false,
        ..Setup::default()
    });
    for two in ["a\nb", "a\n", "a\tb"] {
        let answer = agent.keys(KeysAsk {
            keys: vec![NamedKey::Enter],
            ..paste(two)
        });

        assert_eq!(refusal(answer), ("paste-mode".to_owned(), json!(0)));
    }
    assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn neg_the_21st_request_is_rate_limited_whatever_its_parts() {
    let agent = Agent::idle();
    let eight = [NamedKey::Up; 8];
    for _ in 0..20 {
        assert_eq!(agent.keys(keys(&eight)), sent(8));
    }

    let refused = refusal(agent.keys(keys(&eight)));

    assert_eq!(refused, ("rate_limited".to_owned(), json!(0)));
    // 160 keys of 3 bytes each.
    assert_eq!(agent.rig.log().concat().len(), 480);
    agent.rig.advance(1000);
    assert_eq!(agent.keys(keys(&eight)), sent(8));
}

#[test]
fn neg_a_request_that_was_refused_counts_too() {
    let agent = Agent::idle();
    agent.rig.prompt("Enable bypass permissions?");
    for _ in 0..20 {
        let answer = agent.keys(keys(&[NamedKey::Enter]));
        assert_eq!(refusal(answer).0, "bypass-prompt");
    }

    let answer = agent.keys(keys(&[NamedKey::Up]));

    assert_eq!(refusal(answer).0, "rate_limited");
    assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn neg_a_lock_that_stays_held_answers_busy_switching_after_5_s() {
    let agent = Agent::idle();
    let writer = agent.service.sessions.writer(&agent.id).unwrap();
    let held = writer.hold(Wait::No).unwrap();

    let answer = agent.later(keys(&[NamedKey::Up]));

    let (answer, moved) = wait::on_the_test_clock(&agent.rig, &answer);
    assert!(moved >= 5000, "{moved}");
    let refused = refusal(answer);
    assert_eq!(refused, ("busy-switching".to_owned(), json!(0)));
    drop(held);
    assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn neg_an_agent_that_does_not_run_gets_nothing() {
    let agent = Agent::idle();
    let unknown = AgentId::from_bytes([0x44; 8]);
    let answer = agent.service.keys(&unknown, keys(&[NamedKey::Up]));
    assert_eq!(answer.unwrap_err().code, ErrorCode::NotFound);

    agent.rig.terminal.end();

    let refused = refusal(agent.keys(keys(&[NamedKey::Up])));
    assert_eq!(refused.0, "ended");
}

/// The terminal ends right after the first chunk: nothing more goes out.
#[test]
fn neg_a_program_that_is_gone_stops_the_rest() {
    let agent = Agent::idle();
    let answer = agent.later(KeysAsk {
        keys: vec![NamedKey::Enter],
        ..text(&"a".repeat(1024))
    });
    let written = Instant::now();
    while read(&agent.rig.machine).log().is_empty() {
        assert!(written.elapsed() < WAIT, "no first chunk");
        thread::sleep(Duration::from_millis(5));
    }

    agent.rig.terminal.end();

    let refused = refusal(answer.recv_timeout(WAIT).unwrap());
    assert_eq!(refused, ("ended".to_owned(), json!(1)));
}

/// A write that the program refuses is found by the writer's thread: the next part answers it.
#[test]
fn neg_a_failed_write_stops_the_rest() {
    let closed = Some(TermIoError::Closed);
    let rig = Rig::build(Setup::default(), Vec::new(), Waits::default(), closed);
    let agent = Agent::over(rig);

    let answer = agent.keys(keys(&[NamedKey::Left, NamedKey::Enter]));

    let (reason, sent) = refusal(answer);
    assert_eq!((reason.as_str(), sent), ("ended", json!(1)));
}

#[test]
fn neg_a_prompt_that_opens_between_two_chunks_stops_the_second() {
    let act = Act::Scene(Scene::Prompt {
        question: "Enable bypass permissions?".to_owned(),
        options: vec!["Yes".to_owned(), "No".to_owned()],
    });
    let quirks = vec![Quirk::Then { nth: 1, act }];
    let rig = Rig::build(Setup::default(), quirks, Waits::default(), None);
    let agent = Agent::over(rig);
    let long = format!("{}1", "a".repeat(700));

    let answer = agent.keys(KeysAsk {
        keys: vec![NamedKey::CtrlU, NamedKey::Enter],
        ..text(&long)
    });

    assert_eq!(refusal(answer), ("bypass-prompt".to_owned(), json!(1)));
    assert_eq!(agent.rig.log(), ["a".repeat(700).into_bytes()]);
}

/// A chunk with a digit is read for itself, one without is the user's own.
#[test]
fn pos_two_chunks_with_digits_both_go_out_over_a_plain_screen() {
    let agent = Agent::with(Setup {
        mode: ModeLine::Plan,
        ..Setup::default()
    });
    let long = format!("1{}2", "a".repeat(700));

    assert_eq!(agent.keys(text(&long)), sent(2));

    assert_eq!(agent.rig.log().concat(), long.as_bytes());
}

#[test]
fn neg_debug_of_the_ask_shows_no_text() {
    let ask = KeysAsk {
        text: Some("canary-7319".to_owned()),
        paste: Some("canary-7319".to_owned()),
        keys: vec![NamedKey::Enter],
    };

    let shown = format!("{ask:?}");

    assert!(!shown.contains("canary"), "{shown}");
    assert!(!shown.contains("Enter"), "{shown}");
}
