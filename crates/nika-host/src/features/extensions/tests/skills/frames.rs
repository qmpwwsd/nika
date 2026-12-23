//! The longest answers of `skills.list` and `skills.info` fit one frame.

use std::sync::Arc;

use nika_kernel::ids::PluginName;
use nika_kernel::ops::OpName;
use nika_kernel::view::{PAGE_MAX, SkillHeader, SkillReason, SkillRow, SkillSource};
use serde_json::json;

use super::{Setup, TEXT_BYTES, call, entry, longest_states};
use crate::features::extensions::domain::SkillEntry;
use crate::features::extensions::infra::fake::FakeLibrary;

/// The most characters of a text of a row or a header.
const CHARS: usize = 300;

/// The longest text a row or a header holds: 300 characters of four bytes each.
fn longest_text() -> String {
    "\u{1f600}".repeat(CHARS)
}

/// A row with the longest texts. Every other description is of characters that are escaped.
fn longest_entry(n: usize) -> SkillEntry {
    let name = format!("{n:0>6}{}", "\u{1f600}".repeat(CHARS - 6));
    let mut entry = entry(&name, SkillSource::User, None);
    entry.row.menu_name = Some("m".repeat(100));
    entry.row.sources = vec![SkillSource::User, SkillSource::Project];
    entry.row.plugin =
        Some(PluginName::parse(&format!("{}@{}", "p".repeat(100), "m".repeat(100))).unwrap());
    let escaped = "\\".repeat(CHARS);
    entry.row.description = Some(if n.is_multiple_of(2) {
        longest_text()
    } else {
        escaped
    });
    entry
}

#[test]
fn pos_the_longest_list_keeps_its_first_rows_and_fits_a_frame() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    setup.states(&key, &longest_states('s'), &longest_states('o'));
    let entries: Vec<_> = (0..500).map(longest_entry).collect();
    let rows: Vec<_> = entries.iter().map(|e| e.row.clone()).collect();
    let fake = FakeLibrary::with_skills(entries, Err(SkillReason::Missing));
    let table = setup.table_of(Arc::new(fake));

    let answer = call(&table, OpName::SkillsList, json!({"project": key})).unwrap();

    let kept: Vec<SkillRow> = serde_json::from_value(answer["skills"].clone()).unwrap();
    assert!(!kept.is_empty() && kept.len() < 500, "{}", kept.len());
    assert_eq!(kept, rows[..kept.len()]);
    let size = serde_json::to_vec(&answer).unwrap().len();
    assert!(size <= PAGE_MAX, "{size}");
    // One row more would not have fitted.
    let next = serde_json::to_vec(&rows[kept.len()]).unwrap().len();
    assert!(size + 1 + next > PAGE_MAX, "{size} {next}");
}

#[test]
fn pos_the_longest_info_fits_a_frame() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    let mut long = longest_entry(0);
    long.row.name = "n".repeat(100);
    long.row.plugin = None;
    long.folder = Some(long.row.name.clone());
    let keys = [
        "name",
        "description",
        "argument-hint",
        "user-invocable",
        "disable-model-invocation",
    ];
    long.headers = [SkillSource::User, SkillSource::Project]
        .map(|source| SkillHeader {
            source,
            fields: keys.map(|k| (k.to_owned(), longest_text())).into(),
        })
        .into();
    // A quote takes two bytes, as much as any character of an editable text does.
    let text = "\"".repeat(TEXT_BYTES);
    let args = json!({"name": long.row.name, "project": key});
    let fake = FakeLibrary::with_skills(vec![long], Ok(text.clone()));
    let table = setup.table_of(Arc::new(fake));

    let answer = call(&table, OpName::SkillsInfo, args).unwrap();

    assert_eq!(answer["body"], json!(text));
    let size = serde_json::to_vec(&answer).unwrap().len();
    assert!(size <= PAGE_MAX, "{size}");
}
