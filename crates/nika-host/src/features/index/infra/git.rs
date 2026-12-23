//! What a folder's `.git` holds, read from disk (rule 4, decision D-17).

use std::fs;
use std::path::{Path, PathBuf};

use nika_kernel::ids::ProjectKey;
use nika_platform::fsrules::{NameRules, is_drive_path};
use nika_platform::paths::{project_key_for, project_key_of_text};
use nika_platform::safe_read::{is_real_dir, read_bounded};
use nika_platform::user::Owner;

use crate::features::index::domain::folders::{GitEntry, GitRead, normalized};

/// The most bytes of a `.git` or a `commondir` file.
const GIT_TEXT_MAX: u64 = 4096;

/// The calls [`OsGit`] makes to the disk.
pub(crate) trait Disk: Send + Sync {
    /// Whether something is at `path`, a link followed.
    fn exists(&self, path: &Path) -> bool;

    /// Whether `path` is a folder and no link.
    fn is_real_dir(&self, path: &Path) -> bool;

    /// Whether something is at `path`, a link not followed.
    fn is_there(&self, path: &Path) -> bool;

    /// The bytes of the file at `path`, if it is one to read.
    fn read(&self, path: &Path) -> Option<Vec<u8>>;
}

/// The disk of this machine. It reads the files of `owner` only, none that is a link and none over
/// [`GIT_TEXT_MAX`].
pub(crate) struct OsDisk {
    owner: Owner,
}

impl Disk for OsDisk {
    fn exists(&self, path: &Path) -> bool {
        fs::metadata(path).is_ok()
    }

    fn is_real_dir(&self, path: &Path) -> bool {
        is_real_dir(path)
    }

    fn is_there(&self, path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok()
    }

    fn read(&self, path: &Path) -> Option<Vec<u8>> {
        read_bounded(path, GIT_TEXT_MAX, &self.owner).ok()
    }
}

/// Reads `.git` as the OS sees it. The disk is asked about no path that [`Self::may_touch`]
/// refuses.
pub(crate) struct OsGit<D = OsDisk> {
    disk: D,
    rules: NameRules,
}

impl OsGit {
    /// Reads the files of `owner` only.
    pub(crate) fn new(owner: Owner) -> Self {
        Self {
            disk: OsDisk { owner },
            rules: NameRules::HOST,
        }
    }
}

impl<D: Disk> OsGit<D> {
    /// The disk may be asked about `path`: it is on a drive of this machine. Windows logs in to
    /// another machine to look there, and hands it the user's password hash. A link inside a path
    /// that passes still leads where it points, a share too (ruling T6-c).
    fn may_touch(&self, path: &Path) -> bool {
        is_drive_path(&path.to_string_lossy(), self.rules)
    }

    /// The folder that `value`, a text of a `.git` or a `commondir` file, names from `base`, if the
    /// disk may be asked about it. A `value` that starts with a slash must pass as it is written:
    /// how it joins to `base` depends on the OS.
    fn follow(&self, base: &Path, value: &str) -> Option<PathBuf> {
        if value.starts_with(['/', '\\']) && !is_drive_path(value, self.rules) {
            return None;
        }
        let folder = normalized(&base.join(value));
        self.may_touch(&folder).then_some(folder)
    }

    fn text(&self, path: &Path) -> Option<String> {
        if !self.may_touch(path) {
            return None;
        }
        String::from_utf8(self.disk.read(path)?).ok()
    }

    /// The `.git` of `dir` that is not a folder. One whose `commondir` names a repository nika may
    /// not look at counts as none.
    fn git_file(&self, dir: &Path, path: &Path) -> GitEntry {
        let gitdir = self.text(path).as_deref().and_then(gitdir_of);
        let admin = gitdir
            .as_deref()
            .and_then(|gitdir| self.follow(dir, gitdir));
        let commondir = admin.as_ref().and_then(|admin| {
            let text = self.text(&admin.join("commondir"))?;
            Some(text.trim().to_owned()).filter(|text| !text.is_empty())
        });
        if let (Some(admin), Some(commondir)) = (&admin, &commondir)
            && self.follow(admin, commondir).is_none()
        {
            return GitEntry::None;
        }
        GitEntry::File { gitdir, commondir }
    }
}

impl<D: Disk> GitRead for OsGit<D> {
    fn exists(&self, dir: &Path) -> bool {
        self.may_touch(dir) && self.disk.exists(dir)
    }

    fn git(&self, dir: &Path) -> GitEntry {
        if !self.may_touch(dir) {
            return GitEntry::None;
        }
        let path = dir.join(".git");
        if self.disk.is_real_dir(&path) {
            GitEntry::Folder
        } else if self.disk.is_there(&path) {
            self.git_file(dir, &path)
        } else {
            GitEntry::None
        }
    }

    fn key(&self, root: Option<&Path>) -> ProjectKey {
        match root {
            // A root that is not UTF-8 has no real-path key; its lossy text still gives one.
            Some(root) => project_key_for(root)
                .unwrap_or_else(|_| project_key_of_text(&root.to_string_lossy())),
            None => project_key_of_text(""),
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::{Mutex, mpsc};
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

    #[test]
    fn pos_the_key_of_a_folder_is_the_projects_key_of_its_root() {
        let git = OsGit::new(current_owner().unwrap());
        let root = Path::new("/w/demo");

        assert_eq!(git.key(Some(root)), project_key_for(root).unwrap());
        assert_eq!(git.key(None), project_key_of_text(""));
    }

    #[test]
    fn neg_two_folders_do_not_share_a_key() {
        let git = OsGit::new(current_owner().unwrap());

        let one = git.key(Some(Path::new("/w/demo")));

        assert_ne!(one, git.key(Some(Path::new("/w/demo-2"))));
        assert_ne!(one, git.key(None));
    }

    fn own_root(dir: &Path) -> Place {
        Place {
            key: project_key_for(dir).unwrap(),
            root: Some(dir.to_path_buf()),
            label: dir.file_name().unwrap().to_str().unwrap().to_owned(),
            worktree: None,
        }
    }

    fn main_as_wt(temp: &Path) -> Place {
        Place {
            key: project_key_for(&temp.join("main")).unwrap(),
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

    /// A linked worktree `wt` whose `commondir` is what `make` puts at its place.
    fn worktree_with_commondir(temp: &Path, make: impl FnOnce(&Path)) -> PathBuf {
        let worktree = repository_with_worktree(temp, "gitdir: ../main/.git/worktrees/wt\n");
        let commondir = temp.join("main/.git/worktrees/wt/commondir");
        fs::remove_file(&commondir).unwrap();
        make(&commondir);
        worktree
    }

    #[test]
    fn neg_an_oversize_commondir_is_not_read() {
        let temp = TempDir::new().unwrap();
        let worktree = worktree_with_commondir(temp.path(), |commondir| {
            fs::write(commondir, "../..\n".repeat(2_000)).unwrap();
        });

        // Without it the folder is its own root, as a submodule is.
        assert_eq!(read_place(&worktree), own_root(&worktree));
    }

    // Windows has no FIFO.
    #[cfg(unix)]
    #[test]
    fn neg_a_commondir_that_is_a_fifo_does_not_block() {
        let temp = TempDir::new().unwrap();
        let worktree = worktree_with_commondir(temp.path(), |commondir| {
            let made = std::process::Command::new("mkfifo")
                .arg(commondir)
                .status()
                .unwrap();
            assert!(made.success(), "mkfifo: {made:?}");
        });

        // `read_place` panics after 5 s, so a read that waits for a writer fails here.
        assert_eq!(read_place(&worktree), own_root(&worktree));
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

    /// A folder on another machine, in each spelling that must not reach the disk.
    const ELSEWHERE: [&str; 4] = [
        r"\\srv\x",
        "//srv/x",
        r"\??\UNC\srv\x",
        "//?/C:/../UNC/srv/x",
    ];

    /// A disk where every `.git` is a file that says `gitdir`, and every `commondir` says
    /// `commondir`. It notes what it is asked.
    struct FakeDisk {
        gitdir: String,
        commondir: String,
        asked: Mutex<Vec<String>>,
    }

    impl FakeDisk {
        fn note(&self, path: &Path) {
            let path = path.to_str().unwrap().to_owned();
            self.asked.lock().unwrap().push(path);
        }
    }

    impl Disk for FakeDisk {
        fn exists(&self, path: &Path) -> bool {
            self.note(path);
            true
        }

        fn is_real_dir(&self, path: &Path) -> bool {
            self.note(path);
            false
        }

        fn is_there(&self, path: &Path) -> bool {
            self.note(path);
            true
        }

        fn read(&self, path: &Path) -> Option<Vec<u8>> {
            self.note(path);
            let text = if path.ends_with("commondir") {
                self.commondir.clone()
            } else {
                format!("gitdir: {}\n", self.gitdir)
            };
            Some(text.into_bytes())
        }
    }

    /// [`OsGit`] with the rules of Windows over a [`FakeDisk`], on any OS.
    fn windows_git(gitdir: &str, commondir: &str) -> OsGit<FakeDisk> {
        OsGit {
            disk: FakeDisk {
                gitdir: gitdir.to_owned(),
                commondir: commondir.to_owned(),
                asked: Mutex::default(),
            },
            rules: NameRules::Windows,
        }
    }

    fn asked(git: &OsGit<FakeDisk>) -> Vec<String> {
        git.disk.asked.lock().unwrap().clone()
    }

    const ADMIN: &str = "C:/w/main/.git/worktrees/wt";

    #[test]
    fn pos_drive_paths_are_read() {
        let git = windows_git(ADMIN, "../..");

        assert!(git.exists(Path::new(r"C:\w\wt")));
        assert_eq!(
            git.git(Path::new(r"C:\w\wt")),
            GitEntry::File {
                gitdir: Some(ADMIN.to_owned()),
                commondir: Some("../..".to_owned()),
            }
        );
        assert!(asked(&git).iter().any(|path| path.ends_with("commondir")));
    }

    #[test]
    fn neg_a_folder_on_another_machine_is_not_asked_about() {
        for dir in ELSEWHERE {
            let git = windows_git(ADMIN, "../..");

            assert!(!git.exists(Path::new(dir)), "{dir}");
            assert_eq!(git.git(Path::new(dir)), GitEntry::None, "{dir}");
            assert_eq!(asked(&git), Vec::<String>::new(), "{dir}");
        }
    }

    #[test]
    fn neg_a_file_on_another_machine_is_not_read() {
        for dir in ELSEWHERE {
            let git = windows_git(ADMIN, "../..");

            assert_eq!(git.text(&Path::new(dir).join("commondir")), None, "{dir}");
            assert_eq!(asked(&git), Vec::<String>::new(), "{dir}");
        }
    }

    #[test]
    fn neg_a_gitdir_on_another_machine_gives_no_commondir() {
        for gitdir in ELSEWHERE {
            let git = windows_git(gitdir, "../..");

            assert_eq!(
                git.git(Path::new(r"C:\w\wt")),
                GitEntry::File {
                    gitdir: Some(gitdir.to_owned()),
                    commondir: None,
                },
                "{gitdir}"
            );
            let asked = asked(&git);
            assert!(!asked.iter().any(|path| path.contains("srv")), "{asked:?}");
        }
    }

    #[test]
    fn neg_a_commondir_on_another_machine_is_no_repository() {
        for commondir in ELSEWHERE {
            let git = windows_git(ADMIN, commondir);

            assert_eq!(
                git.git(Path::new(r"C:\w\wt")),
                GitEntry::None,
                "{commondir}"
            );
            let asked = asked(&git);
            assert!(!asked.iter().any(|path| path.contains("srv")), "{asked:?}");
        }
    }

    #[test]
    fn neg_a_folder_is_not_followed_from_one_on_another_machine() {
        let git = windows_git(ADMIN, "../..");

        for base in ELSEWHERE {
            assert_eq!(git.follow(Path::new(base), "sub"), None, "{base}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn neg_a_windows_git_file_with_a_unc_gitdir_is_not_followed() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("unc");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join(".git"),
            "gitdir: \\\\localhost\\nika-no-share\\x\n",
        )
        .unwrap();

        assert_eq!(read_place(&dir), own_root(&dir));
    }
}
