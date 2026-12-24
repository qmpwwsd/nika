use std::io;
use std::sync::{Arc, Mutex};

use portable_pty::{Child, ChildKiller, ExitStatus};

use super::start::{identify, start_of};
use super::*;
use crate::procinfo::ProcError;

/// What was done to a [`Idless`], in order.
type Calls = Arc<Mutex<Vec<&'static str>>>;

/// A signal sender that does nothing.
#[derive(Debug)]
struct NoKiller;

impl ChildKiller for NoKiller {
    fn kill(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(Self)
    }
}

/// A child that has no process id and keeps what it is asked to do.
#[derive(Debug)]
struct Idless(Calls);

impl ChildKiller for Idless {
    fn kill(&mut self) -> io::Result<()> {
        self.0.lock().unwrap().push("kill");
        Ok(())
    }

    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(NoKiller)
    }
}

impl Child for Idless {
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        Ok(None)
    }

    fn wait(&mut self) -> io::Result<ExitStatus> {
        self.0.lock().unwrap().push("wait");
        Ok(ExitStatus::with_exit_code(0))
    }

    fn process_id(&self) -> Option<u32> {
        None
    }

    #[cfg(windows)]
    fn as_raw_handle(&self) -> Option<std::os::windows::io::RawHandle> {
        None
    }
}

#[test]
fn neg_a_child_that_cannot_be_identified_is_killed_and_then_waited_for() {
    let calls = Calls::default();

    let refused = identify(&mut Idless(Arc::clone(&calls)));

    assert!(matches!(refused, Err(PtyError::Spawn(_))), "{refused:?}");
    // Killed alone it would stay a zombie until the host ends: it is reaped.
    assert_eq!(*calls.lock().unwrap(), ["kill", "wait"]);
}

#[test]
fn pos_a_child_that_ended_before_its_start_was_read_has_no_start() {
    assert_eq!(start_of(Err(ProcError::Gone)), Ok(None));
    assert_eq!(start_of(Ok(ProcStart(7))), Ok(Some(ProcStart(7))));
}

#[test]
fn neg_an_unreadable_start_of_a_running_child_is_an_error() {
    assert_eq!(start_of(Err(ProcError::Denied)), Err(ProcError::Denied));
    assert_eq!(
        start_of(Err(ProcError::Unreadable)),
        Err(ProcError::Unreadable)
    );
}

#[test]
fn pos_the_default_size_is_40_by_120() {
    let size = PtySize::default();
    assert_eq!((size.rows, size.cols), (40, 120));
}
