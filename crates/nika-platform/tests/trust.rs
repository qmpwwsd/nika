//! The trusted chain (S12) against real folders.
//!
//! The trees are built under `CARGO_TARGET_TMPDIR`, never under the system temp folder: that one
//! is a sticky, world-writable `/tmp` on Linux and is rightly untrusted. The tests check first
//! that the folder they build in is trusted, so a machine whose checkout is not (a group-writable
//! parent) fails there, with the folder named, and not in a test that then says nothing.
//!
//! The tests of the Windows check are in `src/trust/tests.rs`, where the helper that changes a
//! DACL is at hand.

/// The tests of the Unix check. A test names the first untrusted entry it expects, so none can
/// pass because of some other folder above the tree.
#[cfg(unix)]
#[cfg(test)]
mod trust {
    use std::fs::{self, DirBuilder, Permissions};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    use nika_platform::trust::{Untrusted, trusted_chain};
    use nika_platform::user::{Owner, current_owner};

    /// A private tree under cargo's target tmp folder, removed on drop. Its path is the real one.
    struct Tree {
        root: PathBuf,
    }

    impl Tree {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
            fs::create_dir_all(base).unwrap();
            let name = format!(
                "trust-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let root = base.join(name);
            DirBuilder::new().mode(0o700).create(&root).unwrap();
            let root = fs::canonicalize(&root).unwrap();
            assert_eq!(
                trusted_chain(&root, &me()),
                Ok(()),
                "the folder the tests build in is not trusted on this machine: {}",
                root.display()
            );
            Self { root }
        }

        /// The folder `below` the root, made with its parents, private to the user.
        fn dir(&self, below: &str) -> PathBuf {
            let path = self.root.join(below);
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&path)
                .unwrap();
            path
        }

        /// The file `below` the root, with its folder made, mode 0700.
        fn file(&self, below: &str) -> PathBuf {
            let path = self.root.join(below);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"x").unwrap();
            fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
            path
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            // A folder made unreadable by a test must not stay behind.
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn me() -> Owner {
        current_owner().unwrap()
    }

    fn uid() -> u32 {
        let Owner::Uid(uid) = me() else {
            unreachable!("a Unix owner is a user id");
        };
        uid
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn pos_trusted_chain_of_a_private_temp_tree() {
        let tree = Tree::new();
        let dir = tree.dir("a/b");
        let file = tree.file("a/b/nika");
        assert_eq!(trusted_chain(&tree.root, &me()), Ok(()));
        assert_eq!(trusted_chain(&dir, &me()), Ok(()));
        assert_eq!(trusted_chain(&file, &me()), Ok(()));
        // Readable and executable by others is fine: only writing matters.
        set_mode(&file, 0o755);
        assert_eq!(trusted_chain(&file, &me()), Ok(()));
    }

    #[test]
    fn neg_group_or_world_writable_folder_breaks_the_chain() {
        // World, both, and sticky with world write (a `/tmp`).
        for mode in [0o707, 0o702, 0o777, 0o1777] {
            let tree = Tree::new();
            let middle = tree.dir("a/b");
            let file = tree.file("a/b/c/nika");
            set_mode(&middle, mode);
            let want = Err(Untrusted::Folder(middle.clone()));
            assert_eq!(trusted_chain(&file, &me()), want, "mode {mode:o}");
            assert_eq!(trusted_chain(&middle, &me()), want, "mode {mode:o}");
        }
    }

    /// Off Linux, a folder its group can write is refused whatever the group is.
    #[cfg(not(target_os = "linux"))]
    #[test]
    fn neg_group_writable_folder_breaks_the_chain() {
        for mode in [0o770, 0o720] {
            let tree = Tree::new();
            let middle = tree.dir("a/b");
            let file = tree.file("a/b/c/nika");
            set_mode(&middle, mode);
            let want = Err(Untrusted::Folder(middle.clone()));
            assert_eq!(trusted_chain(&file, &me()), want, "mode {mode:o}");
            assert_eq!(trusted_chain(&middle, &me()), want, "mode {mode:o}");
        }
    }

    /// On Linux a folder that the user's own primary group can also write is trusted (R-35).
    #[cfg(target_os = "linux")]
    #[test]
    fn pos_folder_the_primary_group_can_write_is_trusted() {
        for mode in [0o770, 0o720] {
            let tree = Tree::new();
            let middle = tree.dir("a/b");
            let file = tree.file("a/b/c/nika");
            set_mode(&middle, mode);
            let why = format!(
                "mode {mode:o}; this needs the folder's group ({}) to be the group of this \
                 process, which a set-group-id parent would change",
                fs::metadata(&middle).unwrap().gid()
            );
            assert_eq!(trusted_chain(&file, &me()), Ok(()), "{why}");
            assert_eq!(trusted_chain(&middle, &me()), Ok(()), "{why}");
        }
    }

    /// The group rule is for folders only (R-35).
    #[cfg(target_os = "linux")]
    #[test]
    fn neg_file_the_primary_group_can_write_breaks_the_chain() {
        for mode in [0o770, 0o720] {
            let tree = Tree::new();
            let file = tree.file("a/nika");
            set_mode(&file, mode);
            assert_eq!(
                trusted_chain(&file, &me()),
                Err(Untrusted::Folder(file.clone())),
                "mode {mode:o}"
            );
        }
    }

    #[test]
    fn neg_group_or_world_writable_file_breaks_the_chain() {
        for mode in [0o770, 0o707, 0o664, 0o666] {
            let tree = Tree::new();
            let file = tree.file("a/nika");
            set_mode(&file, mode);
            assert_eq!(
                trusted_chain(&file, &me()),
                Err(Untrusted::Folder(file.clone())),
                "mode {mode:o}"
            );
        }
    }

    #[test]
    fn neg_the_first_untrusted_folder_from_the_root_is_named() {
        let tree = Tree::new();
        let upper = tree.dir("a");
        let lower = tree.dir("a/b");
        let file = tree.file("a/b/nika");
        set_mode(&upper, 0o777);
        set_mode(&lower, 0o777);
        assert_eq!(trusted_chain(&file, &me()), Err(Untrusted::Folder(upper)));
    }

    #[test]
    fn neg_folder_of_another_owner_breaks_the_chain() {
        let tree = Tree::new();
        let middle = tree.dir("a/b");
        let file = tree.file("a/b/nika");
        // Root owns everything it is trusted with, so a root-run test hands the middle folder to
        // someone else and asks as root; anyone else asks as a user that owns nothing here.
        let other = if uid() == 0 {
            std::os::unix::fs::chown(&middle, Some(1234), None).unwrap();
            Owner::Uid(0)
        } else {
            Owner::Uid(uid() + 1)
        };
        // The first entry from the root that is neither root's nor `other`'s.
        let mut chain: Vec<&Path> = file.ancestors().collect();
        chain.reverse();
        let first = chain
            .into_iter()
            .find(|entry| {
                let owner = fs::symlink_metadata(entry).unwrap().uid();
                owner != 0 && Owner::Uid(owner) != other
            })
            .unwrap()
            .to_path_buf();
        assert_eq!(
            trusted_chain(&file, &other),
            Err(Untrusted::Folder(first)),
            "asked as {other:?}"
        );
        // A Windows SID matches nothing on Unix.
        let sid = Owner::Sid("S-1-5-21-1111111111-1111111111-1111111111-1001".to_owned());
        assert!(matches!(
            trusted_chain(&file, &sid),
            Err(Untrusted::Folder(_))
        ));
    }

    #[test]
    fn neg_path_that_does_not_resolve_is_not_trusted() {
        let tree = Tree::new();
        let missing = tree.root.join("nowhere/nika");
        assert_eq!(
            trusted_chain(&missing, &me()),
            Err(Untrusted::Folder(missing))
        );
    }

    #[test]
    fn pos_path_through_a_link_is_judged_by_its_real_path() {
        let tree = Tree::new();
        let file = tree.file("real/nika");
        let link = tree.root.join("link");
        symlink(tree.root.join("real"), &link).unwrap();
        assert_eq!(trusted_chain(&link.join("nika"), &me()), Ok(()));
        assert_eq!(trusted_chain(&link, &me()), Ok(()));
        // A link that is itself a file in the chain: the target's chain decides.
        let file_link = tree.root.join("file-link");
        symlink(&file, &file_link).unwrap();
        assert_eq!(trusted_chain(&file_link, &me()), Ok(()));
    }

    #[test]
    fn neg_link_to_an_untrusted_folder_is_not_trusted() {
        let tree = Tree::new();
        let shared = tree.dir("shared");
        let file = tree.file("shared/nika");
        set_mode(&shared, 0o777);
        // The link sits in a trusted place, the folder it leads to does not.
        let link = tree.root.join("link");
        symlink(&shared, &link).unwrap();
        assert_eq!(
            trusted_chain(&link.join("nika"), &me()),
            Err(Untrusted::Folder(shared.clone()))
        );
        let file_link = tree.root.join("file-link");
        symlink(&file, &file_link).unwrap();
        assert_eq!(
            trusted_chain(&file_link, &me()),
            Err(Untrusted::Folder(shared))
        );
    }
}
