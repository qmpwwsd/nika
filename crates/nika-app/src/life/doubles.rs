//! Fakes of the host, the dialog and the login entry: no test opens a dialog or writes an entry.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::ProjectKey;
use serde_json::{Value, json};

use super::{Ask, Clock, LoginItem};
use crate::commands::refusal;
use crate::link::{HostLink, LinkState};

pub(crate) const SHOP: &str = "aaaaaaaaaaaaaaaa";

/// A row of `status`.
pub(crate) fn row(name: &str, status: &str) -> Value {
    json!({
        "id": "1111111111111111", "project": SHOP, "name": name, "model": "claude-haiku-5-5",
        "status": status, "reason": "start", "since": 1
    })
}

pub(crate) fn shop_name(_: &ProjectKey) -> String {
    "web-shop".to_owned()
}

fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A host that records what it is asked.
pub(crate) struct FakeHost {
    pub(crate) state: Mutex<LinkState>,
    pub(crate) agents: Vec<Value>,
    pub(crate) status_fails: bool,
    pub(crate) shutdown_fails: bool,
    /// The number of looks of `no_host` after which the host is gone; `None` keeps it.
    pub(crate) gone_after: Option<usize>,
    pub(crate) looks: AtomicUsize,
    /// What the next `status` calls answer in place of `agents`; `None` fails that call.
    pub(crate) statuses: Mutex<VecDeque<Option<Vec<Value>>>>,
    /// What the next greetings find; then the state says it.
    pub(crate) greetings: Mutex<VecDeque<Option<u32>>>,
    pub(crate) calls: Mutex<Vec<(String, Value)>>,
    pub(crate) restarts: Mutex<u32>,
}

impl FakeHost {
    pub(crate) fn online(agents: Vec<Value>) -> Self {
        Self {
            state: Mutex::new(LinkState::Online),
            agents,
            status_fails: false,
            shutdown_fails: false,
            gone_after: None,
            looks: AtomicUsize::new(0),
            statuses: Mutex::default(),
            greetings: Mutex::default(),
            calls: Mutex::default(),
            restarts: Mutex::default(),
        }
    }

    pub(crate) fn in_state(state: LinkState) -> Self {
        let host = Self::online(Vec::new());
        *held(&host.state) = state;
        host
    }

    pub(crate) fn ops(&self) -> Vec<String> {
        held(&self.calls)
            .iter()
            .map(|call| call.0.clone())
            .collect()
    }

    pub(crate) fn args_of(&self, op: &str) -> Option<Value> {
        let calls = held(&self.calls);
        calls.iter().find(|call| call.0 == op).map(|c| c.1.clone())
    }

    pub(crate) fn restarts(&self) -> u32 {
        *held(&self.restarts)
    }
}

impl HostLink for FakeHost {
    fn call(&self, op: &str, args: Value) -> Result<Value, ErrorBody> {
        held(&self.calls).push((op.to_owned(), args));
        let fails = (op == "status" && self.status_fails)
            || (op == "shutdown" && self.shutdown_fails)
            || *held(&self.state) != LinkState::Online;
        if fails {
            return Err(refusal(ErrorCode::Unavailable, Some("closed")));
        }
        Ok(match op {
            "status" => {
                let next = held(&self.statuses).pop_front();
                let agents = next.unwrap_or_else(|| Some(self.agents.clone()));
                let Some(agents) = agents else {
                    return Err(refusal(ErrorCode::Unavailable, Some("closed")));
                };
                json!({ "agents": agents })
            }
            _ => json!({}),
        })
    }

    fn state(&self) -> LinkState {
        held(&self.state).clone()
    }

    fn restart_host(&self) -> Result<(), ErrorBody> {
        *held(&self.restarts) += 1;
        Ok(())
    }

    fn no_host(&self) -> bool {
        let looked = self.looks.fetch_add(1, Ordering::SeqCst);
        self.gone_after.is_some_and(|after| looked >= after)
    }

    fn greet_again(&self) -> Option<u32> {
        if let Some(found) = held(&self.greetings).pop_front() {
            return found;
        }
        match self.state() {
            LinkState::Mismatch { agents } => Some(agents),
            _ => None,
        }
    }

    fn tell(&self) {}
}

/// A user who answers every question the same way.
#[derive(Default)]
pub(crate) struct FakeAsk {
    pub(crate) answer: AtomicBool,
    pub(crate) asked: Mutex<Vec<(String, String, String)>>,
    pub(crate) told: Mutex<Vec<(String, String)>>,
    pub(crate) threads: Mutex<Vec<ThreadId>>,
}

impl FakeAsk {
    pub(crate) fn saying(answer: bool) -> Self {
        let ask = Self::default();
        ask.answer.store(answer, Ordering::SeqCst);
        ask
    }

    pub(crate) fn asked(&self) -> Vec<(String, String, String)> {
        held(&self.asked).clone()
    }

    pub(crate) fn told(&self) -> Vec<(String, String)> {
        held(&self.told).clone()
    }
}

impl Ask for FakeAsk {
    fn yes(&self, title: &str, text: &str, yes: &str) -> bool {
        held(&self.asked).push((title.to_owned(), text.to_owned(), yes.to_owned()));
        held(&self.threads).push(thread::current().id());
        self.answer.load(Ordering::SeqCst)
    }

    fn tell(&self, title: &str, text: &str) {
        held(&self.told).push((title.to_owned(), text.to_owned()));
    }
}

/// A clock that moves only when it is told to sleep.
pub(crate) struct FakeClock {
    start: Instant,
    slept: Mutex<Duration>,
}

impl Default for FakeClock {
    fn default() -> Self {
        Self {
            start: Instant::now(),
            slept: Mutex::default(),
        }
    }
}

impl FakeClock {
    pub(crate) fn slept(&self) -> Duration {
        *held(&self.slept)
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.start + self.slept()
    }

    fn sleep(&self, time: Duration) {
        *held(&self.slept) += time;
    }
}

/// A login entry in memory.
#[derive(Default)]
pub(crate) struct FakeLogin {
    pub(crate) on: AtomicBool,
    pub(crate) refuses: bool,
    pub(crate) unreadable: bool,
}

impl LoginItem for FakeLogin {
    fn enabled(&self) -> Result<Option<bool>, ErrorBody> {
        if self.unreadable {
            return Err(refusal(ErrorCode::Unavailable, Some("login-item")));
        }
        Ok(Some(self.on.load(Ordering::SeqCst)))
    }

    fn set(&self, on: bool) -> Result<(), ErrorBody> {
        if self.refuses {
            return Err(refusal(ErrorCode::Unavailable, Some("login-item")));
        }
        self.on.store(on, Ordering::SeqCst);
        Ok(())
    }
}
