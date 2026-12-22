//! The user's rule templates, as the templates folder holds them.

use std::fs;
use std::path::PathBuf;

use nika_kernel::ids::TemplateName;
use nika_platform::fsrules::{NameRules, check_data_name};
use nika_platform::safe_read::{is_real_dir, open_regular};
use nika_platform::user::Owner;

/// The most templates that are listed.
const TEMPLATES_MAX: usize = 50;

/// The templates folder on disk.
pub(crate) struct OsTemplates {
    dir: PathBuf,
    owner: Owner,
}

impl OsTemplates {
    pub(crate) fn new(dir: PathBuf, owner: Owner) -> Self {
        Self { dir, owner }
    }

    /// The names of the plain template files (regular, one name, the user's), in byte order, at
    /// most [`TEMPLATES_MAX`]. A missing, linked or unreadable folder has none.
    pub(crate) fn names(&self) -> Vec<TemplateName> {
        if !is_real_dir(&self.dir) {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut names: Vec<TemplateName> = entries
            .flatten()
            .filter_map(|entry| named(entry.file_name().to_str()?))
            .collect();
        names.sort_unstable();
        // The files are opened in order, so no more are opened than it takes to fill the list.
        names
            .into_iter()
            .filter(|name| open_regular(&self.dir.join(name.as_str()), &self.owner).is_ok())
            .take(TEMPLATES_MAX)
            .collect()
    }
}

/// `name` as a template's name, if it is one this OS reads.
fn named(name: &str) -> Option<TemplateName> {
    check_data_name(name, NameRules::HOST).ok()?;
    TemplateName::parse(name).ok()
}

#[cfg(test)]
mod tests;
