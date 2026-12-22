//! The adapters of the host the CLI tests start (`test-fakes` only): the projects a test names and
//! the fake `claude` that lies beside the test's `nika`. They are never part of a build that
//! ships.

use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};

use nika_kernel::ids::ProjectKey;

use crate::features::agents::domain::{ClaudeLocator, LocateError, ProjectDirectory};

/// The projects of a list, by key.
#[derive(Debug, Clone, Default)]
pub(crate) struct MemoryProjects {
    projects: Vec<(ProjectKey, PathBuf)>,
}

impl MemoryProjects {
    /// The host knows these projects and no other.
    pub(crate) const fn new(projects: Vec<(ProjectKey, PathBuf)>) -> Self {
        Self { projects }
    }
}

impl ProjectDirectory for MemoryProjects {
    fn root(&self, project: &ProjectKey) -> Option<PathBuf> {
        self.projects
            .iter()
            .find(|(key, _)| key == project)
            .map(|(_, root)| root.clone())
    }
}

/// `fake-claude` in the folder of the program the host runs. Whether the file is there is not
/// asked: a test that starts a host without it wants the start to fail the way a missing program
/// does, in the terminal, and not before it.
#[derive(Debug, Clone)]
pub(crate) struct SiblingFakeClaude {
    program: PathBuf,
}

impl SiblingFakeClaude {
    /// The fake that lies beside `own_exe`, the program the host runs.
    pub(crate) fn beside(own_exe: &Path) -> Self {
        let folder = own_exe.parent().unwrap_or_else(|| Path::new(""));
        Self {
            program: folder.join(format!("fake-claude{EXE_SUFFIX}")),
        }
    }
}

impl ClaudeLocator for SiblingFakeClaude {
    fn locate(&self) -> Result<PathBuf, LocateError> {
        if self.program.is_absolute() {
            Ok(self.program.clone())
        } else {
            Err(LocateError)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use nika_kernel::ids::ProjectKey;

    use super::{ClaudeLocator, LocateError, MemoryProjects, ProjectDirectory, SiblingFakeClaude};

    fn key(text: &str) -> ProjectKey {
        ProjectKey::parse(text).unwrap()
    }

    fn abs(name: &str) -> PathBuf {
        let root = if cfg!(windows) {
            r"C:\fakes-test"
        } else {
            "/fakes-test"
        };
        PathBuf::from(root).join(name)
    }

    #[test]
    fn pos_a_listed_project_has_its_folder_and_an_unlisted_one_has_none() {
        let projects = MemoryProjects::new(vec![
            (key("1111111111111111"), abs("one")),
            (key("2222222222222222"), abs("two")),
        ]);

        assert_eq!(projects.root(&key("2222222222222222")), Some(abs("two")));
        assert_eq!(projects.root(&key("3333333333333333")), None);
        assert_eq!(
            MemoryProjects::default().root(&key("1111111111111111")),
            None
        );
    }

    #[test]
    fn pos_the_fake_claude_is_the_sibling_of_the_program_and_its_file_is_not_looked_up() {
        // Nothing of this path exists.
        let claude = SiblingFakeClaude::beside(&abs("nowhere").join("nika"));

        let found = claude.locate().unwrap();

        assert_eq!(found.parent(), Some(abs("nowhere").as_path()));
        let name = found.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name, format!("fake-claude{}", std::env::consts::EXE_SUFFIX));
        assert!(!found.exists());
    }

    #[test]
    fn neg_a_program_with_no_absolute_folder_gives_no_fake_claude() {
        let claude = SiblingFakeClaude::beside(&PathBuf::from("nika"));

        assert_eq!(claude.locate(), Err(LocateError));
    }
}
