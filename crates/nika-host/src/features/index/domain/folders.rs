//! Which project a folder belongs to, without running git (0.x `collect/projects.js`).

use std::path::{Component, Path, PathBuf};

use nika_kernel::ids::ProjectKey;

/// The label of a session whose folder nika does not know.
const UNKNOWN: &str = "(unknown)";

/// The most bytes of a folder that is climbed. Each step of the climb copies the path, so the
/// work grows with the square of its length, and the text is an agent's.
pub(crate) const CWD_MAX: usize = 4096;

/// What a folder's `.git` is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GitEntry {
    /// There is none.
    None,
    /// The folder of a repository.
    Folder,
    /// A file that points to the repository's folder, as a linked worktree and a submodule have.
    File {
        /// The `gitdir:` value; `None` when the text cannot be read or has none.
        gitdir: Option<String>,
        /// The `commondir` file of that folder, which only a linked worktree has.
        commondir: Option<String>,
    },
}

/// Reads what [`place_of`] asks of the disk.
pub(crate) trait GitRead: Send + Sync {
    /// Whether `dir` is there.
    fn exists(&self, dir: &Path) -> bool;

    /// The `.git` of `dir`.
    fn git(&self, dir: &Path) -> GitEntry;

    /// The group key of the folder `root`, or the one of no folder. It reads nothing.
    fn key(&self, root: Option<&Path>) -> ProjectKey;
}

/// The project a folder belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// The group key of `root`.
    pub(crate) key: ProjectKey,
    /// The project's folder; `None` when the session has no folder.
    pub(crate) root: Option<PathBuf>,
    /// The name of that folder.
    pub(crate) label: String,
    /// The name of the worktree, for a folder in a linked one.
    pub(crate) worktree: Option<String>,
}

/// The project of `cwd`: the repository found by climbing from it to the first `.git`, a linked
/// worktree counting as its main repository, or else `cwd` itself. A `cwd` that is missing, empty
/// or relative is unknown. One over [`CWD_MAX`] is its own root and nothing is read for it.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Task 8 of E3.1 (the index service) is the first caller"
    )
)]
pub(crate) fn place_of(cwd: Option<&str>, git: &dyn GitRead) -> Place {
    let Some(start) = cwd.map(Path::new).filter(|path| path.has_root()) else {
        return Place {
            key: git.key(None),
            root: None,
            label: UNKNOWN.to_owned(),
            worktree: None,
        };
    };
    // Before `normalized`: a long text is given back as it is.
    if start.as_os_str().len() > CWD_MAX {
        return Place {
            key: git.key(Some(start)),
            label: name_of(start),
            root: Some(start.to_path_buf()),
            worktree: None,
        };
    }
    let start = normalized(start);
    let found = start.ancestors().find_map(|dir| repository_at(dir, git));
    let (root, mut worktree) = found.unwrap_or_else(|| (start.clone(), None));
    if worktree.is_none() && !git.exists(&start) {
        worktree = claude_worktree(&start, &root);
    }
    Place {
        key: git.key(Some(&root)),
        label: name_of(&root),
        root: Some(root),
        worktree,
    }
}

/// The repository that the `.git` of `dir` names, with the worktree's name when `dir` is a linked
/// worktree of it. A `.git` file without a `gitdir` names none.
fn repository_at(dir: &Path, git: &dyn GitRead) -> Option<(PathBuf, Option<String>)> {
    let (gitdir, commondir) = match git.git(dir) {
        GitEntry::None => return None,
        GitEntry::Folder => return Some((dir.to_path_buf(), None)),
        GitEntry::File { gitdir, commondir } => (gitdir?, commondir),
    };
    // No `commondir`: a submodule, whose working folder is the repository.
    let Some(commondir) = commondir else {
        return Some((dir.to_path_buf(), None));
    };
    let mut root = normalized(&dir.join(gitdir).join(commondir));
    if root.file_name().is_some_and(|name| name == ".git") {
        root.pop();
    }
    let worktree = (root != dir).then(|| name_of(dir));
    Some((root, worktree))
}

/// The name of a Claude worktree, for a path at or below `<root>/.claude/worktrees/<name>`.
fn claude_worktree(path: &Path, root: &Path) -> Option<String> {
    let mut below = path
        .strip_prefix(root.join(".claude").join("worktrees"))
        .ok()?
        .components();
    let name = below.next()?.as_os_str().to_str()?;
    Some(name.to_owned())
}

/// The last part of `path`, or all of it when it ends in none.
fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// `path` without its `.` and `..` parts, by its text alone.
pub(crate) fn normalized(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// `path` with every character that is not an ASCII letter or digit as `-`: the name Claude gives
/// a project's folders. One `-` per UTF-16 unit, as its `replace` over a string gives.
pub(crate) fn slug(path: &str) -> String {
    path.chars()
        .flat_map(|c| {
            let kept = if c.is_ascii_alphanumeric() { c } else { '-' };
            std::iter::repeat_n(kept, c.len_utf16())
        })
        .collect()
}

/// The project of a scratchpad folder: the one of `roots` whose slug is the first part of `cwd`
/// below `temp_root`. Slugs are lossy, so two different roots with that slug give `None`.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Task 8 of E3.1 (the index service) is the first caller"
    )
)]
pub(crate) fn fold_scratchpad(cwd: &Path, temp_root: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let cwd = normalized(cwd);
    let below = cwd.strip_prefix(temp_root).ok()?;
    let first = below.components().next()?.as_os_str().to_str()?;
    let mut matching = roots
        .iter()
        .filter(|root| root.to_str().is_some_and(|text| slug(text) == first));
    let found = matching.next()?;
    matching.all(|other| other == found).then(|| found.clone())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    use super::*;

    #[derive(Default)]
    struct FakeGit {
        entries: HashMap<PathBuf, GitEntry>,
        gone: Vec<PathBuf>,
    }

    impl FakeGit {
        fn with(entries: &[(&str, GitEntry)]) -> Self {
            let entries = entries
                .iter()
                .map(|(dir, entry)| (PathBuf::from(dir), entry.clone()))
                .collect();
            Self {
                entries,
                gone: Vec::new(),
            }
        }
    }

    impl GitRead for FakeGit {
        fn exists(&self, dir: &Path) -> bool {
            !self.gone.iter().any(|gone| dir.starts_with(gone))
        }

        fn git(&self, dir: &Path) -> GitEntry {
            self.entries.get(dir).cloned().unwrap_or(GitEntry::None)
        }

        fn key(&self, root: Option<&Path>) -> ProjectKey {
            fake_key(root)
        }
    }

    /// A key that differs for each of the few roots used here.
    fn fake_key(root: Option<&Path>) -> ProjectKey {
        let text = root.map_or_else(Default::default, Path::to_string_lossy);
        let digest = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
            (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        ProjectKey::from_digest(digest.to_be_bytes())
    }

    fn file(gitdir: &str, commondir: Option<&str>) -> GitEntry {
        GitEntry::File {
            gitdir: Some(gitdir.to_owned()),
            commondir: commondir.map(str::to_owned),
        }
    }

    fn place(root: &str, label: &str, worktree: Option<&str>) -> Place {
        Place {
            key: fake_key(Some(Path::new(root))),
            root: Some(PathBuf::from(root)),
            label: label.to_owned(),
            worktree: worktree.map(str::to_owned),
        }
    }

    #[test]
    fn pos_a_checkout_and_its_subfolders_are_one_root() {
        let git = FakeGit::with(&[("/w/demo", GitEntry::Folder)]);

        for cwd in ["/w/demo", "/w/demo/", "/w/demo/src/deep", "/w/demo/src/.."] {
            assert_eq!(
                place_of(Some(cwd), &git),
                place("/w/demo", "demo", None),
                "{cwd}"
            );
        }
    }

    #[test]
    fn pos_a_linked_worktree_folds_under_the_main_repository_with_its_name() {
        for gitdir in ["/w/demo/.git/worktrees/wt", "../demo/.git/worktrees/wt"] {
            let git = FakeGit::with(&[("/w/wt", file(gitdir, Some("../..")))]);

            assert_eq!(
                place_of(Some("/w/wt/src"), &git),
                place("/w/demo", "demo", Some("wt")),
                "{gitdir}"
            );
        }
    }

    #[test]
    fn pos_a_bare_repository_is_the_root_of_its_worktree() {
        let gitdir = "/w/demo.git/worktrees/wt";
        let git = FakeGit::with(&[("/w/wt", file(gitdir, Some("../..")))]);

        assert_eq!(
            place_of(Some("/w/wt"), &git),
            place("/w/demo.git", "demo.git", Some("wt"))
        );
    }

    #[test]
    fn pos_a_submodule_is_its_own_root() {
        let git = FakeGit::with(&[
            ("/w/demo", GitEntry::Folder),
            ("/w/demo/lib", file("../.git/modules/lib", None)),
        ]);

        assert_eq!(
            place_of(Some("/w/demo/lib/src"), &git),
            place("/w/demo/lib", "lib", None)
        );
    }

    #[test]
    fn neg_a_git_file_without_a_gitdir_is_climbed_past() {
        let empty = GitEntry::File {
            gitdir: None,
            commondir: None,
        };
        let git = FakeGit::with(&[("/w/demo", GitEntry::Folder), ("/w/demo/sub", empty)]);

        assert_eq!(
            place_of(Some("/w/demo/sub"), &git),
            place("/w/demo", "demo", None)
        );
    }

    #[test]
    fn pos_a_deleted_folder_climbs_and_a_claude_worktree_keeps_its_name() {
        let mut git = FakeGit::with(&[("/w/demo", GitEntry::Folder)]);
        git.gone = vec![PathBuf::from("/w/demo/.claude/worktrees/fix")];

        for cwd in [
            "/w/demo/.claude/worktrees/fix",
            "/w/demo/.claude/worktrees/fix/src",
        ] {
            assert_eq!(
                place_of(Some(cwd), &git),
                place("/w/demo", "demo", Some("fix")),
                "{cwd}"
            );
        }
    }

    #[test]
    fn neg_only_a_gone_claude_worktree_is_given_a_name() {
        let mut git = FakeGit::with(&[("/w/demo", GitEntry::Folder)]);
        let here = "/w/demo/.claude/worktrees/fix";
        assert_eq!(
            place_of(Some(here), &git),
            place("/w/demo", "demo", None),
            "it is there"
        );

        git.gone = vec![PathBuf::from("/w/demo/old")];
        assert_eq!(
            place_of(Some("/w/demo/old/worktrees/fix"), &git),
            place("/w/demo", "demo", None)
        );
    }

    #[test]
    fn neg_a_folder_without_a_repository_is_its_own_root_and_no_folder_is_unknown() {
        let git = FakeGit::default();

        assert_eq!(
            place_of(Some("/w/plain"), &git),
            place("/w/plain", "plain", None)
        );
        for cwd in [None, Some(""), Some("w/relative")] {
            let unknown = Place {
                key: fake_key(None),
                root: None,
                label: "(unknown)".to_owned(),
                worktree: None,
            };
            assert_eq!(place_of(cwd, &git), unknown, "{cwd:?}");
        }
    }

    #[test]
    fn pos_a_slug_keeps_only_ascii_letters_and_digits() {
        assert_eq!(slug("/a/b_c.d é1"), "-a-b-c-d--1");
    }

    #[test]
    fn pos_a_slug_has_one_dash_for_each_utf16_unit() {
        assert_eq!(slug("a\u{1f600}b"), "a--b");
    }

    /// A port that must not be asked.
    struct NoDisk;

    impl GitRead for NoDisk {
        fn exists(&self, dir: &Path) -> bool {
            panic!("exists was asked of {} bytes", dir.as_os_str().len());
        }

        fn git(&self, dir: &Path) -> GitEntry {
            panic!("git was asked of {} bytes", dir.as_os_str().len());
        }

        // A key is made of the text alone: no disk read.
        fn key(&self, root: Option<&Path>) -> ProjectKey {
            fake_key(root)
        }
    }

    /// A folder of `len` bytes below `/w/demo`.
    fn long_cwd(len: usize) -> String {
        let below = "/w/demo/";
        format!("{below}{}", "a".repeat(len - below.len()))
    }

    #[test]
    fn pos_a_folder_of_4096_bytes_still_climbs() {
        let git = FakeGit::with(&[("/w/demo", GitEntry::Folder)]);

        assert_eq!(
            place_of(Some(&long_cwd(4096)), &git),
            place("/w/demo", "demo", None)
        );
    }

    #[test]
    fn neg_a_folder_over_4096_bytes_is_its_own_root_and_the_disk_is_not_asked() {
        let cwd = long_cwd(4097);

        assert_eq!(
            place_of(Some(&cwd), &NoDisk),
            place(&cwd, &"a".repeat(4089), None)
        );
    }

    fn roots(all: &[&str]) -> Vec<PathBuf> {
        all.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn pos_a_scratchpad_folder_folds_into_the_one_project_with_its_slug() {
        let cwd = Path::new("/t/tmp/-w-demo/s1/scratchpad/wt");
        let temp = Path::new("/t/tmp");

        for all in [
            roots(&["/w/other", "/w/demo"]),
            roots(&["/w/demo", "/w/demo"]),
        ] {
            assert_eq!(
                fold_scratchpad(cwd, temp, &all),
                Some(PathBuf::from("/w/demo")),
                "{all:?}"
            );
        }
    }

    #[test]
    fn neg_two_projects_with_one_slug_take_no_scratchpad_folder() {
        let all = roots(&["/a/b-c", "/a/b/c"]);

        assert_eq!(
            fold_scratchpad(Path::new("/t/tmp/-a-b-c/s1"), Path::new("/t/tmp"), &all),
            None
        );
    }

    #[test]
    fn neg_a_folder_outside_the_temp_root_is_no_scratchpad_folder() {
        let all = roots(&["/w/demo"]);

        for cwd in [
            "/t/tmp",
            "/t/other/-w-demo",
            "/t/tmp/../other/-w-demo",
            "/t/tmp/-w-gone/s1",
        ] {
            assert_eq!(
                fold_scratchpad(Path::new(cwd), Path::new("/t/tmp"), &all),
                None,
                "{cwd}"
            );
        }
    }
}
