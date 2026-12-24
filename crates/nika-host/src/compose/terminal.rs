//! The wiring of the agents' terminals to what the app and the command line do with them.

use std::sync::Arc;

use nika_platform::procinfo::start_time;

use crate::features::control::ControlService;
use crate::features::sessions::Sessions;
use crate::shared::stages::StillThere;

/// The use cases that reach the terminals of the agents in `sessions`.
pub(super) fn control(sessions: &Arc<Sessions>) -> Arc<ControlService> {
    Arc::new(ControlService::new(Arc::clone(sessions)))
}

/// Reads a client's process again: true only when one with its id runs and started when the
/// client did. A start that is unknown on either side proves nothing.
pub(super) fn still_there() -> StillThere {
    Arc::new(|facts| {
        let now = start_time(facts.pid).ok();
        now.is_some() && now == facts.start
    })
}

#[cfg(test)]
mod tests {
    use nika_kernel::proc::ProcStart;

    use super::still_there;
    use crate::features::sessions::PeerFacts;

    #[test]
    fn neg_an_unknown_start_of_a_process_that_does_not_run_is_refused() {
        // No process has this id, so there is no start on either side.
        let gone = PeerFacts::unread(u32::MAX, ProcStart(1));
        assert_eq!(gone.start, None);

        assert!(!still_there()(&gone));
    }
}
