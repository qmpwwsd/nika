//! A library that records what it is asked and gives the same answer every time, and the real
//! library and project files with hooks between the steps of an apply.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nika_kernel::ids::{PluginName, ProjectKey};
use nika_kernel::view::{PluginInfo, PluginRow, SkillReason};

use crate::features::extensions::domain::{
    Judged, Library, PluginError, ProjectFiles, ReadProblem, SkillEntry,
};
use crate::features::extensions::infra::claude::ClaudeLibrary;
use crate::features::extensions::infra::project_files::OsProjectFiles;

/// What a test changes of the files; nothing until it says so.
#[derive(Default)]
pub(crate) struct Hooks {
    /// Every read answers this.
    pub(crate) read: Option<ReadProblem>,
    /// Runs after a backup was taken.
    pub(crate) after_backup: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Every write answers this and writes nothing.
    pub(crate) write: Option<ReadProblem>,
    /// Runs after a write that worked; the write then answers what it gives.
    pub(crate) after_write: Option<Arc<dyn Fn() -> ReadProblem + Send + Sync>>,
    /// No backup set can be removed.
    pub(crate) drop_fails: bool,
    /// Old backup sets cannot be removed.
    pub(crate) prune_fails: bool,
}

/// The real project files, with [`Hooks`].
pub(crate) struct HookedFiles {
    inner: OsProjectFiles,
    hooks: Mutex<Hooks>,
    reads: AtomicUsize,
    writes: AtomicUsize,
}

impl HookedFiles {
    pub(crate) fn new(inner: OsProjectFiles) -> Self {
        Self {
            inner,
            hooks: Mutex::default(),
            reads: AtomicUsize::new(0),
            writes: AtomicUsize::new(0),
        }
    }

    /// The hooks, to set them. A hook runs with this let go.
    pub(crate) fn hooks(&self) -> MutexGuard<'_, Hooks> {
        self.hooks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many reads were asked for.
    pub(crate) fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }

    /// How many writes were asked for.
    pub(crate) fn writes(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }
}

impl ProjectFiles for HookedFiles {
    fn judge(&self, text: &str) -> Judged {
        self.inner.judge(text)
    }

    fn digest(&self, bytes: &[u8]) -> String {
        self.inner.digest(bytes)
    }

    fn read(&self, root: &Path, rel: &str) -> Result<Vec<u8>, ReadProblem> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let problem = self.hooks().read;
        problem.map_or_else(|| self.inner.read(root, rel), Err)
    }

    fn backup(&self, key: &ProjectKey, rel: &str, bytes: &[u8]) -> Result<String, ReadProblem> {
        let set = self.inner.backup(key, rel, bytes)?;
        let hook = self.hooks().after_backup.clone();
        if let Some(hook) = hook {
            hook();
        }
        Ok(set)
    }

    fn drop_backup(&self, key: &ProjectKey, set: &str) -> Result<(), ReadProblem> {
        if self.hooks().drop_fails {
            return Err(ReadProblem::Unavailable);
        }
        self.inner.drop_backup(key, set)
    }

    fn write(&self, root: &Path, rel: &str, bytes: &[u8]) -> Result<(), ReadProblem> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        let (refused, hook) = {
            let hooks = self.hooks();
            (hooks.write, hooks.after_write.clone())
        };
        if let Some(problem) = refused {
            return Err(problem);
        }
        self.inner.write(root, rel, bytes)?;
        hook.map_or(Ok(()), |hook| Err(hook()))
    }

    fn prune(&self, key: &ProjectKey, current: &str) -> Result<(), ReadProblem> {
        if self.hooks().prune_fails {
            return Err(ReadProblem::Unavailable);
        }
        self.inner.prune(key, current)
    }
}

type Hook = Arc<dyn Fn() + Send + Sync>;

/// The real library, with a hook before each listing of the skills.
pub(crate) struct HookedLibrary {
    inner: ClaudeLibrary,
    on_listing: Mutex<Option<Hook>>,
}

impl HookedLibrary {
    pub(crate) fn new(inner: ClaudeLibrary) -> Self {
        Self {
            inner,
            on_listing: Mutex::default(),
        }
    }

    pub(crate) fn on_listing(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.on_listing.lock().unwrap() = Some(Arc::new(hook));
    }
}

impl Library for HookedLibrary {
    fn plugins(&self, root: Option<&Path>) -> Vec<PluginRow> {
        self.inner.plugins(root)
    }

    fn plugin(&self, id: &PluginName, root: Option<&Path>) -> Result<PluginInfo, PluginError> {
        self.inner.plugin(id, root)
    }

    fn skills(&self, root: Option<&Path>) -> Vec<SkillEntry> {
        // Let go before the hook runs, which may wait.
        let hook = self.on_listing.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook();
        }
        self.inner.skills(root)
    }

    fn skill_text(&self, root: &Path, folder: &str) -> Result<String, SkillReason> {
        self.inner.skill_text(root, folder)
    }
}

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
