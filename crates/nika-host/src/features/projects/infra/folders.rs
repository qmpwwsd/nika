//! The folders of this machine.

use std::io;
use std::path::{Path, PathBuf};

use nika_kernel::ids::ProjectKey;
use nika_platform::fsrules::{NameRules, is_drive_path};
use nika_platform::paths::{project_key_for, real_path};
use nika_platform::safe_read::is_real_dir;

use crate::features::projects::domain::folders::{Folder, FolderError, FolderResolver};

/// Reads a folder as the OS sees it.
pub(crate) struct OsFolders;

impl FolderResolver for OsFolders {
    fn resolve(&self, path: &str) -> Result<Folder, FolderError> {
        resolve_with(path, NameRules::HOST, real_path)
    }

    fn key_of(&self, dir: &str) -> Option<ProjectKey> {
        project_key_for(Path::new(dir)).ok()
    }
}

/// [`OsFolders::resolve`], with the rules that judge a path and the call that resolves it.
fn resolve_with(
    path: &str,
    rules: NameRules,
    resolve: impl FnOnce(&Path) -> io::Result<PathBuf>,
) -> Result<Folder, FolderError> {
    // Judged before the disk is touched: Windows logs in to the host of a network path to
    // resolve it, and hands it the user's password hash.
    refuse_network(path, rules)?;
    let real = resolve(Path::new(path)).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            FolderError::NotFound
        } else {
            FolderError::Unusable
        }
    })?;
    let text = real.to_str().ok_or(FolderError::Unusable)?;
    // Judged again: a mapped drive or a link leads to a share only once it is resolved.
    refuse_network(text, rules)?;
    Ok(Folder {
        real: text.to_owned(),
        key: project_key_for(&real).map_err(|_| FolderError::Unusable)?,
        is_dir: is_real_dir(&real),
    })
}

fn refuse_network(path: &str, rules: NameRules) -> Result<(), FolderError> {
    if names_a_network(path, rules) {
        Err(FolderError::Network)
    } else {
        Ok(())
    }
}

/// The text of `path` may name another machine: on Windows, anything but a path on a drive. Unix
/// has no such path.
fn names_a_network(path: &str, rules: NameRules) -> bool {
    !is_drive_path(path, rules)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;

    use nika_platform::fsrules::NameRules;
    use nika_platform::paths::{project_key_for, real_path};
    use nika_platform::testing::TempDir;

    use super::*;

    const NETWORK_SPELLINGS: [&str; 8] = [
        "//?/C:/../UNC/srv/x",
        "//?/C:/work",
        r"\??\UNC\localhost\c$",
        r"\\?\UNC\localhost\c$\Windows",
        r"\\localhost\c$",
        "//localhost/c$",
        r"/\srv\x",
        "//?/UNC/srv/share",
    ];

    #[test]
    fn neg_a_network_path_is_refused_before_the_disk_is_touched() {
        for path in NETWORK_SPELLINGS {
            let touched = Cell::new(false);

            let folder = resolve_with(path, NameRules::Windows, |_| {
                touched.set(true);
                Err(io::ErrorKind::NotFound.into())
            });

            assert!(!touched.get(), "{path}");
            assert_eq!(folder, Err(FolderError::Network), "{path}");
        }
    }

    #[test]
    fn neg_a_local_text_that_resolves_to_a_share_is_refused() {
        let folder = resolve_with(r"Z:\work", NameRules::Windows, |_| {
            Ok(PathBuf::from(r"\\srv\share"))
        });

        assert_eq!(folder, Err(FolderError::Network));
    }

    #[test]
    fn neg_a_network_path_is_known_by_its_text_alone() {
        for path in NETWORK_SPELLINGS {
            assert!(names_a_network(path, NameRules::Windows), "{path}");
            assert!(!names_a_network(path, NameRules::Unix), "{path}");
        }
    }

    #[test]
    fn pos_a_path_of_this_machine_is_no_network_path() {
        for path in [r"C:\work", r"\\?\C:\work", "C:/work"] {
            assert!(!names_a_network(path, NameRules::Windows), "{path}");
        }
    }

    #[test]
    fn pos_a_folder_resolves_to_its_real_path_and_key() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("demo");
        fs::create_dir(&dir).unwrap();

        let folder = OsFolders.resolve(dir.to_str().unwrap()).unwrap();

        let real = real_path(&dir).unwrap();
        assert_eq!(folder.real, real.to_str().unwrap());
        assert_eq!(folder.key, project_key_for(&real).unwrap());
        assert!(folder.is_dir);
    }

    #[test]
    fn neg_a_file_is_no_folder() {
        let tmp = TempDir::new().unwrap();
        let file = tmp.path().join("f.txt");
        fs::write(&file, b"x").unwrap();

        let folder = OsFolders.resolve(file.to_str().unwrap()).unwrap();

        assert!(!folder.is_dir);
    }

    #[test]
    fn neg_a_missing_path_is_not_found_and_an_unreadable_one_is_unusable() {
        let tmp = TempDir::new().unwrap();
        let missing = tmp.path().join("missing");
        assert_eq!(
            OsFolders.resolve(missing.to_str().unwrap()),
            Err(FolderError::NotFound)
        );
        let with_nul = format!("{}\0", tmp.path().to_str().unwrap());
        assert_eq!(OsFolders.resolve(&with_nul), Err(FolderError::Unusable));
    }

    #[cfg(windows)]
    #[test]
    fn pos_windows_spellings_of_one_folder_are_one_project() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("Demo");
        fs::create_dir(&dir).unwrap();
        let spelled = dir.to_str().unwrap();

        let as_given = OsFolders.resolve(spelled).unwrap();
        let lowered = OsFolders.resolve(&spelled.to_lowercase()).unwrap();

        assert_eq!(as_given.key, lowered.key);
    }

    #[cfg(windows)]
    #[test]
    fn neg_windows_unc_path_is_network() {
        use std::io::Write;
        use std::path::Path;

        use nika_platform::fsrules::is_network_path;

        let verbatim = r"\\?\UNC\localhost\c$\Windows";
        for path in [verbatim, r"\\localhost\c$", "//localhost/c$"] {
            assert_eq!(OsFolders.resolve(path), Err(FolderError::Network), "{path}");
        }
        // What the second judgement relies on: the real path of a share still reads as one.
        match real_path(Path::new(verbatim)) {
            Ok(real) => {
                writeln!(io::stdout(), "probe unc-resolve ok").unwrap();
                let real = real.to_str().unwrap();
                assert!(is_network_path(real, NameRules::Windows), "{real}");
            }
            Err(e) => writeln!(io::stdout(), "probe unc-resolve err:{}", e.kind()).unwrap(),
        }
    }
}
