//! A library that records what it is asked and gives the same answer every time.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use nika_kernel::ids::PluginName;
use nika_kernel::view::{PluginInfo, PluginRow, SkillReason};

use crate::features::extensions::domain::{Library, PluginError, SkillEntry};

/// What the library was asked: the plugin, `None` for the list, and the project's folder.
type Asked = (Option<PluginName>, Option<PathBuf>);

/// A library with no plugins.
pub(crate) struct FakeLibrary {
    answer: Result<PluginInfo, PluginError>,
    asked: Mutex<Vec<Asked>>,
    skills: Vec<SkillEntry>,
    text: Result<String, SkillReason>,
    texts_asked: Mutex<Vec<String>>,
}

impl FakeLibrary {
    /// One whose every plugin answers `answer`.
    pub(crate) fn new(answer: Result<PluginInfo, PluginError>) -> Self {
        Self {
            answer,
            asked: Mutex::new(Vec::new()),
            skills: Vec::new(),
            text: Err(SkillReason::Missing),
            texts_asked: Mutex::new(Vec::new()),
        }
    }

    /// One with the skills `skills`, whose every text is `text`.
    pub(crate) fn with_skills(skills: Vec<SkillEntry>, text: Result<String, SkillReason>) -> Self {
        Self {
            skills,
            text,
            ..Self::new(Err(PluginError::NotFound))
        }
    }

    pub(crate) fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    /// The folders whose text was asked for.
    pub(crate) fn texts_asked(&self) -> Vec<String> {
        self.texts_asked.lock().unwrap().clone()
    }

    fn note(&self, id: Option<&PluginName>, root: Option<&Path>) {
        let asked = (id.cloned(), root.map(Path::to_path_buf));
        self.asked.lock().unwrap().push(asked);
    }
}

impl Library for FakeLibrary {
    fn plugins(&self, root: Option<&Path>) -> Vec<PluginRow> {
        self.note(None, root);
        Vec::new()
    }

    fn plugin(&self, id: &PluginName, root: Option<&Path>) -> Result<PluginInfo, PluginError> {
        self.note(Some(id), root);
        self.answer.clone()
    }

    fn skills(&self, _root: Option<&Path>) -> Vec<SkillEntry> {
        self.skills.clone()
    }

    fn skill_text(&self, _root: &Path, folder: &str) -> Result<String, SkillReason> {
        self.texts_asked.lock().unwrap().push(folder.to_owned());
        self.text.clone()
    }
}
