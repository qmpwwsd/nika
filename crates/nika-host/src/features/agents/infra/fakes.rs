//! The adapter of the host the CLI tests start (`test-fakes` only): the fake `claude` that lies
//! beside the test's `nika`. It is never part of a build that ships.

use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};

use crate::features::agents::domain::{ClaudeLocator, LocateError};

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

    use super::{ClaudeLocator, LocateError, SiblingFakeClaude};

    fn abs(name: &str) -> PathBuf {
        let root = if cfg!(windows) {
            r"C:\fakes-test"
        } else {
            "/fakes-test"
        };
        PathBuf::from(root).join(name)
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
