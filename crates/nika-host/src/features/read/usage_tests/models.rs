//! A transcript holds at most 32 models in its entry; the tokens of any further one are kept
//! under `claude-other`.

use std::collections::BTreeMap;

use nika_kernel::ids::ModelId;

use super::{Rig, S1, demo, key, rig};
use crate::features::read::domain::ledger::Entry;
use crate::shared::demo_project;

/// A line of 10 bytes with 1 input token of the model `id`.
fn line(rig: &Rig, id: &str) -> (u64, Option<Entry>) {
    let entry = Entry {
        model: ModelId::parse(id).unwrap(),
        ..rig.entry(1)
    };
    (10, Some(entry))
}

fn numbered(rig: &Rig, count: usize) -> Vec<(u64, Option<Entry>)> {
    (0..count)
        .map(|n| line(rig, &format!("claude-m{n:02}")))
        .collect()
}

/// The input tokens of the transcript of `S1` by model.
fn by_model(rig: &Rig) -> BTreeMap<String, u64> {
    let mut ledger = rig.ledger(&demo());
    let file = ledger.files.remove(&key(S1)).unwrap();
    let mut sums = BTreeMap::new();
    for ((_, model), tokens) in file.hours {
        *sums.entry(model.as_str().to_owned()).or_default() += tokens.input;
    }
    sums
}

#[test]
fn neg_one_scan_keeps_32_models_and_no_token_is_lost() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.files.put(key(S1), rig.now(), numbered(&rig, 40));

    rig.refresh();

    let sums = by_model(&rig);
    assert_eq!(sums.len(), 33, "32 and claude-other");
    assert_eq!(sums.get("claude-other"), Some(&8));
    assert_eq!(sums.values().sum::<u64>(), 40);
}

#[test]
fn neg_the_limit_holds_over_many_refreshes() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.files.put(key(S1), rig.now() - 5, numbered(&rig, 20));
    rig.refresh();
    assert_eq!(by_model(&rig).len(), 20);

    rig.files.put(key(S1), rig.now(), numbered(&rig, 40));
    rig.refresh();

    let sums = by_model(&rig);
    assert_eq!((sums.len(), sums.get("claude-other")), (33, Some(&8)));
    assert_eq!(sums.values().sum::<u64>(), 40);
}

#[test]
fn neg_claude_other_takes_no_place_among_the_32() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    let mut lines = vec![line(&rig, "claude-other")];
    lines.extend(numbered(&rig, 32));
    rig.files.put(key(S1), rig.now(), lines);

    rig.refresh();

    let sums = by_model(&rig);
    assert_eq!((sums.len(), sums.get("claude-m31")), (33, Some(&1)));
    assert_eq!(sums.get("claude-other"), Some(&1));
}
