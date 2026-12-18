//! [`FakePeerIdentity`]: the peer facts a test gives, in order. Built for tests and with the
//! `test-fakes` feature only.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::features::sessions::domain::identity::{
    AcceptedView, AgentRoot, ChainResult, PeerFacts, PeerIdentity,
};

/// Answers each question with the next of the facts it was given, whoever asks. When they are
/// used up it answers a client that is gone, which the rule refuses.
#[derive(Debug)]
pub(crate) struct FakePeerIdentity {
    facts: Mutex<VecDeque<PeerFacts>>,
    asked: AtomicUsize,
}

impl FakePeerIdentity {
    /// A fake that answers `facts`, one for each question, in this order.
    pub(crate) fn sequence(facts: Vec<PeerFacts>) -> Self {
        Self {
            facts: Mutex::new(facts.into()),
            asked: AtomicUsize::new(0),
        }
    }

    /// How many questions it was asked.
    pub(crate) fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

impl PeerIdentity for FakePeerIdentity {
    fn facts(&self, accepted: &AcceptedView, _: &[AgentRoot]) -> PeerFacts {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let next = self
            .facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        next.unwrap_or(PeerFacts {
            pid: accepted.pid,
            alive: false,
            start: None,
            accepted_at: accepted.at,
            chain: ChainResult::Unresolved,
            outside_claude: false,
            exe: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use nika_kernel::proc::ProcStart;

    use super::FakePeerIdentity;
    use crate::features::sessions::domain::identity::{
        AcceptedView, ChainResult, PeerFacts, PeerIdentity,
    };

    fn facts(pid: u32) -> PeerFacts {
        PeerFacts {
            pid,
            alive: true,
            start: Some(ProcStart(10)),
            accepted_at: ProcStart(20),
            chain: ChainResult::Root,
            outside_claude: false,
            exe: None,
        }
    }

    fn accepted(pid: u32) -> AcceptedView {
        AcceptedView {
            pid,
            at: ProcStart(50),
        }
    }

    #[test]
    fn pos_fake_answers_in_sequence_and_counts_the_questions() {
        let fake = FakePeerIdentity::sequence(vec![facts(900), facts(901)]);
        assert_eq!(fake.asked(), 0);
        assert_eq!(fake.facts(&accepted(5), &[]), facts(900));
        assert_eq!(fake.facts(&accepted(5), &[]), facts(901));
        assert_eq!(fake.asked(), 2);
    }

    #[test]
    fn neg_a_spent_sequence_answers_a_peer_that_is_gone() {
        let fake = FakePeerIdentity::sequence(Vec::new());
        assert_eq!(
            fake.facts(&accepted(900), &[]),
            PeerFacts {
                pid: 900,
                alive: false,
                start: None,
                accepted_at: ProcStart(50),
                chain: ChainResult::Unresolved,
                outside_claude: false,
                exe: None,
            }
        );
    }
}
