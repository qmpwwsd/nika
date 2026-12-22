//! What a folder's `.git` holds, read from disk (rule 4, decision D-17).

use std::fs;
use std::path::Path;

use nika_platform::fsrules::{NameRules, is_network_path};
use nika_platform::safe_read::{is_real_dir, read_bounded};
use nika_platform::user::Owner;

use crate::features::index::domain::folders::{GitEntry, GitRead, normalized};

/// The most bytes of a `.git` or a `commondir` file.
const GIT_TEXT_MAX: u64 = 4096;

/// Reads `.git` as the OS sees it. Neither a `.git` that is a link nor a file over
/// [`GIT_TEXT_MAX`] is read.
pub(crate) struct OsGit {
    owner: Owner,
}

impl OsGit {
    /// Reads the files of `owner` only.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Task 7 of E3.1 (the session list) is the first caller"
        )
    )]
    pub(crate) fn new(owner: Owner) -> Self {
        Self { owner }
    }

    fn text(&self, path: &Path) -> Option<String> {
        let bytes = read_bounded(path, GIT_TEXT_MAX, &self.owner).ok()?;
        String::from_utf8(bytes).ok()
    }

    /// The `.git` of `dir` that is not a folder.
    fn git_file(&self, dir: &Path, path: &Path) -> GitEntry {
        let gitdir = self.text(path).as_deref().and_then(gitdir_of);
        let commondir = gitdir.as_deref().and_then(|gitdir| {
            let admin = normalized(&dir.join(gitdir));
            let text = self.text(&admin.join("commondir"))?;
            Some(text.trim().to_owned()).filter(|text| !text.is_empty())
        });
        GitEntry::File { gitdir, commondir }
    }
}

impl GitRead for OsGit {
    fn exists(&self, dir: &Path) -> bool {
        !on_a_network(dir, NameRules::HOST) && fs::metadata(dir).is_ok()
    }

    fn git(&self, dir: &Path) -> GitEntry {
        if on_a_network(dir, NameRules::HOST) {
            return GitEntry::None;
        }
        let path = dir.join(".git");
        if is_real_dir(&path) {
            GitEntry::Folder
        } else if fs::symlink_metadata(&path).is_ok() {
            self.git_file(dir, &path)
        } else {
            GitEntry::None
        }
    }
}

/// The value of the `gitdir:` line.
fn gitdir_of(text: &str) -> Option<String> {
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:"))?
        .trim();
    Some(value.to_owned()).filter(|value| !value.is_empty())
}

/// `path` names another machine, so it is not looked at: Windows logs in to that machine to look,
/// and hands it the user's password hash.
fn on_a_network(path: &Path, rules: NameRules) -> bool {
    path.to_str()
        .is_some_and(|text| is_network_path(&text.replace('/', r"\"), rules))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;

    use super::*;
    use crate::features::index::domain::folders::{Place, place_of};

    /// [`place_of`] on the real disk, or a panic after 5 s.
    fn read_place(cwd: &Path) -> Place {
        let cwd = cwd.to_str().unwrap().to_owned();
        let (tell, answer) = mpsc::channel();
        thread::spawn(move || {
            let git = OsGit::new(current_owner().unwrap());
            tell.send(place_of(Some(&cwd), &git)).unwrap();
        });
        answer.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    /// `main`, a repository with the linked worktree `wt`, whose `.git` file says `gitdir`.
    fn repository_with_worktree(temp: &Path, gitdir: &str) -> PathBuf {
        let admin = temp.join("main").join(".git").join("worktrees").join("wt");
        fs::create_dir_all(&admin).unwrap();
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        let worktree = temp.join("wt");
        fs::create_dir_all(worktree.join("src")).unwrap();
        fs::write(worktree.join(".git"), gitdir).unwrap();
        worktree
    }

    fn own_root(dir: &Path) -> Place {
        Place {
            root: Some(dir.to_path_buf()),
            label: dir.file_name().unwrap().to_str().unwrap().to_owned(),
            worktree: None,
        }
    }

    fn main_as_wt(temp: &Path) -> Place {
        Place {
            root: Some(temp.join("main")),
            label: "main".to_owned(),
            worktree: Some("wt".to_owned()),
        }
    }

    #[test]
    fn pos_a_checkout_and_a_worktree_are_read_from_disk() {
        let temp = TempDir::new().unwrap();
        let worktree = repository_with_worktree(temp.path(), "gitdir: ../main/.git/worktrees/wt\n");

        assert_eq!(read_place(&worktree.join("src")), main_as_wt(temp.path()));
        let main = temp.path().join("main");
        assert_eq!(read_place(&main.join("src").join("gone")), own_root(&main));
    }

    #[test]
    fn neg_a_padded_or_linked_git_file_is_no_repository() {
        let temp = TempDir::new().unwrap();
        let line = "gitdir: ../main/.git/worktrees/wt\n";
        repository_with_worktree(temp.path(), line);

        let padded = temp.path().join("padded");
        fs::create_dir(&padded).unwrap();
        fs::write(padded.join(".git"), " ".repeat(1 << 20) + "\n" + line).unwrap();
        assert_eq!(read_place(&padded), own_root(&padded));

        let twice = temp.path().join("twice");
        fs::create_dir(&twice).unwrap();
        fs::hard_link(temp.path().join("wt").join(".git"), twice.join(".git")).unwrap();
        assert_eq!(read_place(&twice), own_root(&twice));

        #[cfg(unix)]
        {
            let linked = temp.path().join("linked");
            fs::create_dir(&linked).unwrap();
            let target = temp.path().join("wt").join(".git");
            std::os::unix::fs::symlink(target, linked.join(".git")).unwrap();
            assert_eq!(read_place(&linked), own_root(&linked));
        }
    }

    #[cfg(windows)]
    #[test]
    fn pos_windows_paths_fold_the_same_way() {
        let temp = TempDir::new().unwrap();
        let admin = temp.path().join("main/.git/worktrees/wt");
        let admin = admin.to_str().unwrap().replace('\\', "/");
        let worktree = repository_with_worktree(temp.path(), &format!("gitdir: {admin}\n"));

        assert_eq!(read_place(&worktree.join("src")), main_as_wt(temp.path()));
    }

    #[test]
    fn neg_a_path_on_another_machine_is_told_apart_by_its_text() {
        for path in [r"\\localhost\c$\w", "//localhost/c$/w", r"\\?\UNC\srv\x"] {
            assert!(on_a_network(Path::new(path), NameRules::Windows), "{path}");
        }
        assert!(!on_a_network(Path::new(r"C:\w"), NameRules::Windows));
        assert!(!on_a_network(Path::new("//localhost/c$"), NameRules::Unix));
    }
}
