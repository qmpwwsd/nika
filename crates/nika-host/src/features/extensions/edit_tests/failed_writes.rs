//! A write that fails and its backup set, and what of an apply runs under the project's lock.

use std::fs;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, TryLockError};
use std::time::Duration;

use nika_kernel::error::ErrorCode;

use super::apply::numbered;
use super::{NEW, OLD, Rig, conflict, refused, written};
use crate::features::extensions::domain::{FileRefusal, ReadProblem};
use crate::features::extensions::tests::error;

const WAIT: Duration = Duration::from_secs(5);

#[test]
fn neg_failed_writes_do_not_push_real_backups_out() {
    let rig = Rig::new();
    for n in 0..10 {
        assert_eq!(rig.save(&numbered(n)), Ok(written()), "{n}");
    }
    let first = rig.sets();
    assert_eq!(first.len(), 10);

    rig.files.hooks().write = Some(ReadProblem::Unavailable);
    let unavailable = error(ErrorCode::Unavailable, None, None);
    for n in 0..12 {
        assert_eq!(
            rig.save(&numbered(100 + n)),
            Err(unavailable.clone()),
            "{n}"
        );
    }
    assert_eq!(rig.sets(), first);

    rig.files.hooks().write = None;
    assert_eq!(rig.save(NEW), Ok(written()));

    let sets = rig.sets();
    assert_eq!(sets.len(), 10);
    let stayed = first.iter().filter(|set| sets.contains(set)).count();
    assert_eq!(stayed, 9);
}

#[test]
fn neg_a_failed_write_with_other_bytes_on_disk_keeps_its_set() {
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    let path = rig.path();
    rig.files.hooks().after_write = Some(Arc::new(move || {
        fs::write(&path, "another program's text").unwrap();
        ReadProblem::Refused(FileRefusal::LooseMode)
    }));

    assert_eq!(rig.apply(NEW, &hash), Err(refused("loose-mode")));

    let sets = rig.sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(rig.kept(&sets[0]), OLD.as_bytes());
}

#[test]
fn neg_a_failed_write_whose_file_cannot_be_read_keeps_its_set() {
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    let path = rig.path();
    // Larger than a read takes, so the look after the write fails.
    rig.files.hooks().after_write = Some(Arc::new(move || {
        fs::write(&path, vec![b'a'; 65_537]).unwrap();
        ReadProblem::Unavailable
    }));
    let unavailable = error(ErrorCode::Unavailable, None, None);

    assert_eq!(rig.apply(NEW, &hash), Err(unavailable));

    let sets = rig.sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(rig.kept(&sets[0]), OLD.as_bytes());
}

#[test]
fn neg_the_listing_of_a_second_apply_waits_for_the_lock() {
    let rig = Rig::new();
    let hash = rig.hash(NEW);
    let (parked, is_parked) = channel();
    let (release, released) = channel::<()>();
    let gate = Mutex::new(Some((parked, released)));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, path) = (seen.clone(), rig.path());
    // Notes what the file holds at each listing; the first listing stops there.
    rig.library.on_listing(move || {
        log.lock().unwrap().push(fs::read(&path).unwrap());
        let first = gate.lock().unwrap().take();
        if let Some((parked, released)) = first {
            parked.send(()).unwrap();
            released.recv_timeout(WAIT).unwrap();
        }
    });
    let lock = rig.setup.projects.write_lock(&rig.key);

    std::thread::scope(|scope| {
        let first = scope.spawn(|| rig.apply(NEW, &hash));
        is_parked.recv_timeout(WAIT).unwrap();
        let held = matches!(lock.try_lock(), Err(TryLockError::WouldBlock));
        let second = scope.spawn(|| rig.apply(NEW, &hash));
        release.send(()).unwrap();

        assert!(held, "the first apply lists under the lock");
        assert_eq!(first.join().unwrap(), Ok(written()));
        assert_eq!(second.join().unwrap(), Err(conflict("changed")));
    });

    // The second listed after the first had written.
    assert_eq!(*seen.lock().unwrap(), [OLD.as_bytes(), NEW.as_bytes()]);
}
