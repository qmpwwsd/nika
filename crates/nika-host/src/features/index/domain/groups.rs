//! The groups the rows are listed under: every project, then the folders, then General.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::PathBuf;

use nika_kernel::ids::ProjectKey;
use nika_kernel::text::{clean, display_path};
use nika_kernel::view::{Group, GroupKey, GroupKind};

use crate::features::index::domain::folders::{CWD_MAX, Place};
use crate::features::index::domain::removed::Removed;
use crate::features::index::domain::rows::Row;

/// The most characters of a group's name and of a worktree's.
const NAME_MAX: usize = 120;
/// The most characters of a project's folder as it is shown.
const DIR_MAX: usize = 1000;
/// The name of a folder group whose label cleans to nothing.
const UNKNOWN: &str = "(unknown)";
/// The name of the General group.
const GENERAL: &str = "general";

/// A registered project.
#[derive(Debug, Clone)]
pub(crate) struct Listed {
    pub(crate) key: ProjectKey,
    pub(crate) name: String,
    /// Its folder as it is shown.
    pub(crate) dir: String,
    /// Its real path.
    pub(crate) root: PathBuf,
}

/// The group of a row, the first of: the listed project of its owned agent; the listed project
/// its folder is at or below, the longest root winning; General for a row so marked; its folder.
pub(crate) fn key_of(
    project: Option<&ProjectKey>,
    general: bool,
    place: &Place,
    projects: &[Listed],
) -> GroupKey {
    if let Some(own) = project
        && projects.iter().any(|listed| listed.key == *own)
    {
        return GroupKey::Project(own.clone());
    }
    let within = place.root.as_ref().and_then(|root| {
        projects
            .iter()
            // A path starts with the empty one, which would take every folder.
            .filter(|listed| listed.root.has_root() && root.starts_with(&listed.root))
            .max_by_key(|listed| listed.root.components().count())
    });
    match within {
        Some(listed) => GroupKey::Project(listed.key.clone()),
        None if general => GroupKey::General,
        None => GroupKey::Project(place.key.clone()),
    }
}

/// The rows by group: every listed project in its order, also empty; the folders, newest first and
/// the unknown one last; then General when it has a row. A group's rows are the live ones first,
/// then by newest activity, then by id. A row that `removed` leaves out is only counted, in its
/// group and in the second value; a folder or General group with no row left is not given.
pub(crate) fn group(
    mut rows: Vec<Row>,
    projects: &[Listed],
    home: Option<&str>,
    places: &dyn Fn(Option<&str>) -> Place,
    removed: &Removed,
) -> (Vec<Group>, u32) {
    rows.sort_by(|a, b| {
        (b.live, b.wire.last_activity)
            .cmp(&(a.live, a.wire.last_activity))
            .then_with(|| a.wire.session.cmp(&b.wire.session))
    });
    let mut groups: Vec<Group> = projects.iter().map(project_group).collect();
    let listed = groups.len();
    let mut at: BTreeMap<GroupKey, usize> = groups
        .iter()
        .enumerate()
        .map(|(index, group)| (group.key.clone(), index))
        .collect();
    let mut unknown = None;
    let mut hidden = 0u32;
    for mut row in rows {
        let place = places(row.place_cwd.as_deref());
        let key = key_of(row.project.as_ref(), row.general, &place, projects);
        if place.root.is_none() {
            unknown = Some(GroupKey::Project(place.key.clone()));
        }
        row.wire.worktree = place
            .worktree
            .as_deref()
            .and_then(|name| clean(name, NAME_MAX));
        let left_out = removed.leaves_out(&row, folder_of(&key, projects));
        let index = *at.entry(key.clone()).or_insert_with(|| {
            groups.push(new_group(key, &place, home));
            groups.len() - 1
        });
        if let Some(group) = groups.get_mut(index) {
            if left_out {
                group.hidden = group.hidden.saturating_add(1);
                hidden = hidden.saturating_add(1);
            } else {
                group.sessions.push(row.wire);
            }
        }
    }
    if let Some(found) = groups.get_mut(listed..) {
        sort_found(found, unknown.as_ref());
    }
    groups.retain(|group| group.kind == GroupKind::Project || !group.sessions.is_empty());
    (groups, hidden)
}

/// The key of a row's group when that group is a folder.
fn folder_of<'a>(key: &'a GroupKey, projects: &[Listed]) -> Option<&'a ProjectKey> {
    match key {
        GroupKey::Project(own) if !projects.iter().any(|listed| listed.key == *own) => Some(own),
        _ => None,
    }
}

/// Orders the groups that are no listed project: the folders, newest first and the unknown one
/// last, then General.
fn sort_found(groups: &mut [Group], unknown: Option<&GroupKey>) {
    groups.sort_by_cached_key(|group| {
        let newest = group.sessions.iter().filter_map(|row| row.last_activity);
        (
            group.kind == GroupKind::General,
            unknown == Some(&group.key),
            Reverse(newest.max()),
            group.name.clone(),
            group.key.clone(),
        )
    });
}

fn empty_group(key: GroupKey, kind: GroupKind, name: String, dir: Option<String>) -> Group {
    Group {
        key,
        kind,
        name,
        dir,
        hidden: 0,
        sessions: Vec::new(),
    }
}

fn project_group(listed: &Listed) -> Group {
    empty_group(
        GroupKey::Project(listed.key.clone()),
        GroupKind::Project,
        clean(&listed.name, NAME_MAX).unwrap_or_else(|| UNKNOWN.to_owned()),
        clean(&listed.dir, DIR_MAX),
    )
}

/// The General group, or the one of the folder of `place`. A folder too long to climb is not
/// shown, and its name is cut.
pub(crate) fn new_group(key: GroupKey, place: &Place, home: Option<&str>) -> Group {
    if key == GroupKey::General {
        return empty_group(key, GroupKind::General, GENERAL.to_owned(), None);
    }
    let dir = place
        .root
        .as_ref()
        .filter(|root| root.as_os_str().len() <= CWD_MAX)
        .and_then(|root| display_path(&root.to_string_lossy(), home.unwrap_or("")));
    let name = clean(&place.label, NAME_MAX).unwrap_or_else(|| UNKNOWN.to_owned());
    empty_group(key, GroupKind::Folder, name, dir)
}

#[cfg(test)]
mod tests;
