//! The edit of a project skill's `SKILL.md`: the preview and the apply, which is the one write
//! into a project.

use std::path::PathBuf;
use std::sync::PoisonError;

use nika_kernel::ids::{ProjectKey, SkillName};
use nika_kernel::view::{SkillApplied, SkillPreview, SkillReason};

use crate::features::extensions::app::ExtensionsService;
use crate::features::extensions::domain::diff::diff;
use crate::features::extensions::domain::edit::{Plan, TextProblem, check_text, normalized, plan};
use crate::features::extensions::domain::{FileRefusal, ReadProblem};

/// Why an edit is not previewed or applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditError {
    /// The page's text is not taken.
    Text(TextProblem),
    /// No listed project has the key, or its folder is gone.
    NoProject,
    /// The project has no such skill, or its file is gone.
    NoSkill,
    /// The file as it is cannot be kept byte for byte.
    Unkept(SkillReason),
    /// The file is not the one of the preview.
    Changed,
    /// A read, a backup or a write did not work.
    File(ReadProblem),
}

/// The file of a skill that an edit touches.
struct Target {
    root: PathBuf,
    rel: String,
}

/// What the file holds and what an apply would write. No `Debug`: it holds texts.
struct Planned {
    current: Vec<u8>,
    plan: Plan,
}

/// A backup or a write that did not work. The file was there a moment before, so the skill is not
/// missing.
const fn failed(problem: ReadProblem) -> EditError {
    EditError::File(match problem {
        ReadProblem::Missing => ReadProblem::Unavailable,
        other => other,
    })
}

impl ExtensionsService {
    /// What `text` would change of the skill `name` of the project of `key`. Nothing is written.
    ///
    /// # Errors
    ///
    /// The text, the project, the skill and its file are judged in that order.
    pub(crate) fn preview(
        &self,
        key: &ProjectKey,
        name: &SkillName,
        text: &str,
    ) -> Result<SkillPreview, EditError> {
        self.checked(text)?;
        let target = self.target(self.root(key)?, name)?;
        let Planned { current, plan } = self.planned(&target, text)?;
        let shown = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        Ok(SkillPreview {
            diff: diff(&shown(&current), &shown(&plan.next)),
            changed: current != plan.next,
            file: plan.rel,
            hash: plan.hash,
            more: 0,
        })
    }

    /// Writes `text` to the skill `name` of the project of `key`, when the file and the text give
    /// the `hash` of a preview.
    ///
    /// # Errors
    ///
    /// As [`Self::preview`], then `Changed`, then those of the backup and the write.
    pub(crate) fn apply(
        &self,
        key: &ProjectKey,
        name: &SkillName,
        text: &str,
        hash: &str,
    ) -> Result<SkillApplied, EditError> {
        self.checked(text)?;
        // The root loads nika's config, so it is taken before the project's lock. The skills are
        // listed under it: another apply's rename would else hide the file from the listing.
        let root = self.root(key)?;
        let lock = self.projects.write_lock(key);
        let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let target = self.target(root, name)?;
        let planned = self.planned(&target, text)?;
        if planned.plan.hash != hash {
            return Err(EditError::Changed);
        }
        if planned.plan.next == planned.current {
            return Ok(SkillApplied {
                written: Vec::new(),
                backup: false,
                notes: Vec::new(),
            });
        }
        self.replace(key, &target, planned)
    }

    /// The backup, one more look at the file, the write and the prune.
    fn replace(
        &self,
        key: &ProjectKey,
        target: &Target,
        planned: Planned,
    ) -> Result<SkillApplied, EditError> {
        let Target { root, rel } = target;
        let set = self
            .files
            .backup(key, rel, &planned.current)
            .map_err(failed)?;
        if self.files.read(root, rel).as_ref() != Ok(&planned.current) {
            // Nothing was written: the set would push a real backup out. It stays if it must.
            let _ = self.files.drop_backup(key, &set);
            return Err(EditError::Changed);
        }
        let mut notes = Vec::new();
        if let Err(problem) = self.files.write(root, rel, &planned.plan.next) {
            self.landed(key, target, &planned, &set, problem)?;
            notes.push("the write reported an error, but the file holds the new text".to_owned());
        }
        if self.files.prune(key, &set).is_err() {
            notes.push("older backups were not removed".to_owned());
        }
        Ok(SkillApplied {
            written: vec![planned.plan.rel],
            backup: true,
            notes,
        })
    }

    /// After a write that failed with `problem`: whether the file holds the new text all the same,
    /// which only an unclear answer can leave. When it holds what it held before, the set of this
    /// apply goes, or a write that keeps failing would push the real backups out. Else it stays.
    fn landed(
        &self,
        key: &ProjectKey,
        target: &Target,
        planned: &Planned,
        set: &str,
        problem: ReadProblem,
    ) -> Result<(), EditError> {
        let unclear = matches!(
            problem,
            ReadProblem::Unavailable
                | ReadProblem::Missing
                | ReadProblem::Refused(FileRefusal::Escaped)
        );
        match self.files.read(&target.root, &target.rel) {
            Ok(now) if unclear && now == planned.plan.next => Ok(()),
            now => {
                if now.as_ref() == Ok(&planned.current) {
                    // Best effort: the answer is the write's in either case.
                    let _ = self.files.drop_backup(key, set);
                }
                Err(failed(problem))
            }
        }
    }

    /// The page's text, before anything is looked at.
    fn checked(&self, text: &str) -> Result<(), EditError> {
        let judged = self.files.judge(&normalized(text));
        check_text(text, judged).map_err(EditError::Text)
    }

    /// The folder of the project of `key`.
    fn root(&self, key: &ProjectKey) -> Result<PathBuf, EditError> {
        self.projects.root(key).ok_or(EditError::NoProject)
    }

    /// The file of the skill, from nika's own listing: no part of its path is the request's.
    fn target(&self, root: PathBuf, name: &SkillName) -> Result<Target, EditError> {
        let folder = self
            .library
            .skills(Some(&root))
            .into_iter()
            .find(|entry| entry.row.plugin.is_none() && entry.row.name == name.as_str())
            .and_then(|entry| entry.folder)
            .ok_or(EditError::NoSkill)?;
        let rel = format!(".claude/skills/{folder}/SKILL.md");
        Ok(Target { root, rel })
    }

    /// The file read once, and what `text` makes of it.
    fn planned(&self, target: &Target, text: &str) -> Result<Planned, EditError> {
        let current =
            self.files
                .read(&target.root, &target.rel)
                .map_err(|problem| match problem {
                    ReadProblem::Missing => EditError::NoSkill,
                    other => EditError::File(other),
                })?;
        let kept =
            std::str::from_utf8(&current).map_err(|_| EditError::Unkept(SkillReason::NotUtf8))?;
        if let Some(reason) = self.files.judge(kept).reason {
            return Err(EditError::Unkept(reason));
        }
        let digest = |bytes: &[u8]| self.files.digest(bytes);
        let plan = plan(target.rel.clone(), &current, text, &digest).map_err(EditError::Text)?;
        // A header is looked for in the first bytes only, and the file's line ends can be longer.
        let written = String::from_utf8_lossy(&plan.next);
        let written = written.strip_prefix('\u{feff}').unwrap_or(&written);
        if !self.files.judge(written).has_description {
            return Err(EditError::Text(TextProblem::NoDescription));
        }
        Ok(Planned { current, plan })
    }
}
