//! Over 400 lines: all the cases of `merge`, which share their fixtures.

use nika_kernel::ids::{AgentName, ModelId, SubagentId};
use nika_kernel::proto::AgentStatus;
use nika_kernel::view::{CompactionState, RowState, SubagentRow, SubagentState, TurnView};

use super::*;
use crate::features::index::domain::facts::builders::{
    NOW, S1, S2, S3, id, live, owned, place, seen,
};
use crate::features::index::domain::facts::{Facts, Reported, SeenContext, Sub};
use crate::features::settings::{CompactWindow, Compaction};

const DAYS_7: u64 = 7 * 86_400_000;
const HOME: &str = "/h/me";

fn setting(enabled: bool, pct: u8, window: CompactWindow) -> Compaction {
    Compaction {
        enabled,
        pct,
        window,
    }
}

fn rows(facts: &Facts) -> Vec<Row> {
    merge(facts, NOW, &Compaction::default(), Some(HOME), &place)
}

fn only(facts: &Facts) -> Row {
    let mut all = rows(facts);
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

#[test]
fn pos_an_owned_agent_is_one_row_with_its_registry_and_transcript() {
    let mut running = live(S1);
    running.status = Some("busy".to_owned());
    let mut agent = owned(S1);
    agent.row.status = AgentStatus::Waiting;
    let facts = Facts {
        live: vec![running],
        seen: vec![seen(S1)],
        owned: vec![agent],
        ..Facts::default()
    };

    let row = only(&facts);

    assert_eq!(row.wire.state, RowState::Waiting);
    assert_eq!(row.wire.agent.as_ref().unwrap().name.as_str(), "demo");
    assert_eq!(row.project.as_ref().unwrap().as_str(), "2222222222222222");
    assert!(row.live);
}

#[test]
fn pos_the_status_of_an_owned_agent_gives_its_state() {
    for (status, state, live) in [
        (AgentStatus::Working, RowState::Working, true),
        (AgentStatus::Waiting, RowState::Waiting, true),
        (AgentStatus::Ended, RowState::Ended, false),
        (AgentStatus::Failed, RowState::Ended, false),
    ] {
        let mut agent = owned(S1);
        agent.row.status = status;
        let facts = Facts {
            seen: vec![seen(S1)],
            owned: vec![agent],
            ..Facts::default()
        };

        let row = only(&facts);

        assert_eq!((row.wire.state, row.live), (state, live), "{status:?}");
    }
}

#[test]
fn pos_an_agent_without_files_yet_is_unseen() {
    let facts = Facts {
        owned: vec![owned(S1)],
        ..Facts::default()
    };

    let row = only(&facts);

    assert_eq!(row.wire.state, RowState::Unseen);
    assert!(row.live);
}

#[test]
fn neg_an_ended_agent_without_files_is_ended() {
    let mut agent = owned(S1);
    agent.row.status = AgentStatus::Failed;
    let facts = Facts {
        owned: vec![agent],
        ..Facts::default()
    };

    assert_eq!(only(&facts).wire.state, RowState::Ended);
}

#[test]
fn pos_an_outside_live_session_has_no_agent() {
    for (status, state) in [
        ("busy", RowState::Working),
        ("shell", RowState::Working),
        ("idle", RowState::Waiting),
    ] {
        let mut running = live(S1);
        running.status = Some(status.to_owned());
        let facts = Facts {
            live: vec![running],
            ..Facts::default()
        };

        let row = only(&facts);

        assert_eq!(row.wire.state, state, "{status}");
        assert_eq!(row.wire.attention, None);
        assert!(row.wire.agent.is_none() && row.project.is_none());
        assert!(row.live);
    }
}

#[test]
fn pos_any_other_status_is_attention_with_its_word() {
    for (status, word) in [
        (
            Some("waiting-for-permission".to_owned()),
            Some("waiting-for-permission".to_owned()),
        ),
        (None, None),
        (Some("a".repeat(300)), Some("a".repeat(80))),
    ] {
        let mut running = live(S1);
        running.status = status;
        let facts = Facts {
            live: vec![running],
            ..Facts::default()
        };

        let row = only(&facts);

        assert_eq!(row.wire.state, RowState::Attention);
        assert_eq!(row.wire.attention, word);
    }
}

#[test]
fn pos_a_recent_transcript_without_a_process_is_ended() {
    let mut old = seen(S1);
    old.mtime_ms = NOW - DAYS_7 + 1;
    let facts = Facts {
        seen: vec![old],
        ..Facts::default()
    };

    let row = only(&facts);

    assert_eq!(row.wire.state, RowState::Ended);
    assert!(!row.live);
}

#[test]
fn pos_the_newest_time_of_a_transcript_decides_the_window() {
    let mut told = seen(S1);
    told.mtime_ms = 0;
    told.facts.last_at = Some(NOW - 1);
    let facts = Facts {
        seen: vec![told],
        ..Facts::default()
    };

    assert_eq!(only(&facts).wire.last_activity, Some(NOW - 1));
}

#[test]
fn neg_old_or_empty_transcripts_are_not_listed() {
    let mut old = seen(S1);
    old.mtime_ms = NOW - DAYS_7 - 1;
    let mut empty = seen(S2);
    empty.facts.has_conversation = false;
    let facts = Facts {
        seen: vec![old, empty],
        ..Facts::default()
    };

    assert!(rows(&facts).is_empty());
}

#[test]
fn pos_a_live_session_is_listed_whatever_its_transcript() {
    let mut old = seen(S1);
    old.mtime_ms = 0;
    old.facts.has_conversation = false;
    let facts = Facts {
        live: vec![live(S1)],
        seen: vec![old],
        ..Facts::default()
    };

    assert_eq!(only(&facts).wire.state, RowState::Waiting);
}

/// S1 with a report, an owned agent, a user-named registry entry and a title.
fn all_names() -> Facts {
    let mut running = live(S1);
    running.name = Some("mine".to_owned());
    running.name_by_user = true;
    let mut told = seen(S1);
    told.facts.ai_title = Some("A title".to_owned());
    let report = Reported {
        name: "rep".to_owned(),
        status: None,
        rc: None,
        has_file: false,
    };
    Facts {
        live: vec![running],
        seen: vec![told],
        owned: vec![owned(S1)],
        reports: [(id(S1), report)].into(),
        ..Facts::default()
    }
}

#[test]
fn pos_names_come_in_the_fixed_order() {
    let mut facts = all_names();
    assert_eq!(only(&facts).wire.name, "demo");
    facts.owned.clear();
    assert_eq!(only(&facts).wire.name, "rep");
    facts.reports.clear();
    assert_eq!(only(&facts).wire.name, "mine");
    facts.live[0].name_by_user = false;
    facts.live[0].name = Some("auto".to_owned());
    assert_eq!(only(&facts).wire.name, "A title");
    facts.seen[0].facts.ai_title = None;
    assert_eq!(only(&facts).wire.name, "auto");
    facts.live[0].name = None;
    assert_eq!(only(&facts).wire.name, "11111111");
}

#[test]
fn pos_a_name_is_cut_at_128_and_a_custom_title_wins() {
    let mut told = seen(S1);
    told.facts.ai_title = Some("ai".to_owned());
    told.facts.custom_title = Some("c".repeat(400));
    let facts = Facts {
        seen: vec![told],
        ..Facts::default()
    };

    let row = only(&facts);

    assert_eq!(row.wire.title, Some("c".repeat(300)));
    assert_eq!(row.wire.name, "c".repeat(128));
}

#[test]
fn neg_a_blank_custom_title_leaves_the_ai_title() {
    let mut told = seen(S1);
    told.facts.ai_title = Some("ai".to_owned());
    told.facts.custom_title = Some(" \u{202e} ".to_owned());
    let facts = Facts {
        seen: vec![told],
        ..Facts::default()
    };

    assert_eq!(only(&facts).wire.title.as_deref(), Some("ai"));
}

#[test]
fn pos_of_two_entries_of_one_session_the_newer_wins_in_any_order() {
    let entry = |name: &str, updated_at| {
        let mut running = live(S1);
        running.name = Some(name.to_owned());
        running.updated_at = updated_at;
        running
    };
    for (first, second, name) in [
        (entry("old", Some(1)), entry("new", Some(2)), "new"),
        (entry("none", None), entry("dated", Some(1)), "dated"),
        (entry("a", Some(5)), entry("b", Some(5)), "b"),
        (entry("a", None), entry("b", None), "b"),
    ] {
        for live in [
            vec![first.clone(), second.clone()],
            vec![second.clone(), first.clone()],
        ] {
            let facts = Facts {
                live,
                ..Facts::default()
            };

            assert_eq!(only(&facts).wire.name, name);
        }
    }
}

#[test]
fn pos_of_two_transcripts_of_one_session_one_wins_in_any_order() {
    let entry = |title: &str, mtime_ms, last_at| {
        let mut told = seen(S1);
        told.mtime_ms = mtime_ms;
        told.facts.last_at = last_at;
        told.facts.ai_title = Some(title.to_owned());
        told
    };
    for (first, second, title) in [
        (entry("new", NOW, None), entry("old", NOW - 1, None), "new"),
        (entry("a", NOW, None), entry("b", NOW, None), "b"),
        (entry("told", NOW, Some(1)), entry("z", NOW, None), "told"),
    ] {
        for seen in [
            vec![first.clone(), second.clone()],
            vec![second.clone(), first.clone()],
        ] {
            let facts = Facts {
                seen,
                ..Facts::default()
            };

            assert_eq!(only(&facts).wire.name, title);
        }
    }
    let sized = |model| {
        let mut told = seen(S1);
        told.facts.context = Some(SeenContext {
            tokens: 1,
            model: Some(ModelId::parse(model).unwrap()),
        });
        told
    };
    let (small, large) = (sized("claude-haiku-4-5"), sized("claude-haiku-4-5[1m]"));
    for seen in [
        vec![small.clone(), large.clone()],
        vec![large.clone(), small.clone()],
    ] {
        let facts = Facts {
            seen,
            ..Facts::default()
        };

        let window = context(&facts, &Compaction::default()).window;
        assert_eq!(window, Some(400_000), "not the small model's 200_000");
    }
}

#[test]
fn pos_of_two_agents_of_one_session_one_wins_in_any_order() {
    let entry = |name: &str, status, since| {
        let mut agent = owned(S1);
        agent.row.name = AgentName::parse(name).unwrap();
        agent.row.status = status;
        agent.row.since = since;
        agent
    };
    for (first, second, name) in [
        (
            entry("running", AgentStatus::Waiting, 1),
            entry("ended", AgentStatus::Ended, 2),
            "running",
        ),
        (
            entry("old", AgentStatus::Ended, 1),
            entry("new", AgentStatus::Ended, 2),
            "new",
        ),
    ] {
        for owned in [
            vec![first.clone(), second.clone()],
            vec![second.clone(), first.clone()],
        ] {
            let facts = Facts {
                owned,
                ..Facts::default()
            };

            assert_eq!(only(&facts).wire.name, name);
        }
    }
}

/// An agent of S1 that the host saw end at [`NOW`], and a busy registry entry of its session.
fn ran_again(status: AgentStatus, started_at: Option<u64>) -> Facts {
    let mut agent = owned(S1);
    agent.row.status = status;
    let mut running = live(S1);
    running.status = Some("busy".to_owned());
    running.started_at = started_at;
    running.unverified = true;
    let mut facts = filled(1, Some("claude-sonnet-5-6"));
    facts.live = vec![running];
    facts.owned = vec![agent];
    facts
}

#[test]
fn pos_an_ended_agent_that_runs_again_is_live_with_the_registrys_word() {
    for status in [AgentStatus::Ended, AgentStatus::Failed] {
        let facts = ran_again(status, Some(NOW + 1));

        let row = only(&facts);

        assert_eq!((row.wire.state, row.live), (RowState::Working, true));
        assert!(row.wire.agent.is_some() && row.wire.unverified);
        assert_eq!(row.project.unwrap().as_str(), "2222222222222222");
        let size = row.wire.context.unwrap();
        assert_eq!(
            (size.compact_at, size.compaction),
            (None, CompactionState::None)
        );
        let off = context(&facts, &setting(false, 80, CompactWindow::Tokens(400_000)));
        assert_eq!(off.compaction, CompactionState::Off);
    }
}

/// [`ran_again`] with the agent ended before the read of the entry began.
fn read_after_the_end(status: AgentStatus, started_at: Option<u64>) -> Facts {
    let mut facts = ran_again(status, started_at);
    facts.ended_before_read = [facts.owned[0].row.id.clone()].into();
    facts
}

#[test]
fn pos_a_read_taken_after_the_end_shows_any_entry_of_the_session_as_live() {
    // Also a clock set back since the end: the entry's time then reads as the end's or older.
    for started_at in [Some(NOW), Some(NOW - 1), None] {
        for status in [AgentStatus::Ended, AgentStatus::Failed] {
            let row = only(&read_after_the_end(status, started_at));

            assert_eq!(
                (row.wire.state, row.live),
                (RowState::Working, true),
                "{started_at:?}"
            );
        }
    }
}

#[test]
fn neg_an_agent_that_ended_before_the_read_stays_ended_without_an_entry() {
    for status in [AgentStatus::Ended, AgentStatus::Failed] {
        let mut facts = read_after_the_end(status, None);
        facts.live.clear();

        let row = only(&facts);

        assert_eq!((row.wire.state, row.live), (RowState::Ended, false));
    }
}

#[test]
fn neg_a_read_older_than_the_end_does_not_bring_an_agent_back() {
    for started_at in [Some(NOW), Some(NOW - 1), None] {
        for status in [AgentStatus::Ended, AgentStatus::Failed] {
            let row = only(&ran_again(status, started_at));

            assert_eq!(
                (row.wire.state, row.live),
                (RowState::Ended, false),
                "{started_at:?}"
            );
        }
    }
}

#[test]
fn pos_a_later_start_resumes_the_agent_beside_the_old_entry() {
    let mut facts = ran_again(AgentStatus::Ended, Some(NOW + 1));
    let mut old = live(S1);
    old.started_at = Some(NOW - 1);
    old.updated_at = Some(NOW + 9);
    facts.live.push(old);
    for _ in 0..2 {
        facts.live.reverse();

        let row = only(&facts);

        assert_eq!((row.wire.state, row.live), (RowState::Working, true));
    }
}

#[test]
fn pos_an_agent_that_runs_again_can_be_the_host() {
    let mut facts = compacted();
    facts.owned[0].row.status = AgentStatus::Ended;
    facts.live[0].started_at = Some(NOW + 1);

    let row = only(&facts);

    assert_eq!(row.host_id, Some(id(S1)));
    assert!(row.wire.agent.is_some() && row.live);
    assert_eq!(row.wire.state, RowState::Working, "the child's word");
    assert_eq!(row.wire.context.unwrap().compaction, CompactionState::None);
}

#[test]
fn pos_only_a_running_agent_keeps_the_compact_point() {
    let big = setting(true, 80, CompactWindow::Tokens(400_000));
    for (status, point) in [
        (AgentStatus::Waiting, (Some(320_000), CompactionState::On)),
        (AgentStatus::Ended, (None, CompactionState::None)),
        (AgentStatus::Failed, (None, CompactionState::None)),
    ] {
        let mut facts = filled(1, Some("claude-sonnet-5-6"));
        facts.owned = vec![owned(S1)];
        facts.owned[0].row.status = status;

        let size = context(&facts, &big);

        assert_eq!((size.compact_at, size.compaction), point, "{status:?}");
    }
}

/// The host S1, parked on job `j`, and its background child S2, both live in `/w/demo`.
fn compacted() -> Facts {
    let mut host = live(S1);
    host.parked_job = Some("j".to_owned());
    host.cwd = Some("/w/demo".to_owned());
    host.started_at = Some(10);
    let mut child = live(S2);
    child.background = true;
    child.job = Some("j".to_owned());
    child.cwd = Some("/w/demo/sub".to_owned());
    child.status = Some("busy".to_owned());
    child.started_at = Some(20);
    child.updated_at = Some(30);
    let mut told = seen(S2);
    told.facts.context = Some(SeenContext {
        tokens: 100,
        model: None,
    });
    Facts {
        live: vec![host, child],
        seen: vec![seen(S1), told],
        owned: vec![owned(S1)],
        ..Facts::default()
    }
}

#[test]
fn pos_a_background_child_and_its_host_are_one_row() {
    let mut facts = compacted();
    facts.reports = [(
        id(S1),
        Reported {
            name: "rep".to_owned(),
            status: None,
            rc: Some(0),
            has_file: true,
        },
    )]
    .into();
    facts.seen[1].mtime_ms = NOW + 1;

    let row = only(&facts);

    assert_eq!(row.wire.session, id(S2));
    assert_eq!(row.host_id, Some(id(S1)));
    assert!(row.wire.agent.is_some() && row.live);
    assert_eq!(row.wire.name, "demo");
    assert_eq!(row.wire.report.as_ref().unwrap().rc, Some(0));
    assert_eq!(row.wire.context.as_ref().unwrap().tokens, 100);
    assert_eq!(row.wire.cwd.as_deref(), Some("/w/demo/sub"));
    assert_eq!(row.wire.started_at, Some(10));
    assert_eq!(row.wire.last_activity, Some(NOW + 1), "the child's");
    assert_eq!(row.place_cwd.as_deref(), Some("/w/demo/sub"));
}

#[test]
fn pos_an_outside_host_gives_the_merged_row_its_name_and_the_childs_state() {
    let mut facts = compacted();
    facts.owned.clear();
    facts.live[0].name = Some("mine".to_owned());
    facts.live[0].name_by_user = true;

    let row = only(&facts);

    assert_eq!(row.wire.name, "mine");
    assert_eq!(row.wire.state, RowState::Working);
    assert!(row.wire.agent.is_none());
}

#[test]
fn neg_a_merged_row_takes_no_name_from_the_child() {
    let mut facts = compacted();
    facts.owned.clear();
    facts.live[1].name = Some("child".to_owned());
    facts.seen[1].facts.ai_title = Some("Child title".to_owned());

    assert_eq!(only(&facts).wire.name, "11111111", "the host's id");

    facts.seen[0].facts.ai_title = Some("Host title".to_owned());
    assert_eq!(only(&facts).wire.name, "Host title");
}

#[test]
fn neg_children_that_do_not_match_one_to_one_stay_apart() {
    let apart = |facts: &Facts, count: usize, case: &str| {
        let all = rows(facts);
        assert_eq!(all.len(), count, "{case}");
        assert!(all.iter().all(|row| row.host_id.is_none()), "{case}");
    };

    let mut facts = compacted();
    let mut second = live(S3);
    second.parked_job = Some("j".to_owned());
    second.cwd = Some("/w/demo".to_owned());
    facts.live.push(second);
    apart(&facts, 3, "two hosts");

    let mut facts = compacted();
    let mut twin = facts.live[1].clone();
    twin.session = id(S3);
    facts.live.push(twin);
    apart(&facts, 3, "two children");

    let mut facts = compacted();
    facts.live[1].cwd = Some("/w/other".to_owned());
    apart(&facts, 2, "another folder");

    let mut facts = compacted();
    facts.live[0].cwd = None;
    facts.live[1].cwd = None;
    apart(&facts, 2, "no folder");

    // A child the host owns has an agent of its own.
    let mut facts = compacted();
    facts.owned.push(owned(S2));
    apart(&facts, 2, "an owned child");

    let mut facts = compacted();
    let mut twin = facts.live[1].clone();
    twin.session = id(S3);
    facts.live.push(twin);
    facts.owned.push(owned(S2));
    apart(&facts, 3, "an owned child and a second one");

    let mut facts = compacted();
    facts.live[1].background = false;
    apart(&facts, 2, "not background");

    let mut facts = compacted();
    facts.live[0].background = true;
    apart(&facts, 2, "a background host");

    let mut facts = compacted();
    facts.live.remove(0);
    facts.owned[0].row.status = AgentStatus::Ended;
    apart(&facts, 2, "ended host");

    let mut facts = compacted();
    facts.owned[0].row.status = AgentStatus::Ended;
    apart(&facts, 2, "ended host with a live process");
}

/// S1 with 160 000 tokens of `model`.
fn filled(tokens: u64, model: Option<&str>) -> Facts {
    let mut told = seen(S1);
    told.facts.context = Some(SeenContext {
        tokens,
        model: model.map(|model| ModelId::parse(model).unwrap()),
    });
    Facts {
        seen: vec![told],
        ..Facts::default()
    }
}

fn context(facts: &Facts, compaction: &Compaction) -> nika_kernel::view::ContextView {
    let mut all = merge(facts, NOW, compaction, None, &place);
    all.remove(0).wire.context.unwrap()
}

#[test]
fn pos_context_and_its_percentage() {
    let on = Compaction::default();
    let small = context(&filled(160_000, Some("claude-haiku-4-5")), &on);
    assert_eq!((small.window, small.pct), (Some(200_000), Some(80.0)));
    let over = context(&filled(250_000, Some("claude-haiku-4-5")), &on);
    assert_eq!(over.pct, Some(125.0));
    let third = context(&filled(1, Some("claude-haiku-4-5")), &on);
    assert_eq!(third.pct, Some(0.0));
    let round = context(&filled(333, Some("claude-haiku-4-5")), &on);
    assert_eq!(round.pct, Some(0.2), "0.1665 rounds up");

    assert_eq!(
        (small.compact_at, small.compaction),
        (None, CompactionState::None)
    );
}

#[test]
fn pos_only_an_owned_agent_has_a_compact_point() {
    let big = setting(true, 80, CompactWindow::Tokens(400_000));
    let mut facts = filled(1, Some("claude-sonnet-5-6"));

    let outside = context(&facts, &big);
    assert_eq!(outside.window, Some(400_000), "the setting's window");
    assert_eq!(
        (outside.compact_at, outside.compaction),
        (None, CompactionState::None)
    );

    facts.owned = vec![owned(S1)];
    let own = context(&facts, &big);
    assert_eq!(
        (own.compact_at, own.compaction),
        (Some(320_000), CompactionState::On)
    );

    let off = context(&facts, &setting(false, 80, CompactWindow::Tokens(400_000)));
    assert_eq!(off.window, Some(1_000_000), "the model's own window");
    assert_eq!(
        (off.compact_at, off.compaction),
        (None, CompactionState::Off)
    );
}

#[test]
fn neg_a_context_without_a_model_keeps_only_the_tokens() {
    let mut facts = filled(42, None);
    facts.owned = vec![owned(S1)];

    let size = context(&facts, &Compaction::default());

    assert_eq!(
        (size.tokens, size.window, size.pct, size.compact_at),
        (42, None, None, None)
    );
    assert_eq!(size.compaction, CompactionState::On);
    let wire = serde_json::to_string(&size).unwrap();
    for part in [r#""window":null"#, r#""pct":null"#, r#""compact_at":null"#] {
        assert!(wire.contains(part), "{part} in {wire}");
    }
}

#[test]
fn neg_no_context_in_the_transcript_is_none() {
    let facts = Facts {
        seen: vec![seen(S1)],
        ..Facts::default()
    };

    assert_eq!(only(&facts).wire.context, None);
}

#[test]
fn pos_bridge_links() {
    for (bridge, url) in [
        ("cse_abc", Some("https://claude.ai/code/session_abc")),
        ("session_abc", Some("https://claude.ai/code/session_abc")),
        ("x_abc", None),
        ("cse_a/b", None),
        ("cse_", None),
        (" cse_abc", None),
        ("cse_abc\n", None),
    ] {
        let mut running = live(S1);
        running.bridge = Some(bridge.to_owned());
        let facts = Facts {
            live: vec![running],
            ..Facts::default()
        };

        assert_eq!(only(&facts).wire.bridge_url.as_deref(), url, "{bridge:?}");
    }
}

#[test]
fn neg_a_bridge_id_over_64_characters_gives_no_link() {
    for (length, linked) in [(64, true), (65, false)] {
        let mut told = seen(S1);
        told.facts.bridge = Some(format!("cse_{}", "a".repeat(length)));
        let facts = Facts {
            seen: vec![told],
            ..Facts::default()
        };

        assert_eq!(only(&facts).wire.bridge_url.is_some(), linked, "{length}");
    }
}

#[test]
fn pos_a_usable_transcript_bridge_is_taken_when_the_registry_one_is_not() {
    let mut running = live(S1);
    running.bridge = Some("x_abc".to_owned());
    let mut told = seen(S1);
    told.facts.bridge = Some("cse_abc".to_owned());
    let facts = Facts {
        live: vec![running],
        seen: vec![told],
        ..Facts::default()
    };

    assert!(only(&facts).wire.bridge_url.is_some());
}

/// S1 with every text of a row set to `text`.
fn every_text(text: &str) -> Facts {
    let mut running = live(S1);
    running.cwd = Some(text.to_owned());
    running.version = Some(text.to_owned());
    running.status = Some(text.to_owned());
    let mut told = seen(S1);
    told.facts.git_branch = Some(text.to_owned());
    told.facts.custom_title = Some(text.to_owned());
    told.facts.last_prompt = Some(text.to_owned());
    told.facts.model = Some(text.to_owned());
    let report = Reported {
        name: text.to_owned(),
        status: Some(text.to_owned()),
        rc: None,
        has_file: false,
    };
    let sub = Sub {
        row: SubagentRow {
            id: SubagentId::parse("a1").unwrap(),
            label: text.to_owned(),
            description: Some(text.to_owned()),
            model: Some(text.to_owned()),
            state: SubagentState::Running,
            last_activity: None,
        },
        finished: false,
    };
    Facts {
        live: vec![running],
        seen: vec![told],
        reports: [(id(S1), report)].into(),
        subs: [(id(S1), vec![sub])].into(),
        ..Facts::default()
    }
}

#[test]
fn pos_texts_are_cleaned_and_cut() {
    let dirty = only(&every_text("a\u{202e}b\nc")).wire;
    for text in [
        dirty.cwd.as_deref(),
        dirty.version.as_deref(),
        dirty.attention.as_deref(),
        dirty.branch.as_deref(),
        dirty.title.as_deref(),
        dirty.last_prompt.as_deref(),
        Some(dirty.name.as_str()),
        dirty.model.as_ref().map(|model| model.id.as_str()),
        dirty.report.as_ref().map(|report| report.name.as_str()),
        dirty
            .report
            .as_ref()
            .and_then(|report| report.status.as_deref()),
        Some(dirty.subagents[0].label.as_str()),
        dirty.subagents[0].description.as_deref(),
        dirty.subagents[0].model.as_deref(),
    ] {
        assert_eq!(text, Some("a b c"));
    }

    let long = only(&every_text(&"x".repeat(1_000))).wire;
    let length = |text: Option<&str>| text.unwrap().len();
    assert_eq!(length(long.branch.as_deref()), 200);
    assert_eq!(length(long.version.as_deref()), 32);
    assert_eq!(length(long.last_prompt.as_deref()), 200);
    assert_eq!(length(long.title.as_deref()), 300);
    assert_eq!(length(long.attention.as_deref()), 80);
    assert_eq!(
        length(long.model.as_ref().map(|model| model.id.as_str())),
        80
    );
    let report = long.report.unwrap();
    assert_eq!(length(Some(&report.name)), 128);
    assert_eq!(length(report.status.as_deref()), 300);
    assert_eq!(length(long.subagents[0].description.as_deref()), 300);
    assert_eq!(length(long.subagents[0].model.as_deref()), 80);
    assert_eq!(length(Some(&long.subagents[0].label)), 80);
}

#[test]
fn pos_the_registry_name_and_the_ai_title_are_cleaned_and_cut() {
    for (raw, name, title) in [
        (
            "a\u{202e}b\nc".to_owned(),
            "a b c".to_owned(),
            "a b c".to_owned(),
        ),
        ("x".repeat(1_000), "x".repeat(128), "x".repeat(300)),
    ] {
        let mut running = live(S1);
        running.name = Some(raw.clone());
        let mut facts = Facts {
            live: vec![running],
            ..Facts::default()
        };
        assert_eq!(only(&facts).wire.name, name, "the registry's");

        facts.live[0].name = None;
        let mut told = seen(S1);
        told.facts.ai_title = Some(raw);
        facts.seen = vec![told];
        let row = only(&facts).wire;
        assert_eq!((row.name, row.title), (name, Some(title)));
    }
}

#[test]
fn pos_the_home_folder_is_shown_as_a_tilde() {
    for (cwd, shown) in [
        ("/h/me/w/demo", "~/w/demo"),
        ("/h/meta/demo", "/h/meta/demo"),
    ] {
        let mut told = seen(S1);
        told.facts.cwd = Some(cwd.to_owned());
        let facts = Facts {
            seen: vec![told],
            ..Facts::default()
        };

        let row = only(&facts);

        assert_eq!(row.wire.cwd.as_deref(), Some(shown));
        assert_eq!(row.place_cwd.as_deref(), Some(cwd), "raw for the place");
    }
}

#[test]
fn neg_a_folder_over_4096_bytes_is_not_shown() {
    let cwd = format!("/w/{}", "a".repeat(4094));
    let mut told = seen(S1);
    told.facts.cwd = Some(cwd.clone());
    let facts = Facts {
        seen: vec![told],
        ..Facts::default()
    };

    let row = only(&facts);

    assert_eq!(row.wire.cwd, None);
    assert_eq!(row.place_cwd, Some(cwd));
}

fn sub(number: usize, finished: bool) -> Sub {
    Sub {
        row: SubagentRow {
            id: SubagentId::parse(&format!("a{number:02}")).unwrap(),
            label: "agent".to_owned(),
            description: None,
            model: None,
            state: SubagentState::Finished,
            last_activity: Some(u64::try_from(number).unwrap()),
        },
        finished,
    }
}

#[test]
fn pos_subagents_are_ordered_and_counted() {
    // Number 0 is the oldest and the only one still running.
    let subs: Vec<Sub> = (0..25).map(|number| sub(number, number > 0)).collect();
    let mut facts = Facts {
        live: vec![live(S1)],
        subs: [(id(S1), subs)].into(),
        ..Facts::default()
    };

    let row = only(&facts).wire;

    assert_eq!(row.subagents.len(), 20);
    assert_eq!(row.subagents_more, 5);
    assert_eq!(row.subagents[0].id.as_str(), "a00");
    assert_eq!(row.subagents[0].state, SubagentState::Running);
    assert_eq!(row.subagents[1].id.as_str(), "a24");
    assert_eq!(row.subagents[1].state, SubagentState::Finished);

    facts.live.clear();
    facts.seen = vec![seen(S1)];
    let ended = only(&facts).wire;
    assert_eq!(ended.subagents[0].id.as_str(), "a24");
    assert_eq!(ended.subagents[19].state, SubagentState::Finished);
    assert_eq!(ended.subagents.len(), 20);
}

#[test]
fn neg_an_unfinished_subagent_of_an_ended_session_is_stopped() {
    let facts = Facts {
        seen: vec![seen(S1)],
        subs: [(id(S1), vec![sub(1, false)])].into(),
        ..Facts::default()
    };

    assert_eq!(only(&facts).wire.subagents[0].state, SubagentState::Stopped);
}

#[test]
fn pos_a_general_record_marks_the_session_and_its_host() {
    let mut facts = compacted();
    assert!(!only(&facts).general);

    facts.general = [id(S1)].into();
    assert!(only(&facts).general, "the host's record");

    facts.general = [id(S2)].into();
    assert!(only(&facts).general, "the child's record");
}

#[test]
fn pos_the_rest_of_a_row_comes_from_its_sources() {
    let mut running = live(S1);
    running.unverified = true;
    running.updated_at = Some(NOW + 5);
    let mut told = seen(S1);
    told.facts.model = Some("claude-haiku-5-5".to_owned());
    told.facts.started_at = Some(7);
    told.facts.last_turn = Some(TurnView {
        by: nika_kernel::view::Speaker::User,
        at: 8,
    });
    let facts = Facts {
        live: vec![running],
        seen: vec![told],
        ..Facts::default()
    };

    let row = only(&facts).wire;

    assert!(row.unverified);
    assert_eq!(row.started_at, Some(7));
    assert_eq!(row.last_activity, Some(NOW + 5));
    assert_eq!(row.last_turn.unwrap().at, 8);
    assert_eq!(row.model.unwrap().label, "Haiku 5.5");
}
