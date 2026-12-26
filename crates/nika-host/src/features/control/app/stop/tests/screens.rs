//! Which screens a Stop sends its Escape to: the cases of the stop route of 0.x.

use std::sync::Arc;

use fake_claude::machine::ModeLine;
use nika_kernel::ids::AgentId;

use super::*;
use crate::features::control::app::{Activity, ControlService};
use crate::features::sessions::{Ask, FakeScreen, Reading, Sessions, Terminal};
use crate::shared::clock::{Clock, FakeClock};
use crate::shared::events::EventBus;

const SPINNER: &str = "\u{273b} Kneading\u{2026} (3s \u{b7} \u{2193} 12 tokens)";
const LIST: [&str; 3] = [
    "",
    "  \u{23fa} main",
    "  \u{25ef} Explore  scan the repo  5s",
];

/// Puts `rows` below the row of a running turn on the screen, as output of the program.
fn show(agent: &Agent, rows: &[&str]) {
    let all = [&[SPINNER], rows].concat();
    let drawn = format!("\x1b[2J\x1b[H{}", all.join("\r\n"));
    agent.rig.terminal.feed(drawn.as_bytes());
    // A reading that a client may see is there before the Stop.
    agent.rig.terminal.fresh().unwrap();
}

/// Stop is refused for `why` at `rows`, which read as `premise` says, and nothing goes out.
fn refused_at(name: &str, rows: &[&str], premise: impl Fn(&Reading) -> bool, why: &str) {
    let agent = Agent::with(busy());
    show(&agent, rows);
    let reading = agent.rig.terminal.last().unwrap();
    assert!(premise(&reading), "{name}: {reading:?}");

    assert_eq!(reason(stop(&agent)), why, "{name}");

    assert_eq!(log(&agent), b"", "{name}");
}

fn rule() -> String {
    "\u{2500}".repeat(120)
}

fn is_dialog(reading: &Reading) -> bool {
    matches!(reading.ask, Some(Ask::Dialog { .. }))
}

fn is_unread(reading: &Reading) -> bool {
    matches!(reading.ask, Some(Ask::Unread { .. }))
}

/// A question step with `footer` as its last row.
fn question<'a>(rule: &'a str, footer: &'a str) -> Vec<&'a str> {
    vec![
        rule,
        "\x1b[7m \u{2610} Project \x1b[0m",
        "",
        "Which project should I open?",
        "",
        "\u{276f} 1. acme-api",
        "  2. web-shop",
        "  3. \x1b[2mType something.\x1b[0m",
        rule,
        "  4. Chat about this",
        "",
        footer,
    ]
}

const SELECT: &str = "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel";

#[test]
fn neg_a_prompt_gets_nothing_whether_a_turn_runs_or_not() {
    for turn in [true, false] {
        let agent = Agent::with(Setup {
            busy: turn,
            ..Setup::default()
        });
        agent.rig.prompt("Do you want to proceed?");

        assert_eq!(reason(stop(&agent)), "prompt-open", "{turn}");
        assert_eq!(log(&agent), b"", "{turn}");
    }
}

#[test]
fn neg_a_question_gets_nothing_also_with_a_list_of_subagents() {
    let rule = rule();
    let plain = question(&rule, SELECT);
    refused_at("a question", &plain, is_dialog, "prompt-open");

    let listed = [&plain[..], &LIST[..]].concat();
    refused_at("with subagents", &listed, is_dialog, "prompt-open");
}

#[test]
fn neg_a_dialog_that_nika_cannot_read_gets_nothing() {
    let rule = rule();
    let title = format!("  {}", "\u{2500}".repeat(116));
    let exit = [
        "Done planning.",
        "",
        &title,
        "   Exit plan mode?",
        "",
        "    Claude wants to exit plan mode",
        "",
        "    \u{276f} 1. Yes, and switch to default (ask each time) for this session",
        "      2. No",
    ];
    let nudge = [
        &rule,
        "  Teach auto mode about your environment?",
        "",
        "  Auto mode works better when it knows your environment.",
        "",
        "  \u{276f} 1. Yes",
        "    2. Not now",
        "    3. Don't show again",
        "",
        "  Enter to confirm \u{b7} Esc to cancel",
        &rule,
        "\u{276f}",
        &rule,
        "  -- INSERT -- \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)",
    ];
    let cut = [
        "  3. Type something.",
        &rule,
        "  4. Chat about this",
        "",
        SELECT,
    ];
    for (name, rows) in [
        ("the exit question", &exit[..]),
        ("the nudge", &nudge),
        ("a question cut off", &cut),
    ] {
        refused_at(name, rows, is_unread, "screen-unclear");
    }
}

#[test]
fn neg_claudes_own_confirm_question_gets_nothing() {
    let rule = rule();
    let rows = [
        rule.as_str(),
        "  Allow external CLAUDE.md file imports?",
        "  External imports:",
        "    /work/shared/rules/one.md",
        "  \u{276f} No, disable external imports",
        "    Yes, allow external imports",
        "  enter to confirm \u{b7} esc to disable",
    ];
    let confirms = |r: &Reading| r.ask == Some(Ask::Confirm);
    refused_at("imports", &rows, confirms, "screen-unclear");
}

#[test]
fn neg_the_view_of_a_subagent_or_the_shells_pill_gets_nothing() {
    let rule = rule();
    let title = format!("{} tidy the notes \u{2500}", "\u{2500}".repeat(20));
    let list = |pointer: &str| format!("{pointer}\u{23fa} demo-type  tidy the notes  12s");
    let (plain, marked) = (list("  "), list("\u{276f} "));
    let screens = [
        (
            "the input",
            "  \u{23f8} manual mode on \u{b7} esc to stop",
            &plain,
        ),
        ("the list", "  \u{2191}/\u{2193} to select", &marked),
        (
            "the pill",
            "  \u{23f8} manual mode on \u{b7} 1 shell \u{b7} enter to view tasks",
            &plain,
        ),
    ];
    for (name, footer, agent) in screens {
        let rows = [
            &title,
            "\u{276f}\u{a0}\x1b[2mMessage @demo-type\u{2026}\x1b[0m",
            &rule,
            footer,
            "",
            "  \u{25ef} main",
            agent,
        ];
        let no_box = |r: &Reading| r.ask.is_none() && r.input.is_none();
        refused_at(name, &rows, no_box, "screen-unclear");
    }
}

#[test]
fn pos_a_turn_in_every_mode_gets_its_escape() {
    for mode in [
        ModeLine::Manual,
        ModeLine::AcceptEdits,
        ModeLine::Plan,
        ModeLine::Auto,
        ModeLine::Bypass,
    ] {
        let agent = Agent::with(Setup { mode, ..busy() });
        assert_eq!(stop(&agent), stopped(1), "{mode:?}");
        assert_eq!(log(&agent), ESC, "{mode:?}");
    }
}

/// A screen with `mode` and the list of subagents below the box.
fn listed(mode: &str, setup: Setup) -> Agent {
    let footer = [&[mode], &LIST[..]].concat();
    Agent::with(Setup {
        scene: Scene::Rows {
            above: Vec::new(),
            footer: footer.into_iter().map(str::to_owned).collect(),
        },
        ..setup
    })
}

#[test]
fn pos_a_turn_with_subagents_gets_its_escape() {
    let mode = "  \u{23f8} plan mode on \u{b7} esc to interrupt \u{b7} \u{2193} to manage";
    let agent = listed(mode, busy());

    assert_eq!(stop(&agent), stopped(1));

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_only_a_background_shell_or_a_subagent_is_no_turn() {
    let shell = "  \u{23f8} manual mode on \u{b7} 1 shell \u{b7} \u{2193} to manage";
    let agent = listed(shell, Setup::default());

    assert_eq!(reason(stop(&agent)), "not-busy");

    assert_eq!(log(&agent), b"");
}

#[test]
fn neg_an_agent_that_ends_before_the_second_escape_gets_none() {
    let agent = Agent::with(insert());
    let terminal = Arc::clone(&agent.rig.terminal);
    agent.rig.after_readings(&writer(&agent), move |n| {
        if n == 2 {
            terminal.end();
        }
        None
    });

    assert_eq!(reason_after_one(stop(&agent)), "ended");

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_lost_screen_is_unavailable() {
    let id = AgentId::from_bytes([0x55; 8]);
    let screen = Box::new(FakeScreen::default().panic_on(b"boom"));
    let terminal = Terminal::start(&id, screen, Waits::default()).unwrap();
    let sessions = Arc::new(Sessions::new());
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new());
    sessions.add_terminal(id.clone(), Arc::clone(&terminal), Arc::clone(&clock));
    let service = ControlService::new(sessions, Activity::new(EventBus::new(), clock));
    terminal.feed(b"boom");
    let since = Instant::now();
    while terminal.fresh().is_ok() {
        assert!(since.elapsed() < WAIT, "the screen was not lost");
        thread::sleep(Duration::from_millis(5));
    }

    assert_eq!(reason(service.stop(&id)), "unavailable");
    terminal.end();
}
