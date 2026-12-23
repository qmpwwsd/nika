//! The plugins and skills as they are read from Claude's folder and a project.

use std::path::Path;

use nika_claude::commands::{Places, scan};
use nika_claude::dirs::ClaudeDir;
use nika_claude::plugins::{InfoError, ManifestRefusal, info, installed};
use nika_claude::skills::{edit_reason, rows};
use nika_kernel::ids::{PluginName, SkillName};
use nika_kernel::view::{PluginInfo, PluginRow, SkillReason};
use nika_platform::private_fs::FsError;
use nika_platform::project_fs::ProjectRoot;
use nika_platform::user::Owner;

use crate::features::extensions::domain::edit::TEXT_MAX;
use crate::features::extensions::domain::{Library, PluginError, SkillEntry};

/// The plugins and skills of this machine.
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

    fn skills(&self, root: Option<&Path>) -> Vec<SkillEntry> {
        // A project that cannot be read has no skills of its own.
        let project = root.and_then(|root| ProjectRoot::open(root, &self.owner).ok());
        let places = Places {
            claude: &self.claude,
            project: project.as_ref(),
        };
        rows(&scan(&places, &self.owner))
            .into_iter()
            .map(|skill| SkillEntry {
                row: skill.row,
                folder: skill.folder,
                headers: skill.headers,
            })
            .collect()
    }

    fn skill_text(&self, root: &Path, folder: &str) -> Result<String, SkillReason> {
        // The folder becomes a part of a path: only a plain name may.
        SkillName::parse(folder).map_err(|_| SkillReason::Refused)?;
        let rel = format!(".claude/skills/{folder}/SKILL.md");
        let bytes = ProjectRoot::open(root, &self.owner)
            .and_then(|root| root.read(&rel, u64::try_from(TEXT_MAX).unwrap_or(u64::MAX)))
            .map_err(unread)?;
        let text = String::from_utf8(bytes).map_err(|_| SkillReason::NotUtf8)?;
        match edit_reason(&text) {
            Some(reason) => Err(reason),
            None => Ok(text),
        }
    }
}

/// Why a text that was not read is not shown.
fn unread(error: FsError) -> SkillReason {
    match error {
        FsError::Io(std::io::ErrorKind::NotFound) => SkillReason::Missing,
        FsError::TooLarge => SkillReason::TooLarge,
        _ => SkillReason::Refused,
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
