//! `TaskLimiter` with real threads (the kernel's sources may not start any). Every wait has a
//! deadline, so a broken limiter fails a test and never hangs it.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nika_kernel::limiter::TaskLimiter;

const DEADLINE: Duration = Duration::from_secs(5);

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < DEADLINE, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

/// What the five tasks share: the limiter, the start reports and the count of tasks inside.
#[derive(Clone)]
struct Run {
    limiter: Arc<TaskLimiter>,
    started: Sender<usize>,
    inside: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
}

impl Run {
    /// Starts a thread that runs task `number`; it stays inside until the sender is used.
    fn spawn(&self, number: usize) -> (Sender<()>, JoinHandle<()>) {
        let (release, released) = mpsc::channel();
        let run = self.clone();
        let thread = thread::spawn(move || {
            run.limiter.run(|| run.task(number, &released));
        });
        (release, thread)
    }

    fn task(&self, number: usize, released: &Receiver<()>) {
        let now = self.inside.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        assert!(self.started.send(number).is_ok());
        assert!(released.recv_timeout(DEADLINE).is_ok());
        self.inside.fetch_sub(1, Ordering::SeqCst);
    }
}

#[test]
fn pos_at_most_max_run_at_once_in_fifo_order() {
    let (started, starts) = mpsc::channel();
    let run = Run {
        limiter: Arc::new(TaskLimiter::new(NonZeroUsize::new(2).unwrap())),
        started,
        inside: Arc::default(),
        peak: Arc::default(),
    };
    let next_start = || starts.recv_timeout(DEADLINE).unwrap();

    // The first two start at once; 3, 4 and 5 queue, each in line before the next is spawned.
    let mut tasks = vec![run.spawn(1)];
    let mut order = vec![next_start()];
    tasks.push(run.spawn(2));
    order.push(next_start());
    for number in 3..=5 {
        tasks.push(run.spawn(number));
        wait_until("a waiting task", || run.limiter.waiting() == number - 2);
    }
    assert_eq!(run.limiter.running(), 2);

    for (at, (release, thread)) in tasks.into_iter().enumerate() {
        release.send(()).unwrap();
        thread.join().unwrap();
        // Releasing one of the first three lets exactly the next in line start.
        if at < 3 {
            order.push(next_start());
        }
    }
    assert_eq!(order, vec![1, 2, 3, 4, 5]);
    assert_eq!(run.peak.load(Ordering::SeqCst), 2);
    assert_eq!((run.limiter.running(), run.limiter.waiting()), (0, 0));
}

#[test]
fn neg_a_panicking_task_frees_its_slot() {
    let limiter = Arc::new(TaskLimiter::new(NonZeroUsize::MIN));
    let shared = Arc::clone(&limiter);
    let panicked = thread::spawn(move || shared.run(|| panic!("the task fails"))).join();
    assert!(panicked.is_err());

    let (done, result) = mpsc::channel();
    let shared = Arc::clone(&limiter);
    thread::spawn(move || done.send(shared.run(|| 42)));
    assert_eq!(result.recv_timeout(DEADLINE), Ok(42));
    wait_until("a free slot", || limiter.running() == 0);
}

#[test]
fn pos_run_returns_the_task_value() {
    assert_eq!(TaskLimiter::new(NonZeroUsize::MIN).run(|| 7), 7);
}
