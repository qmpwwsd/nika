//! A library that records what it is asked and gives the same answer every time.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use nika_kernel::ids::PluginName;
use nika_kernel::view::{PluginInfo, PluginRow};

use crate::features::extensions::domain::{Library, PluginError};

/// What the library was asked: the plugin, `None` for the list, and the project's folder.
type Asked = (Option<PluginName>, Option<PathBuf>);

/// A library with no plugins.
pub(crate) struct FakeLibrary {
    answer: Result<PluginInfo, PluginError>,
    asked: Mutex<Vec<Asked>>,
}

impl FakeLibrary {
    /// One whose every plugin answers `answer`.
    pub(crate) fn new(answer: Result<PluginInfo, PluginError>) -> Self {
        Self {
            answer,
            asked: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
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
}
