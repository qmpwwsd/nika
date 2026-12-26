//! What `session.input` types of what a person types live: the pieces, the limits and the guard.
//! The agent is the one of the `session.keys` tests.

use std::sync::mpsc;
use std::thread;

use fake_claude::machine::{Act, ModeLine, Quirk, Scene, Setup};
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::AgentId;
use serde_json::{Value, json};

use crate::features::control::app::keys::KeysAsk;
use crate::features::control::app::keys::tests::{Agent, refusal, wait};
use crate::features::sessions::{NamedKey, Rig, TerminalSink, Wait, Waits};

mod limits;

const BYPASS: &str = "Enable bypass permissions?";

fn input(agent: &Agent, data: &str) -> Result<Value, ErrorBody> {
    agent.service.input(&agent.id, data)
}

/// The answer of a request whose `n` writes all went out.
#[expect(clippy::unnecessary_wraps, reason = "compared with the op's answer")]
fn sent(n: usize, dropped: usize) -> Result<Value, ErrorBody> {
    Ok(json!({"sent": n, "dropped": dropped}))
}

fn refused(reason: &str, sent: usize) -> (String, Value) {
    (reason.to_owned(), json!(sent))
}

/// The request is refused for `reason` with nothing sent.
fn refused_outright(agent: &Agent, data: &str, reason: &str) {
    let answer = input(agent, data);
    assert_eq!(refusal(answer), refused(reason, 0), "{data:?}");
    assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new(), "{data:?}");
}

fn screen(above: &[&str], footer: &[&str]) -> Setup {
    let owned = |rows: &[&str]| rows.iter().map(|&row| row.to_owned()).collect();
    Setup {
        scene: Scene::Rows {
            above: owned(above),
            footer: owned(footer),
        },
        ..Setup::default()
    }
}

fn prompted() -> Agent {
    let agent = Agent::idle();
    agent.rig.prompt(BYPASS);
    agent
}

#[test]
fn pos_typed_letters_arrows_and_enter_reach_the_program() {
    let agent = Agent::idle();

    for data in ["a", "\x1b[A", "\r"] {
        assert_eq!(input(&agent, data), sent(1, 0), "{data:?}");
    }

    assert_eq!(agent.rig.log().concat(), b"a\x1b[A\r");
}

#[test]
fn pos_the_pieces_of_one_request_go_out_in_order() {
    let agent = Agent::idle();

    let answer = input(&agent, "ab\x1b[D\x7f\x1b[200~c\x1b[201~d\t");

    assert_eq!(answer, sent(6, 0));
    let bytes = b"ab\x1b[D\x7f\x1b[200~c\x1b[201~d\t";
    assert_eq!(agent.rig.log().concat(), bytes);
}

#[test]
fn pos_a_lone_escape_is_sent_as_escape() {
    let agent = Agent::idle();

    assert_eq!(input(&agent, "\x1b"), sent(1, 0));

    assert_eq!(agent.rig.log(), [b"\x1b".to_vec()]);
}

#[test]
fn pos_a_bracketed_paste_reaches_the_program_whole() {
    let agent = Agent::idle();

    let answer = input(&agent, "\x1b[200~a\r\nb\x1b[201~");

    assert_eq!(answer, sent(1, 0));
    assert_eq!(agent.rig.log().concat(), b"\x1b[200~a\nb\x1b[201~");
}

/// The most that fits: 16 KiB of paste and its two marks.
#[test]
fn pos_the_longest_data_is_taken() {
    let agent = Agent::idle();
    let data = format!("\x1b[200~{}\x1b[201~", "abc\n".repeat(4096));
    assert_eq!(data.len(), 16 * 1024 + 12);

    assert_eq!(input(&agent, &data), sent(1, 0));

    assert_eq!(agent.rig.log().concat(), data.as_bytes());
}

#[test]
fn pos_a_one_line_paste_without_paste_mode_is_the_text_alone() {
    let agent = Agent::with(Setup {
        paste_mode: false,
        ..Setup::default()
    });

    assert_eq!(input(&agent, "\x1b[200~hello\x1b[201~"), sent(1, 0));

    assert_eq!(agent.rig.log(), [b"hello".to_vec()]);
}

#[test]
fn neg_a_paste_of_two_lines_without_paste_mode_is_refused() {
    let agent = Agent::with(Setup {
        paste_mode: false,
        ..Setup::default()
    });

    refused_outright(&agent, "\x1b[200~a\nb\x1b[201~", "paste-mode");
}

/// The screen refuses the paste, so what stands before it is already typed.
#[test]
fn neg_a_paste_refused_without_paste_mode_leaves_the_text_before_it() {
    let agent = Agent::with(Setup {
        paste_mode: false,
        ..Setup::default()
    });

    let answer = input(&agent, "ab\x1b[200~c\nd\x1b[201~");

    assert_eq!(refusal(answer), refused("paste-mode", 1));
    assert_eq!(agent.rig.log(), [b"ab".to_vec()]);
}

#[test]
fn neg_text_with_a_line_break_is_refused_as_a_paste() {
    let agent = Agent::idle();

    // Also with whole pieces before the break: none of them goes out.
    for data in [
        "rm x\r",
        "a\x1b[Ab\n",
        "\x1b\r",
        "\r\r",
        "x\x1b[200~y\x1b[201~\r",
    ] {
        refused_outright(&agent, data, "paste-mode");
    }
}

#[test]
fn neg_mouse_and_focus_reports_are_dropped_and_counted() {
    let agent = Agent::idle();

    assert_eq!(input(&agent, "\x1b[I"), sent(0, 3));
    assert_eq!(input(&agent, "\x1b[<0;1;1M"), sent(0, 9));

    assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn neg_only_dropped_content_still_counts_as_a_request() {
    let agent = Agent::idle();
    for _ in 0..20 {
        assert_eq!(input(&agent, "\x1b[I"), sent(0, 3));
    }

    assert_eq!(refusal(input(&agent, "a")), refused("rate_limited", 0));
}

#[test]
fn neg_enter_a_digit_and_a_paste_at_a_bypass_prompt_are_refused() {
    let agent = prompted();

    for data in ["\r", "1", "git log -3", "\x1b[200~a\x1b[201~"] {
        refused_outright(&agent, data, "bypass-prompt");
    }
}

#[test]
fn neg_shift_tab_at_a_bypass_prompt_is_refused() {
    let agent = prompted();

    refused_outright(&agent, "\x1b[Z", "bypass-prompt");
}

#[test]
fn neg_a_refused_piece_stops_the_ones_after_it() {
    let agent = prompted();

    let answer = input(&agent, "x\x1b[A\x1b[Zy");

    assert_eq!(refusal(answer), refused("bypass-prompt", 2));
    assert_eq!(agent.rig.log().concat(), b"x\x1b[A");
}

/// The page's passthrough at a bypass prompt: what answers nothing still goes.
#[test]
fn pos_letters_arrows_and_escape_pass_at_a_bypass_prompt() {
    for data in ["abc", "\x1b", "\x1b[B\x1b[A", "\x15\t"] {
        let agent = prompted();

        assert!(input(&agent, data).is_ok(), "{data:?}");
        assert_eq!(agent.rig.log().concat(), data.as_bytes(), "{data:?}");
    }
}

/// The page's passthrough elsewhere: digits and letters go to a prompt, a confirm dialog, a
/// survey and a screen with a footer nika cannot read.
#[test]
fn pos_digits_letters_and_keys_go_to_a_prompt_a_dialog_a_survey_and_an_unclear_screen() {
    let survey = [
        "\u{25cf} How is Claude doing this session? (optional)",
        "  1: Bad    2: Fine    3: Good    0: Dismiss",
    ];
    let confirm = [
        "Trust the files in this folder?",
        " Enter to confirm \u{b7} Esc to cancel",
    ];
    let prompt = Agent::idle();
    prompt.rig.prompt("Do you want to proceed?");
    let agents = [
        prompt,
        Agent::with(screen(
            &survey,
            &["  \u{23f5}\u{23f5} plan mode on (shift+tab to cycle)"],
        )),
        Agent::with(screen(&[], &confirm)),
        Agent::with(screen(&[], &["something new"])),
    ];
    for (at, agent) in agents.iter().enumerate() {
        for data in ["2", "abc", "\x1b", "\x1b[B\x1b[A"] {
            assert!(input(agent, data).is_ok(), "screen {at}, {data:?}");
            // The gap after an Escape counts from its write, on the test clock.
            agent.rig.log();
            agent.rig.advance(40);
        }
        assert_eq!(agent.rig.log().concat(), b"2abc\x1b\x1b[B\x1b[A", "{at}");
    }
}

#[test]
fn neg_enter_at_a_confirm_that_mentions_bypass_is_refused() {
    let footer = [
        "Allow bypass permissions for this folder?",
        " Enter to confirm \u{b7} Esc to cancel",
    ];
    let agent = Agent::with(screen(&[], &footer));

    refused_outright(&agent, "\r", "screen-unclear");
}

#[test]
fn neg_a_refused_line_break_counts() {
    let agent = Agent::idle();
    for _ in 0..20 {
        assert_eq!(refusal(input(&agent, "a\r")), refused("paste-mode", 0));
    }

    assert_eq!(refusal(input(&agent, "a")), refused("rate_limited", 0));
}

#[test]
fn neg_the_21st_input_in_a_second_is_rate_limited_together_with_keys() {
    let agent = Agent::idle();
    for _ in 0..10 {
        let ask = KeysAsk {
            keys: vec![NamedKey::Up],
            ..KeysAsk::default()
        };
        assert!(agent.keys(ask).is_ok());
    }
    for _ in 0..10 {
        // Four pieces, one request.
        assert_eq!(input(&agent, "a\x1b[Ab\x1b[B"), sent(4, 0));
    }

    assert_eq!(refusal(input(&agent, "a")), refused("rate_limited", 0));
    agent.rig.advance(1000);
    assert_eq!(input(&agent, "a"), sent(1, 0));
}

#[test]
fn neg_a_lock_that_stays_held_answers_busy_switching_after_5_s() {
    let agent = Agent::idle();
    let writer = agent.service.sessions.writer(&agent.id).unwrap();
    let held = writer.hold(Wait::No).unwrap();
    let (service, id) = (agent.service.clone(), agent.id.clone());
    let (done, answer) = mpsc::channel();
    thread::spawn(move || done.send(service.input(&id, "a")));

    let (answer, moved) = wait::on_the_test_clock(&agent.rig, &answer);

    assert!(moved >= 5000, "{moved}");
    assert_eq!(refusal(answer), refused("busy-switching", 0));
    drop(held);
    assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn neg_an_agent_that_does_not_run_gets_nothing() {
    let agent = Agent::idle();
    let unknown = AgentId::from_bytes([0x44; 8]);
    let answer = agent.service.input(&unknown, "a");
    assert_eq!(answer.unwrap_err().code, ErrorCode::NotFound);

    agent.rig.terminal.end();

    for data in ["a", "\x1b[I"] {
        assert_eq!(refusal(input(&agent, data)).0, "ended", "{data:?}");
    }
}

/// A prompt opens after the first chunk of a long text: the second, which could answer it, is
/// looked at again and stays.
#[test]
fn neg_a_prompt_that_opens_between_two_chunks_stops_the_second() {
    let agent = Agent::over(prompting_after_the_first_write());

    let answer = input(&agent, &format!("{}1", "a".repeat(700)));

    assert_eq!(refusal(answer), refused("bypass-prompt", 1));
    assert_eq!(agent.rig.log(), ["a".repeat(700).into_bytes()]);
}

/// The same with no digit: it is the person's own typing and both chunks go.
#[test]
fn pos_long_text_goes_out_in_both_chunks_whatever_appears_between() {
    let agent = Agent::over(prompting_after_the_first_write());
    let long = "x".repeat(800);

    assert_eq!(input(&agent, &long), sent(2, 0));

    let writes = agent.rig.log();
    assert_eq!(writes.concat(), long.as_bytes());
    assert_eq!(writes[0].len(), 700);
}

fn prompting_after_the_first_write() -> Rig {
    let act = Act::Scene(Scene::Prompt {
        question: BYPASS.to_owned(),
        options: vec!["Yes".to_owned(), "No".to_owned()],
    });
    let quirks = vec![Quirk::Then { nth: 1, act }];
    Rig::build(Setup::default(), quirks, Waits::default(), None)
}

#[test]
fn pos_a_session_in_bypass_mode_with_no_prompt_takes_enter() {
    let agent = Agent::with(Setup {
        mode: ModeLine::Bypass,
        ..Setup::default()
    });

    assert_eq!(input(&agent, "\r"), sent(1, 0));
    assert_eq!(input(&agent, "\x1b[Z"), sent(1, 0));
}
