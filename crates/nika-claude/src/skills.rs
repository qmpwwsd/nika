//! The skills of one scan as nika lists them: one row per folder of the user and the project,
//! one per name of a plugin. What a scan gives is raw: every text is cleaned or checked here.

use std::collections::{BTreeMap, HashSet};

use nika_kernel::ids::{CommandName, PluginName, SkillName};
use nika_kernel::text::{clean, is_unsafe};
use nika_kernel::view::{SkillHeader, SkillReason, SkillRow, SkillSource};

use crate::commands::{Scan, SkillFile, Source};
use crate::front_matter::Header;

/// The most rows of the list.
const ROWS_MAX: usize = 500;
/// The most characters of a text of a row or a header.
const TEXT_MAX: usize = 300;

/// The keys of a header, by name.
type Fields = BTreeMap<String, String>;

/// A row of the list with what only the server keeps and what the info of it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    /// The row.
    pub row: SkillRow,
    /// The project's folder of a settable project skill. It never leaves the server.
    pub folder: Option<String>,
    /// The header of each file of the row, the user's before the project's.
    pub headers: Vec<SkillHeader>,
}

/// The skills of `scan`, at most 500: those of the user and the project by name, without regard
/// to case, those no state can be set for after the others, then the plugins' in scan order.
#[must_use]
pub fn rows(scan: &Scan) -> Vec<Skill> {
    let mut skills = own(scan.skills());
    skills.sort_by_cached_key(|s| {
        let name = &s.row.name;
        (!s.row.settable, name.to_lowercase(), name.clone())
    });
    skills.extend(brought(scan.skills()));
    skills.truncate(ROWS_MAX);
    skills
}

/// Why nika cannot keep `text` byte for byte: line ends of more than one kind, then a character
/// that shown text would lose. The CR of a CRLF line end is kept.
#[must_use]
pub fn edit_reason(text: &str) -> Option<SkillReason> {
    let count = |part: &str| text.matches(part).count();
    let returns = count("\r");
    if returns > 0 && (returns != count("\r\n") || returns != count("\n")) {
        return Some(SkillReason::MixedLineEnds);
    }
    text.chars()
        .any(|c| is_unsafe(c) && !matches!(c, '\t' | '\n' | '\r'))
        .then_some(SkillReason::ControlCharacter)
}

/// One row for each folder name of the user and the project; the project's header gives the
/// texts and flags of a folder of both.
fn own(files: &[SkillFile]) -> Vec<Skill> {
    let mut by_folder: BTreeMap<&str, Vec<(SkillSource, Fields)>> = BTreeMap::new();
    for file in files {
        let source = match file.source {
            Source::User => SkillSource::User,
            Source::Project => SkillSource::Project,
            Source::Plugin(_) => continue,
        };
        let found = by_folder.entry(&file.folder).or_default();
        found.push((source, fields(&file.header)));
    }
    by_folder
        .into_iter()
        .filter_map(|(folder, found)| of_folder(folder, &found))
        .collect()
}

/// The row of one folder; `None` when nothing is left of its name.
fn of_folder(folder: &str, found: &[(SkillSource, Fields)]) -> Option<Skill> {
    let settable = SkillName::parse(folder).is_ok();
    let name = if settable {
        folder.to_owned()
    } else {
        clean(folder, TEXT_MAX)?
    };
    let (_, last) = found.last()?;
    let menu_name = last.get("name").filter(|menu| {
        menu.as_str() != folder && CommandName::parse(menu).is_ok() && is_in_menu(last)
    });
    let sources: Vec<SkillSource> = found.iter().map(|(source, _)| *source).collect();
    let in_project = sources.contains(&SkillSource::Project);
    let row = SkillRow {
        name,
        menu_name: menu_name.cloned(),
        settable,
        sources,
        ..flags(last)
    };
    Some(Skill {
        row,
        folder: (settable && in_project).then(|| folder.to_owned()),
        headers: found.iter().map(|(s, f)| header(*s, f)).collect(),
    })
}

/// The rows of the plugins: the first of a name in each plugin.
fn brought(files: &[SkillFile]) -> impl Iterator<Item = Skill> + '_ {
    let mut seen: HashSet<(&PluginName, String)> = HashSet::new();
    files.iter().filter_map(move |file| {
        let Source::Plugin(plugin) = &file.source else {
            return None;
        };
        let fields = fields(&file.header);
        let name = fields.get("name").filter(|name| !name.is_empty());
        let name = name.map_or(file.folder.as_str(), String::as_str).to_owned();
        if CommandName::parse(&name).is_err() || !seen.insert((plugin, name.clone())) {
            return None;
        }
        let row = SkillRow {
            name,
            sources: vec![SkillSource::Plugin],
            plugin: Some(plugin.clone()),
            ..flags(&fields)
        };
        Some(Skill {
            row,
            folder: None,
            headers: vec![header(SkillSource::Plugin, &fields)],
        })
    })
}

fn fields(header: &Header) -> Fields {
    match header {
        Header::Fields(fields) => fields.clone(),
        Header::None | Header::Unclosed => Fields::new(),
    }
}

fn says(fields: &Fields, key: &str, word: &str) -> bool {
    fields
        .get(key)
        .is_some_and(|v| v.eq_ignore_ascii_case(word))
}

fn is_in_menu(fields: &Fields) -> bool {
    !says(fields, "user-invocable", "false")
}

/// A row with the description and the flags of `fields` and nothing else.
fn flags(fields: &Fields) -> SkillRow {
    SkillRow {
        name: String::new(),
        menu_name: None,
        settable: false,
        sources: Vec::new(),
        plugin: None,
        description: fields.get("description").and_then(|v| clean(v, TEXT_MAX)),
        user_invocable: is_in_menu(fields),
        model_invocable: !says(fields, "disable-model-invocation", "true"),
    }
}

/// The header as it is shown: each value cleaned, the empty ones left out.
fn header(source: SkillSource, fields: &Fields) -> SkillHeader {
    let fields = fields
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), clean(value, TEXT_MAX)?)))
        .collect();
    SkillHeader { source, fields }
}

#[cfg(test)]
mod tests;
