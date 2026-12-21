//! The adapters of a build that has no way to find a project or `claude` yet: each one says there
//! is none. `agent.spawn` is served with them, and so answers `not_found` to every project key. A
//! build with the `test-fakes` feature has the fakes in their place. The test that the whole op
//! answers so is in the composition root's tests, which is where the adapters meet the op.

use std::path::PathBuf;

use nika_kernel::ids::ProjectKey;

use crate::features::agents::domain::{ClaudeLocator, LocateError, ProjectDirectory};

/// A host that knows no project.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoProjects;

impl ProjectDirectory for NoProjects {
    fn root(&self, _: &ProjectKey) -> Option<PathBuf> {
        None
    }
}

/// A host that does not find `claude`.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoClaude;

impl ClaudeLocator for NoClaude {
    fn locate(&self) -> Result<PathBuf, LocateError> {
        Err(LocateError)
    }
}

#[cfg(test)]
mod tests {
    use super::{ClaudeLocator, LocateError, NoClaude, NoProjects, ProjectDirectory, ProjectKey};

    #[test]
    fn neg_default_build_adapters_refuse() {
        for key in ["2222222222222222", "3333333333333333", "0000000000000000"] {
            assert_eq!(
                NoProjects.root(&ProjectKey::parse(key).unwrap()),
                None,
                "{key}"
            );
        }
        assert_eq!(NoClaude.locate(), Err(LocateError));
    }
}
