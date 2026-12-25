//! Start at login is switched on only for a program whose path the login entry can hold.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use nika_kernel::error::{ErrorBody, ErrorCode};

use super::*;

/// A login entry that remembers what was written to it.
#[derive(Default)]
struct Entry(Mutex<Vec<bool>>);

impl Entry {
    fn written(&self) -> Vec<bool> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl LoginItem for Entry {
    fn enabled(&self) -> Result<Option<bool>, ErrorBody> {
        Ok(Some(true))
    }

    fn set(&self, on: bool) -> Result<(), ErrorBody> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(on);
        Ok(())
    }
}

fn guarded(program: Option<&str>) -> (Arc<Entry>, Guarded) {
    let entry = Arc::new(Entry::default());
    let inner = Arc::clone(&entry) as Arc<dyn LoginItem>;
    let program = program.map(PathBuf::from);
    (entry, Guarded { inner, program })
}

#[test]
fn pos_plain_paths_of_each_system_and_letters_of_any_script_are_taken() {
    for path in [
        "/Applications/nika.app/Contents/MacOS/nika-app",
        "/opt/nika-1.0+2/bin/nika_app",
        "C:\\nika\\nika-app.exe",
        "/opt/инструменты/ニカ/nika-app",
    ] {
        assert!(login_path_ok(Path::new(path)), "{path}");
    }
}

#[test]
fn neg_a_path_the_entry_would_break_is_not_taken() {
    for path in [
        "",
        "/opt/my apps/nika-app",
        "/opt/\"nika\"/nika-app",
        "/opt/it's/nika-app",
        "C:\\%TEMP%\\nika-app.exe",
        "/opt/a&b/nika-app",
        "/opt/<nika>/nika-app",
        "/opt/nika\n/nika-app",
    ] {
        assert!(!login_path_ok(Path::new(path)), "{path:?}");
    }
}

#[cfg(unix)]
#[test]
fn neg_a_path_that_is_not_utf8_is_not_taken() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    assert!(!login_path_ok(Path::new(OsStr::from_bytes(
        b"/opt/\xff/nika-app"
    ))));
}

#[test]
fn neg_switching_on_is_refused_and_nothing_is_written() {
    for program in [Some("/opt/my apps/nika-app"), None] {
        let (entry, login) = guarded(program);
        let Err(refused) = login.set(true) else {
            unreachable!("{program:?} was taken");
        };
        assert_eq!(refused.code, ErrorCode::Unavailable);
        assert_eq!(refused.reason.as_deref(), Some(LOGIN_PATH));
        assert!(entry.written().is_empty(), "{program:?}");
    }
}

#[test]
fn pos_switching_off_always_works_and_a_plain_path_is_switched_on() {
    let (entry, login) = guarded(Some("/opt/my apps/nika-app"));
    assert!(login.set(false).is_ok());
    assert_eq!(entry.written(), [false]);
    let (entry, login) = guarded(Some("/opt/nika/nika-app"));
    assert!(login.set(true).is_ok());
    assert_eq!(entry.written(), [true]);
    assert_eq!(login.enabled().ok(), Some(Some(true)));
}
