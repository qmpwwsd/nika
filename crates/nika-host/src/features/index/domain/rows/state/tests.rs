use nika_kernel::proto::AgentStatus;
use nika_kernel::view::RowState;

use super::super::{Row, merge};
use super::START_DIALOG;
use crate::features::index::domain::facts::builders::{NOW, S1, id, live, owned, place, seen};
use crate::features::index::domain::facts::{Facts, Reported};
use crate::features::sessions::OwnedSession;
use crate::features::settings::Compaction;

fn only(facts: &Facts) -> Row {
    let mut rows = merge(facts, NOW, &Compaction::default(), None, &place);
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows.remove(0)
}

/// The agent `demo` at a dialog before its first hook.
fn at_a_dialog() -> OwnedSession {
    OwnedSession {
        needs_you: true,
        terminals: 0,
        ..owned(S1)
    }
}

/// A report called `other` with the session's id.
fn reported() -> Reported {
    Reported {
        name: "other".to_owned(),
        status: None,
        rc: None,
        has_file: false,
    }
}

#[test]
fn pos_a_start_dialog_is_attention_even_when_no_file_shows_the_session() {
    let mut facts = Facts {
        owned: vec![at_a_dialog()],
        ..Facts::default()
    };
    let unseen = only(&facts);
    // With files of Claude's the dialog still shows, and not the registry's word.
    let mut busy = live(S1);
    busy.status = Some("busy".to_owned());
    facts.live = vec![busy];
    facts.seen = vec![seen(S1)];
    let shown = only(&facts);

    for row in [unseen, shown] {
        assert_eq!(row.wire.state, RowState::Attention);
        assert_eq!(row.wire.attention.as_deref(), Some(START_DIALOG));
        assert!(row.live);
    }
    assert_eq!(START_DIALOG, "Claude asks a question in its terminal");
}

#[test]
fn neg_an_ended_agent_never_needs_you() {
    for status in [AgentStatus::Ended, AgentStatus::Failed] {
        let mut agent = at_a_dialog();
        agent.row.status = status;
        let facts = Facts {
            owned: vec![agent],
            ..Facts::default()
        };

        let row = only(&facts);

        assert_eq!(row.wire.state, RowState::Ended, "{status:?}");
        assert_eq!(row.wire.attention, None, "{status:?}");
    }
}

#[test]
fn neg_a_resumed_session_waits_for_the_registrys_word_and_not_for_a_start_dialog() {
    let mut agent = owned(S1);
    agent.row.status = AgentStatus::Ended;
    let mut resumed = live(S1);
    resumed.started_at = Some(NOW + 1);
    resumed.status = Some("permission".to_owned());
    let facts = Facts {
        owned: vec![agent],
        live: vec![resumed],
        ..Facts::default()
    };

    let row = only(&facts);

    assert_eq!(row.wire.state, RowState::Attention);
    assert_eq!(row.wire.attention.as_deref(), Some("permission"));
}

#[test]
fn pos_an_owned_row_has_the_agents_name_before_a_reports() {
    let facts = Facts {
        owned: vec![owned(S1)],
        reports: [(id(S1), reported())].into(),
        ..Facts::default()
    };

    assert_eq!(only(&facts).wire.name, "demo");
}

#[test]
fn pos_an_outside_row_still_has_its_reports_name() {
    let facts = Facts {
        live: vec![live(S1)],
        reports: [(id(S1), reported())].into(),
        ..Facts::default()
    };

    assert_eq!(only(&facts).wire.name, "other");
}
