//! Whether the one-instance plugin may be registered. On macOS it listens on a socket in `/tmp`,
//! where any user can make an entry, and a second start sends its arguments and folder to whatever
//! answers there.

/// Whether the plugin may be registered for the app of `identifier`. Where it uses no socket in
/// `/tmp`, always.
#[cfg(not(feature = "test-fakes"))]
pub(crate) fn may_lock(identifier: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        nika_platform::user::current_owner()
            .is_ok_and(|me| safe_to_use(&socket_of(identifier), &me))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = identifier;
        true
    }
}

/// The plugin's own path for its socket.
#[cfg(target_os = "macos")]
fn socket_of(identifier: &str) -> std::path::PathBuf {
    let name = identifier.replace(['.', '-'], "_");
    format!("/tmp/{name}_si.sock").into()
}

/// Whether there is nothing at `path`, or a socket that `me` owns. A link is not followed.
#[cfg(target_os = "macos")]
fn safe_to_use(path: &std::path::Path, me: &nika_platform::user::Owner) -> bool {
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};

    use nika_platform::user::Owner;

    match std::fs::symlink_metadata(path) {
        Ok(meta) => meta.file_type().is_socket() && *me == Owner::Uid(meta.uid()),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::fs;
    use std::io;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;
    use std::path::{Path, PathBuf};

    use nika_platform::user::{Owner, current_owner};

    use super::*;

    /// Runs `test` in an empty folder of its own and removes it. The name is short: a socket's
    /// path has little room.
    fn in_a_folder(name: &str, test: impl FnOnce(&Path) -> io::Result<()>) {
        let dir = std::env::temp_dir().join(format!("nk-{name}-{}", std::process::id()));
        let done = fs::create_dir(&dir).and_then(|()| test(&dir));
        let removed = fs::remove_dir_all(&dir);
        assert_eq!(done.map_err(|error| error.to_string()), Ok(()));
        assert!(removed.is_ok());
    }

    fn me() -> Owner {
        let Ok(me) = current_owner() else {
            unreachable!("Unix always names the user")
        };
        me
    }

    fn a_socket(dir: &Path) -> io::Result<(UnixListener, PathBuf)> {
        let path = dir.join("s");
        Ok((UnixListener::bind(&path)?, path))
    }

    /// The formula of `tauri-plugin-single-instance` 2.5.5 (`platform_impl/macos.rs`, no
    /// `semver` feature). A new pin or a feature means reading it again.
    #[test]
    fn pos_the_path_is_the_one_of_the_plugin() {
        assert_eq!(
            socket_of("io.github.qmpwwsd.nika.next"),
            Path::new("/tmp/io_github_qmpwwsd_nika_next_si.sock")
        );
        assert_eq!(socket_of("a-b.c"), Path::new("/tmp/a_b_c_si.sock"));
        assert!(include_str!("../tauri.conf.json").contains("\"io.github.qmpwwsd.nika.next\""));
        let manifest = include_str!("../../../Cargo.toml");
        assert!(manifest.contains("\ntauri-plugin-single-instance = \"=2.5.5\"\n"));
    }

    #[test]
    fn pos_nothing_there_is_safe() {
        in_a_folder("none", |dir| {
            assert!(safe_to_use(&dir.join("s"), &me()));
            Ok(())
        });
    }

    #[test]
    fn pos_a_socket_of_this_user_is_safe() {
        in_a_folder("own", |dir| {
            let (_listener, path) = a_socket(dir)?;
            assert!(safe_to_use(&path, &me()));
            Ok(())
        });
    }

    #[test]
    fn neg_a_socket_of_another_user_is_not() {
        in_a_folder("other", |dir| {
            let (_listener, path) = a_socket(dir)?;
            let Owner::Uid(mine) = me() else {
                unreachable!("Unix names users by id")
            };
            assert!(!safe_to_use(&path, &Owner::Uid(mine.wrapping_add(1))));
            Ok(())
        });
    }

    #[test]
    fn neg_a_file_or_a_folder_is_not() {
        in_a_folder("kind", |dir| {
            fs::write(dir.join("f"), "")?;
            fs::create_dir(dir.join("d"))?;
            assert!(!safe_to_use(&dir.join("f"), &me()));
            assert!(!safe_to_use(&dir.join("d"), &me()));
            Ok(())
        });
    }

    #[test]
    fn neg_a_link_is_not_even_to_a_socket_of_this_user() {
        in_a_folder("link", |dir| {
            let (_listener, path) = a_socket(dir)?;
            symlink(&path, dir.join("to-socket"))?;
            symlink(dir.join("gone"), dir.join("to-nothing"))?;
            assert!(!safe_to_use(&dir.join("to-socket"), &me()));
            assert!(!safe_to_use(&dir.join("to-nothing"), &me()));
            Ok(())
        });
    }

    #[test]
    fn neg_a_path_that_cannot_be_looked_at_is_not() {
        in_a_folder("blind", |dir| {
            fs::write(dir.join("f"), "")?;
            assert!(!safe_to_use(&dir.join("f").join("s"), &me()));
            Ok(())
        });
    }
}
