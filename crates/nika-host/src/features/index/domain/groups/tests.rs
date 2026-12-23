use std::path::PathBuf;

use nika_kernel::view::{GroupKey, GroupKind};

use super::*;
use crate::features::index::domain::facts::Facts;
use crate::features::index::domain::facts::builders::{
    NOW, S1, S2, S3, id, key, live, owned, place, seen,
};
use crate::features::index::domain::removed::Removed;
use crate::features::index::domain::rows::merge;
use crate::features::settings::Compaction;

const HOME: &str = "/h/me";

fn listed(name: &str, root: &str) -> Listed {
    Listed {
        key: key(root),
        name: name.to_owned(),
        dir: format!("~{root}"),
        root: PathBuf::from(root),
    }
}

/// The groups of `facts` with the projects `listed`.
fn groups(facts: &Facts, projects: &[Listed]) -> Vec<Group> {
    let rows = merge(facts, NOW, &Compaction::default(), Some(HOME), &place);
    group(rows, projects, Some(HOME), &place, &Removed::default()).0
}

/// A live session of `session` in `cwd`.
fn at(session: &str, cwd: &str, updated_at: u64) -> crate::features::index::domain::facts::Live {
    let mut running = live(session);
    running.cwd = Some(cwd.to_owned());
    running.updated_at = Some(updated_at);
    running
}

fn facts(live: Vec<crate::features::index::domain::facts::Live>) -> Facts {
    Facts {
        live,
        ..Facts::default()
    }
}

fn shape(all: &[Group]) -> Vec<(GroupKind, &str)> {
    all.iter().map(|g| (g.kind, g.name.as_str())).collect()
}

fn sessions(group: &Group) -> Vec<&str> {
    group
        .sessions
        .iter()
        .map(|row| row.session.as_str())
        .collect()
}

#[test]
fn pos_groups_projects_then_folders_then_general() {
    let mut all = facts(vec![
        at(S1, "/w/old", 1),
        at(S2, "/w/new", 9),
        at(S3, "/w/x", 5),
    ]);
    // Without a transcript, a registry time is the only activity.
    all.general = [id(S3)].into();

    let projects = [listed("Zed", "/w/zed"), listed("Demo", "/w/demo")];
    let found = groups(&all, &projects);

    assert_eq!(
        shape(&found),
        [
            (GroupKind::Project, "Zed"),
            (GroupKind::Project, "Demo"),
            (GroupKind::Folder, "new"),
            (GroupKind::Folder, "old"),
            (GroupKind::General, "general"),
        ]
    );
    assert_eq!(found[0].sessions.len(), 0);
    assert_eq!(found[0].dir.as_deref(), Some("~/w/zed"));
    assert_eq!(found[2].dir.as_deref(), Some("/w/new"));
    assert_eq!(found[2].key, GroupKey::Project(key("/w/new")));
    assert_eq!(found[4].key, GroupKey::General);
    assert_eq!(found[4].dir, None);
}

#[test]
fn neg_general_is_absent_without_a_row() {
    let found = groups(&Facts::default(), &[listed("Demo", "/w/demo")]);

    assert_eq!(shape(&found), [(GroupKind::Project, "Demo")]);
}

#[test]
fn pos_rows_are_live_first_then_by_activity_then_by_id() {
    let mut all = facts(vec![
        at(S1, "/w/a", 1),
        at(S3, "/w/a", 2),
        at(S2, "/w/a", 2),
    ]);
    let mut ended = seen("44444444-4444-4444-8444-444444444444");
    ended.facts.cwd = Some("/w/a".to_owned());
    all.seen = vec![ended];

    let found = groups(&all, &[]);

    assert_eq!(
        sessions(&found[0]),
        [S2, S3, S1, "44444444-4444-4444-8444-444444444444"]
    );
}

#[test]
fn pos_an_owned_agent_stays_in_its_project_wherever_it_runs() {
    let mut all = facts(vec![at(S1, "/w/elsewhere", 1)]);
    all.owned = vec![owned(S1)];
    let project = Listed {
        key: owned(S1).row.project,
        ..listed("Demo", "/w/demo")
    };

    let found = groups(&all, &[project]);

    assert_eq!(shape(&found), [(GroupKind::Project, "Demo")]);
    assert_eq!(sessions(&found[0]), [S1]);
}

#[test]
fn neg_an_owned_agent_of_an_unlisted_project_goes_by_its_folder() {
    let mut all = facts(vec![at(S1, "/w/elsewhere", 1)]);
    all.owned = vec![owned(S1)];

    let found = groups(&all, &[listed("Demo", "/w/demo")]);

    assert_eq!(found[1].name, "elsewhere");
    assert_eq!(found[1].kind, GroupKind::Folder);
}

#[test]
fn pos_the_longest_listed_root_wins() {
    let all = facts(vec![at(S1, "/w/outer/inner/src", 1)]);
    let projects = [
        listed("Outer", "/w/outer"),
        listed("Inner", "/w/outer/inner"),
    ];

    let found = groups(&all, &projects);

    assert_eq!(found[0].sessions.len(), 0);
    assert_eq!(sessions(&found[1]), [S1]);
}

#[test]
fn neg_a_folder_beside_a_project_is_not_in_it() {
    let found = groups(
        &facts(vec![at(S1, "/w/demo-2", 1)]),
        &[listed("Demo", "/w/demo")],
    );

    assert_eq!(
        shape(&found),
        [(GroupKind::Project, "Demo"), (GroupKind::Folder, "demo-2")]
    );
}

#[test]
fn neg_a_listed_project_without_a_root_takes_nothing() {
    let found = groups(&facts(vec![at(S1, "/w/x", 1)]), &[listed("Empty", "")]);

    assert_eq!(found[0].sessions.len(), 0);
}

#[test]
fn pos_a_general_session_is_general_outside_every_listed_project() {
    let project = listed("Demo", "/w/demo");
    let general = |cwd: &str| {
        let mut all = facts(vec![at(S3, cwd, 1)]);
        all.general = [id(S3)].into();
        all
    };

    let outside = groups(&general("/w/x"), std::slice::from_ref(&project));
    assert_eq!(
        shape(&outside),
        [
            (GroupKind::Project, "Demo"),
            (GroupKind::General, "general")
        ]
    );
    let inside = groups(&general("/w/demo/sub"), std::slice::from_ref(&project));
    assert_eq!(shape(&inside), [(GroupKind::Project, "Demo")]);
    assert_eq!(sessions(&inside[0]), [S3]);

    // A background child of S3 is General through its host.
    let mut host = at(S3, "/w/x", 1);
    host.parked_job = Some("j".to_owned());
    let mut child = at(S2, "/w/x", 2);
    child.background = true;
    child.job = Some("j".to_owned());
    let mut all = facts(vec![host, child]);
    all.general = [id(S3)].into();
    let merged = groups(&all, &[]);
    assert_eq!(shape(&merged), [(GroupKind::General, "general")]);
    assert_eq!(sessions(&merged[0]), [S2]);
}

#[test]
fn neg_a_session_without_a_general_record_is_never_general() {
    let found = groups(&facts(vec![at(S1, "/w/x", 1)]), &[]);

    assert_eq!(shape(&found), [(GroupKind::Folder, "x")]);
}

#[test]
fn pos_sessions_without_a_folder_are_the_unknown_group() {
    let mut running = live(S1);
    running.updated_at = Some(NOW);
    let found = groups(&facts(vec![running, at(S2, "/w/a", 1)]), &[]);

    assert_eq!(
        shape(&found),
        [(GroupKind::Folder, "a"), (GroupKind::Folder, "(unknown)")]
    );
    assert_eq!(found[1].key, GroupKey::Project(key("")));
    assert_eq!(found[1].dir, None);
}

#[test]
fn pos_a_folder_group_shows_the_home_folder_as_a_tilde_and_its_name_cleaned() {
    let long = format!("/h/me/{}", "a\u{202e}b".repeat(100));

    let found = groups(&facts(vec![at(S1, &long, 1)]), &[]);

    assert_eq!(found[0].name.chars().count(), 120);
    assert!(!found[0].name.contains('\u{202e}'));
    assert!(found[0].dir.as_deref().unwrap().starts_with("~/a b"));
}

#[test]
fn pos_a_project_name_is_cleaned_and_cut_at_120() {
    for (raw, name) in [
        ("a\u{202e}b\nc".to_owned(), "a b c".to_owned()),
        ("p".repeat(400), "p".repeat(120)),
    ] {
        let found = groups(&Facts::default(), &[listed(&raw, "/w/demo")]);

        assert_eq!(found[0].name, name);
    }
}

#[test]
fn neg_a_folder_over_4096_bytes_has_a_cut_name_and_no_folder() {
    let cwd = format!("/w/{}", "a".repeat(4094));

    let found = groups(&facts(vec![at(S1, &cwd, 1)]), &[]);

    assert_eq!(found[0].name, "a".repeat(120));
    assert_eq!(found[0].dir, None);
    assert_eq!(found[0].sessions[0].cwd, None);
}

#[test]
fn pos_a_row_takes_the_worktree_of_its_place() {
    let rows = merge(
        &facts(vec![at(S1, "/w/a", 1)]),
        NOW,
        &Compaction::default(),
        None,
        &place,
    );
    let worktree = |cwd: Option<&str>| Place {
        worktree: Some("fix\n\u{202e}it".to_owned()),
        ..place(cwd)
    };

    let found = group(rows, &[], None, &worktree, &Removed::default()).0;

    assert_eq!(found[0].sessions[0].worktree.as_deref(), Some("fix it"));
    assert_eq!(found[0].dir.as_deref(), Some("/w/a"));
}

#[test]
fn neg_a_long_worktree_name_is_cut_at_120() {
    let rows = merge(
        &facts(vec![at(S1, "/w/a", 1)]),
        NOW,
        &Compaction::default(),
        None,
        &place,
    );
    let worktree = |cwd: Option<&str>| Place {
        worktree: Some("w".repeat(200)),
        ..place(cwd)
    };

    let found = group(rows, &[], None, &worktree, &Removed::default()).0;

    assert_eq!(found[0].sessions[0].worktree, Some("w".repeat(120)));
}
