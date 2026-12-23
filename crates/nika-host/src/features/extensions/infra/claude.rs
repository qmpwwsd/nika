//! The plugins as they are read from Claude's folder.

use std::path::Path;

use nika_claude::dirs::ClaudeDir;
use nika_claude::plugins::{InfoError, ManifestRefusal, info, installed};
use nika_kernel::ids::PluginName;
use nika_kernel::view::{PluginInfo, PluginRow};
use nika_platform::user::Owner;

use crate::features::extensions::domain::{Library, PluginError};

/// The plugins of this machine.
pub(crate) struct ClaudeLibrary {
    claude: ClaudeDir,
    owner: Owner,
}

impl ClaudeLibrary {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 15 of E3.2 wires the plugins' ops")
    )]
    pub(crate) fn new(claude: ClaudeDir, owner: Owner) -> Self {
        Self { claude, owner }
    }
}

impl Library for ClaudeLibrary {
    fn plugins(&self, root: Option<&Path>) -> Vec<PluginRow> {
        installed(&self.claude, &self.owner, root)
    }

    fn plugin(&self, id: &PluginName, root: Option<&Path>) -> Result<PluginInfo, PluginError> {
        info(&self.claude, &self.owner, id, root).map_err(|error| match error {
            InfoError::NotInstalled | InfoError::NoCache => PluginError::NotFound,
            InfoError::Refused(why) => PluginError::Refused(word(why)),
        })
    }
}

/// The word of a refusal on the wire.
pub(crate) const fn word(why: ManifestRefusal) -> &'static str {
    match why {
        ManifestRefusal::Link => "link",
        ManifestRefusal::NotAFolder => "not-a-folder",
        ManifestRefusal::NotRegular => "not-regular",
        ManifestRefusal::ForeignOwner => "foreign-owner",
        ManifestRefusal::TooLarge => "too-large",
        ManifestRefusal::NotAManifest => "not-a-manifest",
        ManifestRefusal::Unreadable => "unreadable",
    }
}
