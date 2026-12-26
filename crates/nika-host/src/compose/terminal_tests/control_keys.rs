//! `session.keys` on the wire: who may, and that nothing typed is kept in a log or an error.

use std::fs;

use nika_kernel::error::ErrorCode;
use nika_kernel::ops::OpName;
use serde_json::json;

use super::{Agents, WAIT, wait_for};
use crate::compose::index_tests::Wire;

#[test]
fn pos_the_app_types_into_an_agent_and_no_log_holds_the_text() {
    let mut agents = Agents::start();
    let (id, terminal) = agents.spawn("fake tui now");
    let drawn = wait_for(WAIT, || terminal.fresh().is_ok_and(|r| r.paste_mode));
    assert!(drawn, "the input box did not show");
    // The host's one app connection, which started the agent.
    let app: &mut Wire = agents.app.as_mut().unwrap();

    for args in [
        json!({"agent": id.as_str(), "text": "canary-7319"}),
        json!({"agent": id.as_str(), "paste": "canary-7319", "keys": ["Enter"]}),
    ] {
        assert!(app.answer(OpName::SessionKeys, args).is_ok());
    }
    // Refused ones, whose error holds none of the text either.
    for args in [
        json!({"agent": id.as_str(), "text": "canary-7319\u{1b}"}),
        json!({"agent": id.as_str(), "text": "canary-7319", "paste": "canary-7319"}),
        json!({"agent": "0000000000000000", "text": "canary-7319"}),
    ] {
        let error = app.answer(OpName::SessionKeys, args).expect_err("refused");
        assert!(!format!("{error:?}").contains("canary"), "{:?}", error.code);
    }

    let state = agents.host().temp.path().join("s");
    let text = fs::read_to_string(state.join("logs").join("host.log")).unwrap();
    assert!(!text.contains("canary"), "the log holds it");
}

#[test]
fn neg_the_command_line_may_not_type() {
    let mut clients = vec![crate::compose::index_tests::app_facts()];
    clients.push(crate::compose::index_tests::user_facts());
    let mut agents = Agents::start_as(clients);
    let (id, _) = agents.spawn("fake tui now");
    let mut user = Wire::open(
        &agents.host().endpoint,
        nika_kernel::proto::ClientKind::Cli,
        false,
    );

    let args = json!({"agent": id.as_str(), "keys": ["Enter"]});

    let answer = user.call(OpName::SessionKeys, args);
    assert_eq!(answer, Err(ErrorCode::Forbidden));
}
