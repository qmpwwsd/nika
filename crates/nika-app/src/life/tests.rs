use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use nika_kernel::error::ErrorCode;
use nika_kernel::proto::AgentRow;
use serde_json::{Value, from_str, from_value, json};
use tauri_plugin_dialog::MessageDialogResult;

use super::doubles::{FakeAsk, FakeClock, FakeHost, row, shop_name};
use super::*;
use crate::link::LinkState;

const FAILED: &str = "The agents could not be ended. nika stays open.";

fn rows(count: usize) -> Vec<AgentRow> {
    (1..=count)
        .map(
            |n| match from_value(row(&format!("agent-{n}"), "working")) {
                Ok(row) => row,
                Err(error) => unreachable!("a row: {error}"),
            },
        )
        .collect()
}

/// A live row with an id of its own.
fn live(n: u32) -> Value {
    let mut live = row(&format!("agent-{n}"), "working");
    live["id"] = json!(format!("{n:016x}"));
    live
}

fn end(host: &FakeHost, ask: &FakeAsk) -> Result<bool, ErrorBody> {
    quit_and_end(host, ask, &FakeClock::default())
}

/// What the next `status` calls of `host` answer.
fn statuses<const N: usize>(host: &FakeHost, next: [Option<Vec<Value>>; N]) {
    match host.statuses.lock() {
        Ok(mut statuses) => statuses.extend(next),
        Err(error) => unreachable!("the list: {error}"),
    }
}

fn titles(ask: &FakeAsk) -> Vec<String> {
    ask.asked().into_iter().map(|asked| asked.0).collect()
}

fn texts(ask: &FakeAsk) -> Vec<String> {
    ask.asked().into_iter().map(|asked| asked.1).collect()
}

fn ended(host: &FakeHost) -> bool {
    host.ops().contains(&"shutdown".to_owned())
}

#[test]
fn pos_the_question_names_ten_agents_and_counts_the_rest() {
    let (title, text) = end_question(&rows(14), &shop_name);
    assert_eq!(title, "End 14 agents and quit?");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 11);
    assert_eq!(lines[0], "web-shop / agent-1");
    assert_eq!(lines[9], "web-shop / agent-10");
    assert_eq!(lines[10], "and 4 more");

    let (title, text) = end_question(&rows(10), &shop_name);
    assert_eq!(title, "End 10 agents and quit?");
    assert_eq!(text.lines().count(), 10);
    assert_eq!(
        end_question(&rows(1), &shop_name).0,
        "End 1 agent and quit?"
    );
}

#[test]
fn pos_yes_ends_the_agents_after_one_question() {
    let host = FakeHost::online(vec![row("reviewer", "working"), row("done", "ended")]);
    let ask = FakeAsk::saying(true);
    assert_eq!(end(&host, &ask), Ok(true));
    let asked = ask.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, "End 1 agent and quit?");
    assert_eq!(asked[0].2, "End agents and quit");
    assert_eq!(
        host.args_of("shutdown"),
        Some(json!({ "end_agents": true }))
    );
}

#[test]
fn neg_an_agent_the_question_did_not_name_is_asked_about_again() {
    let host = FakeHost::online(vec![live(1), live(2)]);
    statuses(&host, [Some(vec![live(1)])]);
    let ask = FakeAsk::saying(true);
    assert_eq!(end(&host, &ask), Ok(true));
    assert_eq!(
        titles(&ask),
        ["End 1 agent and quit?", "End 2 agents and quit?"]
    );
    let ops = host.ops();
    assert_eq!(ops.iter().filter(|op| *op == "shutdown").count(), 1);
    assert_eq!(ops.last().map(String::as_str), Some("shutdown"));
}

#[test]
fn neg_one_agent_that_takes_the_place_of_another_is_asked_about_again() {
    let host = FakeHost::online(vec![live(2)]);
    statuses(&host, [Some(vec![live(1)])]);
    let ask = FakeAsk::saying(true);
    assert_eq!(end(&host, &ask), Ok(true));
    assert_eq!(ask.asked().len(), 2);
}

#[test]
fn pos_an_agent_that_ended_during_the_question_asks_nothing_new() {
    let host = FakeHost::online(vec![live(1)]);
    statuses(&host, [Some(vec![live(1), live(2)])]);
    let ask = FakeAsk::saying(true);
    assert_eq!(end(&host, &ask), Ok(true));
    assert_eq!(titles(&ask), ["End 2 agents and quit?"]);
    assert!(ended(&host));
}

#[test]
fn neg_a_status_that_fails_after_the_yes_ends_nothing() {
    let host = FakeHost::online(vec![live(1)]);
    statuses(&host, [Some(vec![live(1)]), None]);
    let ask = FakeAsk::saying(true);
    assert!(end(&host, &ask).is_err());
    assert!(!ended(&host));
    assert_eq!(ask.told(), [("nika".to_owned(), FAILED.to_owned())]);
}

#[test]
fn neg_cancel_ends_nothing() {
    let host = FakeHost::online(vec![row("reviewer", "waiting")]);
    let ask = FakeAsk::saying(false);
    assert_eq!(end(&host, &ask), Ok(false));
    assert!(!ended(&host));
    assert_eq!(ask.told().len(), 0);
}

#[test]
fn pos_no_agent_means_no_question() {
    for agents in [vec![], vec![row("done", "ended"), row("broke", "failed")]] {
        let host = FakeHost::online(agents);
        let ask = FakeAsk::saying(false);
        assert_eq!(end(&host, &ask), Ok(true));
        assert_eq!(ask.asked().len(), 0);
        assert!(!ended(&host));
    }
}

/// A `status` that fails, a `shutdown` that fails, and both again with a host of another major.
fn failing() -> [FakeHost; 3] {
    let mut status = FakeHost::online(vec![row("reviewer", "working")]);
    status.status_fails = true;
    let mut shutdown = FakeHost::online(vec![row("reviewer", "working")]);
    shutdown.shutdown_fails = true;
    let mismatch = FakeHost::in_state(LinkState::Mismatch { agents: 2 });
    [status, shutdown, mismatch]
}

#[test]
fn neg_a_failed_end_keeps_the_app() {
    for host in failing() {
        let ask = FakeAsk::saying(true);
        let clock = FakeClock::default();
        assert!(quit_and_end(&host, &ask, &clock).is_err());
        assert_eq!(ask.told(), [("nika".to_owned(), FAILED.to_owned())]);
        assert_eq!(clock.slept(), Duration::from_secs(2));
    }
}

#[test]
fn pos_a_host_that_is_gone_after_a_failed_call_lets_the_app_quit() {
    for mut host in failing() {
        host.gone_after = Some(3);
        let ask = FakeAsk::saying(true);
        let clock = FakeClock::default();
        assert_eq!(quit_and_end(&host, &ask, &clock), Ok(true));
        assert_eq!(ask.told().len(), 0);
        assert!(clock.slept() < Duration::from_secs(2));
    }
}

#[test]
fn pos_quit_and_end_with_no_host_quits() {
    let offline = LinkState::Offline {
        reason: "not-running",
    };
    let mut host = FakeHost::in_state(offline);
    host.gone_after = Some(0);
    let ask = FakeAsk::saying(false);
    assert_eq!(end(&host, &ask), Ok(true));
    assert_eq!((ask.asked().len(), host.ops().len()), (0, 0));
}

#[test]
fn neg_an_offline_link_with_a_host_left_does_not_quit() {
    let host = FakeHost::in_state(LinkState::Offline { reason: "closed" });
    let ask = FakeAsk::saying(true);
    assert!(end(&host, &ask).is_err());
    assert_eq!(ask.told(), [("nika".to_owned(), FAILED.to_owned())]);
}

/// A host of another major whose greetings find `greetings`.
fn old_host<const N: usize>(greetings: [Option<u32>; N]) -> FakeHost {
    let host = FakeHost::in_state(LinkState::Mismatch { agents: 1 });
    match host.greetings.lock() {
        Ok(mut next) => next.extend(greetings),
        Err(error) => unreachable!("the list: {error}"),
    }
    host
}

#[test]
fn pos_restart_names_the_count_the_host_gives_now() {
    let host = old_host([Some(6), Some(6)]);
    let ask = FakeAsk::saying(true);
    assert_eq!(restart(&host, &ask), Ok(()));
    assert_eq!(texts(&ask), ["This ends 6 agents."]);
    assert_eq!(host.restarts(), 1);
}

#[test]
fn neg_restart_asks_again_when_agents_were_added() {
    let host = old_host([Some(1), Some(2), Some(2)]);
    let ask = FakeAsk::saying(true);
    assert_eq!(restart(&host, &ask), Ok(()));
    assert_eq!(texts(&ask), ["This ends 1 agent.", "This ends 2 agents."]);
    assert_eq!(host.restarts(), 1);
}

#[test]
fn pos_restart_asks_once_when_agents_ended() {
    let host = old_host([Some(3), Some(1)]);
    let ask = FakeAsk::saying(true);
    assert_eq!(restart(&host, &ask), Ok(()));
    assert_eq!((ask.asked().len(), host.restarts()), (1, 1));
}

fn refused_restart(host: &FakeHost, ask: &FakeAsk) -> Option<ErrorCode> {
    restart(host, ask).err().map(|body| body.code)
}

#[test]
fn neg_restart_with_no_mismatch_any_more_is_a_conflict() {
    let (before, after) = (old_host([None]), old_host([Some(3), None]));
    for (host, questions) in [(before, 0), (after, 1)] {
        let ask = FakeAsk::saying(true);
        assert_eq!(refused_restart(&host, &ask), Some(ErrorCode::Conflict));
        assert_eq!((ask.asked().len(), host.restarts()), (questions, 0));
    }
}

#[test]
fn pos_only_the_yes_button_itself_is_a_yes() {
    let yes = "End agents and quit";
    let custom = |label: &str| MessageDialogResult::Custom(label.to_owned());
    assert!(answered_yes(&custom(yes), yes));
    let (safe, destructive, other) = buttons(yes);
    assert_eq!(destructive, yes);
    assert!(safe != yes && other != yes && safe != other);
    for result in [
        custom(&safe),
        custom(&other),
        MessageDialogResult::Yes,
        MessageDialogResult::Ok,
        MessageDialogResult::Cancel,
        MessageDialogResult::No,
    ] {
        assert!(!answered_yes(&result, yes), "{result:?}");
    }
}

#[test]
fn pos_the_first_button_keeps_things_as_they_are_and_the_last_is_cancel() {
    // macOS gives Return to the first button and Escape to the one named "Cancel".
    for (yes, keep) in [
        ("End agents and quit", "Keep nika open"),
        ("Restart and end agents", "Keep agents running"),
    ] {
        let (first, second, last) = buttons(yes);
        assert_eq!((first.as_str(), second.as_str()), (keep, yes));
        assert_eq!(last, "Cancel");
    }
}

#[test]
fn neg_a_percent_sign_is_no_format_on_linux() {
    let text = "100%sure / agent %n";
    assert_eq!(dialog_text(text, true), "100%%sure / agent %%n");
    assert_eq!(dialog_text(text, false), text);
}

#[test]
fn pos_closing_hides_and_with_no_tray_quits() {
    assert_eq!(on_close(true), OnClose::Hide);
    assert_eq!(on_close(false), OnClose::Quit);
    assert_eq!(close_step(false, false), CloseStep::Hide);
    assert_eq!(close_step(true, false), CloseStep::LeaveFullscreen);
    assert_eq!(FULLSCREEN_EXIT_WAIT.as_millis(), 1200);
}

#[test]
fn neg_a_second_close_while_a_hide_waits_does_nothing() {
    assert_eq!(close_step(false, true), CloseStep::Wait);
    assert_eq!(close_step(true, true), CloseStep::Wait);
}

#[test]
fn neg_a_window_shown_again_is_not_hidden_late() {
    assert!(hide_due(Some(3), 3));
    assert!(!hide_due(None, 3));
    assert!(!hide_due(Some(4), 3));
}

#[test]
fn pos_folders_are_written_with_a_tilde() {
    let home = std::env::temp_dir().join("home-of-test");
    let inside = home.join("config").join("nika");
    let shown = home_short(&inside, &home);
    assert!(shown.starts_with('~') && shown.ends_with("nika"), "{shown}");
    let beside = std::env::temp_dir().join("home-of-test-else");
    assert_eq!(home_short(&beside, &home), beside.to_string_lossy());
    assert_eq!(home_short(Path::new("relative"), Path::new("")), "relative");
}

#[test]
fn neg_the_login_entry_is_not_the_one_of_0x() {
    assert_eq!(LOGIN_ENTRY, "nika-next");
    let config = include_str!("../../../../app/src-tauri/tauri.conf.json");
    let config: Value = match from_str(config) {
        Ok(config) => config,
        Err(error) => unreachable!("the config of 0.x is JSON: {error}"),
    };
    // The autostart plugin names the entry of 0.x after the product.
    assert_eq!(config["productName"], "nika");
    assert_ne!(config["productName"], LOGIN_ENTRY);
}

#[test]
fn pos_only_the_hidden_flag_hides_the_first_window() {
    let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
    assert!(hidden_launch(args(&["--hidden"])));
    assert!(hidden_launch(args(&["--x", "--hidden"])));
    for other in [&[][..], &["--hidden=1"], &["hidden"], &["--Hidden"]] {
        assert!(!hidden_launch(args(other)), "{other:?}");
    }
    assert!(stays_hidden(true, true));
    // With no tray nothing could bring the window back.
    assert!(!stays_hidden(true, false));
    assert!(!stays_hidden(false, true));
}

#[test]
fn pos_the_login_entry_starts_the_app_hidden() {
    // No test builds the plugin, so its source is read.
    let system = include_str!("system.rs");
    assert!(system.contains(".arg(HIDDEN_FLAG)"));
    assert_eq!(HIDDEN_FLAG, "--hidden");
}
