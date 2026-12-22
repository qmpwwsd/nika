//! The adapter of a build that has no way to find `claude` yet: it says there is none, so
//! `agent.spawn` answers `unavailable` for a listed project. A build with the `test-fakes`
//! feature has the fake in its place.

use std::path::PathBuf;

use crate::features::agents::domain::{ClaudeLocator, LocateError};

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
    use nika_kernel::ids::ProjectKey;

    use super::{ClaudeLocator, LocateError, NoClaude};
    use crate::features::agents::domain::ProjectDirectory;
    use crate::features::agents::infra::projects::registered_over;
    use crate::shared::config_fixture::ConfigDir;

    #[test]
    fn neg_default_build_adapters_refuse() {
        let projects = registered_over(&ConfigDir::new());
        for key in ["2222222222222222", "3333333333333333", "0000000000000000"] {
            assert_eq!(
                projects.root(&ProjectKey::parse(key).unwrap()),
                None,
                "{key}"
            );
        }
        assert_eq!(NoClaude.locate(), Err(LocateError));
    }
}
