use super::ace::{
    AceFact, AceKind, EntryFacts, FILE_SWAP, FOLDER_SWAP, TRUSTED_SIDS, ace_verdict, entry_verdict,
};

const U: &str = "S-1-5-21-1111111111-1111111111-1111111111-1001";

fn ace(kind: AceKind, sid: &str, mask: u32, inherit_only: bool) -> AceFact {
    AceFact {
        kind,
        sid: sid.into(),
        mask,
        inherit_only,
    }
}

#[test]
fn pos_ace_verdict_ignores_trusted_inherit_only_deny_and_harmless_aces() {
    let t = [U, TRUSTED_SIDS[0], TRUSTED_SIDS[1], TRUSTED_SIDS[2]];
    assert!(ace_verdict(
        &[
            ace(AceKind::Allow, "S-1-5-32-544", 0x001F_01FF, false),
            ace(AceKind::Allow, "S-1-1-0", 0x001F_01FF, true),
            ace(AceKind::Deny, "S-1-1-0", 0x001F_01FF, false),
            ace(AceKind::Allow, "S-1-5-11", 0x0000_0004, false),
            ace(AceKind::Allow, "S-1-5-32-545", 0x0012_00A9, false),
        ],
        &t,
        FOLDER_SWAP
    ));
}

#[test]
fn neg_ace_verdict_refuses_swap_rights_for_another_sid() {
    let t = [U];
    // Everyone: DELETE.
    let delete = [ace(AceKind::Allow, "S-1-1-0", 0x0001_0000, false)];
    assert!(!ace_verdict(&delete, &t, FOLDER_SWAP));
    // Delete child.
    let delete_child = [ace(AceKind::Allow, "S-1-5-11", 0x0000_0040, false)];
    assert!(!ace_verdict(&delete_child, &t, FOLDER_SWAP));
    // Add file: not a folder swap, but it writes a file's data.
    let add_file = [ace(AceKind::Allow, "S-1-5-32-545", 0x0000_0002, false)];
    assert!(ace_verdict(&add_file, &t, FOLDER_SWAP));
    assert!(!ace_verdict(&add_file, &t, FILE_SWAP));
}

#[test]
fn neg_ace_verdict_refuses_an_unknown_ace_type() {
    for inherit_only in [false, true] {
        let unknown = [ace(AceKind::Unknown, U, 0, inherit_only)];
        assert!(!ace_verdict(&unknown, &[U], FOLDER_SWAP), "{inherit_only}");
    }
}

/// Each right alone, for a SID that is not trusted. The numbers are written out: a table built
/// from the constants would agree with any change to them.
#[test]
fn neg_the_swap_masks_refuse_and_pass_the_right_bits() {
    let passes = |mask: u32, swap: u32| {
        let other = [ace(AceKind::Allow, "S-1-1-0", mask, false)];
        ace_verdict(&other, &[U], swap)
    };
    // DELETE, WRITE_DAC, WRITE_OWNER, FILE_DELETE_CHILD, GENERIC_ALL.
    for mask in [
        0x0001_0000,
        0x0004_0000,
        0x0008_0000,
        0x0000_0040,
        0x1000_0000,
    ] {
        assert!(!passes(mask, FOLDER_SWAP), "folder {mask:#x}");
        assert!(!passes(mask, FILE_SWAP), "file {mask:#x}");
    }
    // Add file, add folder, write attributes: fine higher up, not on the program or its folder.
    for mask in [0x0000_0002, 0x0000_0004, 0x0000_0100] {
        assert!(passes(mask, FOLDER_SWAP), "folder {mask:#x}");
        assert!(!passes(mask, FILE_SWAP), "file {mask:#x}");
    }
    // GENERIC_WRITE.
    assert!(!passes(0x4000_0000, FILE_SWAP));
    // Read and execute.
    assert!(passes(0x0012_00A9, FOLDER_SWAP));
    assert!(passes(0x0012_00A9, FILE_SWAP));
}

/// An entry the user owns whose DACL gives nobody else anything, to change one fact of.
fn closed_entry(owner: &str) -> EntryFacts {
    EntryFacts {
        is_link: false,
        owner: owner.into(),
        aces: Some(vec![ace(AceKind::Allow, owner, 0x001F_01FF, false)]),
    }
}

#[test]
fn neg_entry_verdict_refuses_a_link_another_owner_and_no_dacl() {
    let t = [U, TRUSTED_SIDS[0], TRUSTED_SIDS[1], TRUSTED_SIDS[2]];
    let link = EntryFacts {
        is_link: true,
        ..closed_entry(U)
    };
    let other = EntryFacts {
        owner: "S-1-5-32-545".into(),
        ..closed_entry(U)
    };
    let no_dacl = EntryFacts {
        aces: None,
        ..closed_entry(U)
    };
    let open = EntryFacts {
        aces: Some(vec![ace(AceKind::Allow, "S-1-1-0", 0x001F_01FF, false)]),
        ..closed_entry(U)
    };
    for facts in [link, other, no_dacl, open] {
        assert!(!entry_verdict(&facts, &t, FOLDER_SWAP));
    }
}

#[test]
fn pos_entry_verdict_passes_a_closed_entry_of_a_trusted_owner() {
    let t = [U, TRUSTED_SIDS[0], TRUSTED_SIDS[1], TRUSTED_SIDS[2]];
    for owner in t {
        assert!(
            entry_verdict(&closed_entry(owner), &t, FILE_SWAP),
            "{owner}"
        );
    }
}

/// The chain check against real security descriptors. Runs only on Windows (CI).
#[cfg(windows)]
mod windows {
    use std::fs;
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};

    use crate::paths::real_path;
    use crate::testing::TempDir;
    use crate::testing::windows::grant_to_everyone;
    use crate::trust::{Untrusted, trusted_chain};
    use crate::user::{Owner, current_owner};

    const DELETE: u32 = 0x0001_0000;
    const ADD_FILE: u32 = 0x0000_0002;

    fn me() -> Owner {
        current_owner().unwrap()
    }

    /// A temp folder and its real path (`TEMP` may be an 8.3 short form).
    fn tree() -> (TempDir, PathBuf) {
        let tmp = TempDir::new().unwrap();
        let root = real_path(tmp.path()).unwrap();
        (tmp, root)
    }

    /// `dir`, made with its parents, and a `nika.exe` in it.
    fn program_in(dir: &Path) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let program = dir.join("nika.exe");
        fs::write(&program, b"x").unwrap();
        program
    }

    /// `ok`, or `untrusted:` and how far below the drive root the first refused entry is. No
    /// path is printed.
    fn verdict_of(path: &Path) -> String {
        match trusted_chain(path, &me()) {
            Ok(()) => "ok".to_owned(),
            Err(Untrusted::Folder(refused)) => {
                format!("untrusted:{}", refused.ancestors().count() - 1)
            }
        }
    }

    #[test]
    fn probe_trusted_chain_of_the_test_exe_and_temp() {
        let exe = std::env::current_exe().unwrap();
        let (_tmp, root) = tree();
        let file = program_in(&root);
        let (exe, temp) = (verdict_of(&exe), verdict_of(&file));
        writeln!(io::stdout(), "probe trusted-chain-exe {exe}").unwrap();
        writeln!(io::stdout(), "probe trusted-chain-temp {temp}").unwrap();
    }

    #[test]
    fn pos_windows_trusted_chain_of_a_private_temp_file() {
        let (_tmp, root) = tree();
        let program = program_in(&root);
        assert_eq!(trusted_chain(&program, &me()), Ok(()));
        assert_eq!(trusted_chain(&root, &me()), Ok(()));
    }

    /// Windows owns `cmd.exe` as `TrustedInstaller`, so this holds that SID against the real OS.
    #[test]
    fn pos_windows_trusted_chain_of_a_file_of_trusted_installer() {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let cmd = system.join("System32").join("cmd.exe");
        assert_eq!(trusted_chain(&cmd, &me()), Ok(()));
    }

    #[test]
    fn neg_windows_trusted_chain_refuses_a_folder_others_can_delete() {
        let (_tmp, root) = tree();
        let d = root.join("d");
        let program = program_in(&d);
        grant_to_everyone(&d, DELETE).unwrap();
        let want = Err(Untrusted::Folder(d.clone()));
        assert_eq!(trusted_chain(&program, &me()), want);
        // A folder above the program's own is judged too.
        let lower = program_in(&d.join("e"));
        assert_eq!(trusted_chain(&lower, &me()), want);
    }

    #[test]
    fn neg_windows_trusted_chain_refuses_a_last_folder_others_can_add_files_to() {
        let (_tmp, root) = tree();
        let d = root.join("d");
        let program = program_in(&d);
        grant_to_everyone(&d, ADD_FILE).unwrap();
        let want = Err(Untrusted::Folder(d.clone()));
        assert_eq!(trusted_chain(&program, &me()), want);
        // The folder asked for is the last one too.
        assert_eq!(trusted_chain(&d, &me()), want);
    }

    #[test]
    fn pos_windows_trusted_chain_allows_adding_files_higher_up() {
        let (_tmp, root) = tree();
        let d = root.join("d");
        let program = program_in(&d.join("e"));
        grant_to_everyone(&d, ADD_FILE).unwrap();
        assert_eq!(trusted_chain(&program, &me()), Ok(()));
    }

    #[test]
    fn neg_windows_trusted_chain_refuses_a_file_others_can_write() {
        let (_tmp, root) = tree();
        let program = program_in(&root);
        grant_to_everyone(&program, ADD_FILE).unwrap();
        let want = Err(Untrusted::Folder(program.clone()));
        assert_eq!(trusted_chain(&program, &me()), want);
    }

    #[test]
    fn neg_windows_trusted_chain_refuses_another_owner_and_a_missing_path() {
        let (_tmp, root) = tree();
        let program = program_in(&root);
        // A Unix user id owns nothing here.
        assert!(matches!(
            trusted_chain(&program, &Owner::Uid(0)),
            Err(Untrusted::Folder(_))
        ));
        let missing = root.join("nowhere");
        assert_eq!(
            trusted_chain(&missing, &me()),
            Err(Untrusted::Folder(missing))
        );
    }
}
