//! The write of an apply: the conflicts, the backup sets, a write that fails, the lock.

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, TryLockError};

use nika_kernel::error::ErrorCode;
use serde_json::json;

use super::{NEW, OLD, Rig, conflict, refused, written};
use crate::features::extensions::domain::{FileRefusal, ReadProblem};
use crate::features::extensions::tests::error;

/// Another editor's bytes.
const EDITOR: &[u8] = b"---\ndescription: editor\n---\n";

/// Puts [`EDITOR`] in the file after every backup.
fn save_between_backup_and_write(rig: &Rig) {
    let path = rig.path();
    rig.files.hooks().after_backup = Some(Arc::new(move || fs::write(&path, EDITOR).unwrap()));
}

/// The text of the nth edit.
pub(super) fn numbered(n: u32) -> String {
    format!("---\ndescription: demo\n---\nedit {n}\n")
}

#[test]
fn neg_a_file_changed_since_the_preview_is_a_conflict() {
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    rig.put(EDITOR);

    assert_eq!(rig.apply(NEW, &hash), Err(conflict("changed")));

    assert_eq!(rig.on_disk(), EDITOR);
    assert_eq!(rig.sets(), Vec::<String>::new());

    // Edited between the backup and the write.
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    save_between_backup_and_write(&rig);

    assert_eq!(rig.apply(NEW, &hash), Err(conflict("changed")));

    assert_eq!(rig.on_disk(), EDITOR);
    assert_eq!(rig.sets(), Vec::<String>::new(), "nothing was written");
    assert_eq!(rig.files.writes(), 0);
}

#[test]
fn neg_a_file_removed_between_the_backup_and_the_write_is_not_made_again() {
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    let path = rig.path();
    rig.files.hooks().after_backup = Some(Arc::new(move || fs::remove_file(&path).unwrap()));

    assert_eq!(rig.apply(NEW, &hash), Err(conflict("changed")));

    assert!(!rig.path().exists());
}

#[test]
fn neg_another_hash_is_a_conflict() {
    let rig = Rig::new();
    // A hash of another text, of no preview at all, and no hash.
    for hash in [rig.hash(OLD), "0".repeat(64), String::new()] {
        assert_eq!(rig.apply(NEW, &hash), Err(conflict("changed")), "{hash}");
    }
    assert_eq!(rig.on_disk(), OLD.as_bytes());
}

#[test]
fn neg_a_write_that_changes_nothing_makes_no_backup_set() {
    let rig = Rig::new();
    let preview = rig.preview(OLD).unwrap();
    assert_eq!(preview["changed"], json!(false));
    assert_eq!(preview["diff"], json!([]));

    let answer = rig.apply(OLD, preview["hash"].as_str().unwrap());

    let nothing = json!({"written": [], "backup": false, "notes": []});
    assert_eq!(answer, Ok(nothing));
    assert_eq!(rig.sets(), Vec::<String>::new());
    assert_eq!(rig.files.writes(), 0);
}

#[test]
fn pos_ten_backups_stay() {
    let rig = Rig::new();
    for n in 0..12 {
        assert_eq!(rig.save(&numbered(n)), Ok(written()), "{n}");
    }

    let sets = rig.sets();
    assert_eq!(sets.len(), 10);
    // Each set holds what its apply replaced; the newest is that of the last.
    assert_eq!(rig.kept(&sets[9]), numbered(10).as_bytes());
    assert_eq!(rig.kept(&sets[0]), numbered(1).as_bytes());
}

#[test]
fn neg_conflicts_do_not_push_real_backups_out() {
    let rig = Rig::new();
    for n in 0..10 {
        assert_eq!(rig.save(&numbered(n)), Ok(written()), "{n}");
    }
    let first = rig.sets();
    assert_eq!(first.len(), 10);

    save_between_backup_and_write(&rig);
    for n in 0..12 {
        let last = numbered(9);
        rig.put(last.as_bytes());
        assert_eq!(
            rig.save(&numbered(100 + n)),
            Err(conflict("changed")),
            "{n}"
        );
    }
    assert_eq!(rig.sets(), first);

    rig.files.hooks().after_backup = None;
    assert_eq!(rig.save(NEW), Ok(written()));

    let sets = rig.sets();
    assert_eq!(sets.len(), 10);
    let stayed = first.iter().filter(|set| sets.contains(set)).count();
    assert_eq!(stayed, 9);
}

#[test]
fn neg_a_set_that_cannot_be_dropped_stays_and_the_answer_is_still_changed() {
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    save_between_backup_and_write(&rig);
    rig.files.hooks().drop_fails = true;

    assert_eq!(rig.apply(NEW, &hash), Err(conflict("changed")));

    let sets = rig.sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(rig.kept(&sets[0]), OLD.as_bytes());
    assert_eq!(rig.on_disk(), EDITOR);
}

#[test]
fn neg_a_backup_that_fails_writes_nothing() {
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    // A file where the project's backup folder belongs.
    let dir = rig.setup.dir.paths.backups_dir(&rig.key);
    fs::create_dir_all(dir.parent().unwrap()).unwrap();
    fs::write(&dir, b"in the way").unwrap();

    assert_eq!(rig.apply(NEW, &hash), Err(refused("not-a-folder")));

    assert_eq!(rig.on_disk(), OLD.as_bytes());
    assert_eq!(rig.files.writes(), 0);
    assert_eq!(fs::read(&dir).unwrap(), b"in the way");
}

#[test]
fn pos_a_prune_that_fails_is_a_note() {
    let rig = Rig::new();
    rig.files.hooks().prune_fails = true;

    let answer = rig.save(NEW).unwrap();

    assert_eq!(answer["written"], json!([super::FILE]));
    assert_eq!(answer["notes"], json!(["older backups were not removed"]));
    assert_eq!(rig.on_disk(), NEW.as_bytes());
}

#[test]
fn neg_a_save_right_after_the_rename_is_kept_and_named() {
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    let path = rig.path();
    rig.files.hooks().after_write = Some(Arc::new(move || {
        fs::write(&path, EDITOR).unwrap();
        ReadProblem::Refused(FileRefusal::Escaped)
    }));

    assert_eq!(rig.apply(NEW, &hash), Err(refused("escaped")));

    assert_eq!(rig.on_disk(), EDITOR);
    // The old bytes are still kept.
    assert_eq!(rig.kept(&rig.sets()[0]), OLD.as_bytes());

    // The same with an error that says nothing.
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    let path = rig.path();
    rig.files.hooks().after_write = Some(Arc::new(move || {
        fs::write(&path, EDITOR).unwrap();
        ReadProblem::Unavailable
    }));
    let unavailable = error(ErrorCode::Unavailable, None, None);
    assert_eq!(rig.apply(NEW, &hash), Err(unavailable));
    assert_eq!(rig.on_disk(), EDITOR);
}

#[test]
fn pos_a_write_that_landed_with_an_error_is_a_success_with_a_note() {
    for problem in [
        ReadProblem::Unavailable,
        ReadProblem::Missing,
        ReadProblem::Refused(FileRefusal::Escaped),
    ] {
        let rig = Rig::new();
        rig.files.hooks().after_write = Some(Arc::new(move || problem));

        let answer = rig.save(NEW).unwrap();

        let note = "the write reported an error, but the file holds the new text";
        let expected = json!({"written": [super::FILE], "backup": true, "notes": [note]});
        assert_eq!(answer, expected, "{problem:?}");
        assert_eq!(rig.on_disk(), NEW.as_bytes());
    }
}

#[test]
fn neg_a_write_that_did_not_land_leaves_the_file() {
    let unavailable = error(ErrorCode::Unavailable, None, None);
    for (problem, expected) in [
        (ReadProblem::Unavailable, unavailable.clone()),
        (ReadProblem::Missing, unavailable),
        (
            ReadProblem::Refused(FileRefusal::Escaped),
            refused("escaped"),
        ),
        (
            ReadProblem::Refused(FileRefusal::LooseMode),
            refused("loose-mode"),
        ),
    ] {
        let rig = Rig::new();
        rig.files.hooks().write = Some(problem);

        assert_eq!(rig.save(NEW), Err(expected), "{problem:?}");

        assert_eq!(rig.on_disk(), OLD.as_bytes(), "{problem:?}");
    }
}

#[test]
fn neg_every_file_refusal_has_its_word() {
    let unavailable = error(ErrorCode::Unavailable, None, None);
    let words = [
        (FileRefusal::Link, "link"),
        (FileRefusal::NotRegular, "not-regular"),
        (FileRefusal::NotAFolder, "not-a-folder"),
        (FileRefusal::ForeignOwner, "foreign-owner"),
        (FileRefusal::LooseMode, "loose-mode"),
        (FileRefusal::TooLarge, "too-large"),
        (FileRefusal::Escaped, "escaped"),
        (FileRefusal::BadName, "bad-name"),
    ];
    let problems = words
        .iter()
        .map(|&(why, word)| (ReadProblem::Refused(why), refused(word)))
        .chain([
            (ReadProblem::Unavailable, unavailable),
            (ReadProblem::Missing, conflict("skill-missing")),
        ]);
    for (problem, expected) in problems {
        let rig = Rig::new();
        rig.files.hooks().read = Some(problem);

        let preview = rig.preview(NEW).unwrap_err();
        let apply = rig.apply(NEW, &"0".repeat(64)).unwrap_err();

        assert_eq!(preview, expected, "{problem:?}");
        assert_eq!(apply, expected, "{problem:?}");
        let shown = format!("{preview:?}");
        assert!(!shown.contains(rig.root.to_str().unwrap()), "{shown}");
    }
}

#[test]
fn neg_two_applies_of_one_preview_write_once() {
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    let barrier = Barrier::new(2);

    let answers: Vec<_> = std::thread::scope(|scope| {
        let run = || {
            barrier.wait();
            rig.apply(NEW, &hash)
        };
        let threads = [scope.spawn(run), scope.spawn(run)];
        threads.map(|thread| thread.join().unwrap()).into()
    });

    let written = answers.iter().filter(|a| **a == Ok(written())).count();
    let changed = answers
        .iter()
        .filter(|a| **a == Err(conflict("changed")))
        .count();
    assert_eq!((written, changed), (1, 1), "{answers:?}");
    assert_eq!(rig.files.writes(), 1);
    assert_eq!(rig.sets().len(), 1);
}

#[test]
fn pos_an_apply_holds_the_lock_of_its_project() {
    let rig = Rig::new();
    let held = Arc::new(AtomicBool::new(false));
    let lock = rig.setup.projects.write_lock(&rig.key);
    let (seen, probe) = (held.clone(), lock.clone());
    rig.files.hooks().after_backup = Some(Arc::new(move || {
        let busy = matches!(probe.try_lock(), Err(TryLockError::WouldBlock));
        seen.store(busy, Ordering::SeqCst);
    }));

    assert_eq!(rig.save(NEW), Ok(written()));

    assert!(held.load(Ordering::SeqCst));
    assert!(lock.try_lock().is_ok(), "and lets it go");
}

#[test]
fn neg_a_poisoned_lock_does_not_stop_later_applies() {
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    let calls = Arc::new(AtomicUsize::new(0));
    rig.files.hooks().after_backup = Some(Arc::new(move || {
        assert!(
            calls.fetch_add(1, Ordering::SeqCst) > 0,
            "the first apply stops here"
        );
    }));
    assert!(catch_unwind(AssertUnwindSafe(|| rig.apply(NEW, &hash))).is_err());
    assert!(rig.setup.projects.write_lock(&rig.key).is_poisoned());

    assert_eq!(rig.apply(NEW, &hash), Ok(written()));
}
