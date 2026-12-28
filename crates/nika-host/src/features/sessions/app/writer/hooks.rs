//! What a test runs at the points where a race would be: after the stamp of a reading, after the
//! reading and inside the gate. Not built outside tests.

use std::sync::{Arc, Mutex, PoisonError};

type Hook = Mutex<Option<Arc<dyn Fn() + Send + Sync>>>;

#[derive(Default)]
pub(super) struct Hooks {
    stamped: Hook,
    taken: Hook,
    in_gate: Hook,
}

fn set(hook: &Hook, call: impl Fn() + Send + Sync + 'static) {
    *hook.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(call));
}

/// Calls the hook with its lock free: the call may come back here.
fn fire(hook: &Hook) {
    let call = hook.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(call) = call {
        call();
    }
}

impl Hooks {
    #[cfg(feature = "test-fakes")]
    pub(super) fn stamped(&self, call: impl Fn() + Send + Sync + 'static) {
        set(&self.stamped, call);
    }

    #[cfg(feature = "test-fakes")]
    pub(super) fn taken(&self, call: impl Fn() + Send + Sync + 'static) {
        set(&self.taken, call);
    }

    #[cfg(feature = "test-fakes")]
    pub(super) fn in_gate(&self, call: impl Fn() + Send + Sync + 'static) {
        set(&self.in_gate, call);
    }

    pub(super) fn fire_stamped(&self) {
        fire(&self.stamped);
    }

    pub(super) fn fire_taken(&self) {
        fire(&self.taken);
    }

    pub(super) fn fire_in_gate(&self) {
        fire(&self.in_gate);
    }
}
