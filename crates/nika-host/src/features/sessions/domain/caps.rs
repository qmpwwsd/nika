//! What each caller may ask (spec 3.3 and 3.4 point 4): the role caps of the E1 ops. It does no
//! I/O: the caller and the op come in as values.
//!
//! It fails closed. Each op has its own row, which lists the callers that may ask it; every other
//! caller is refused.

use nika_kernel::ops::OpName;

use crate::shared::caller::Caller;

/// Whether `caller` may ask `op`.
///
/// The match on the op has no wildcard arm: a new op does not compile until it has a row.
pub(crate) const fn allowed(caller: &Caller, op: OpName) -> bool {
    match op {
        // Every caller: `hello` is how a connection begins.
        OpName::Hello => true,
        OpName::Ping => matches!(caller, Caller::VerifiedApp | Caller::User),
        OpName::Status => matches!(
            caller,
            Caller::VerifiedApp | Caller::User | Caller::Agent { .. } | Caller::OutsideAgent
        ),
        OpName::Shutdown => matches!(caller, Caller::VerifiedApp),
        // No agent caller may spawn until E6 adds nesting.
        OpName::AgentSpawn => matches!(caller, Caller::VerifiedApp | Caller::User),
        OpName::HookDeliver => matches!(caller, Caller::Hook { .. }),
    }
}

#[cfg(test)]
mod tests {
    use nika_kernel::ids::AgentId;

    use super::*;
    use crate::shared::caller::AgentRole;

    use Caller::{OutsideAgent, User, VerifiedApp};
    use OpName::{AgentSpawn, Hello, HookDeliver, Ping, Shutdown, Status};

    fn agent(role: AgentRole) -> Caller {
        Caller::Agent {
            id: AgentId::from_bytes([0x11; 8]),
            role,
        }
    }

    fn orchestrator() -> Caller {
        agent(AgentRole::Orchestrator)
    }

    fn sub_orchestrator() -> Caller {
        agent(AgentRole::SubOrchestrator)
    }

    fn worker() -> Caller {
        agent(AgentRole::Agent)
    }

    fn hook() -> Caller {
        Caller::Hook {
            agent: AgentId::from_bytes([0x11; 8]),
        }
    }

    /// The `yes` cells of the table, each written out.
    fn yes() -> [(Caller, OpName); 19] {
        [
            (VerifiedApp, Hello),
            (User, Hello),
            (orchestrator(), Hello),
            (sub_orchestrator(), Hello),
            (worker(), Hello),
            (hook(), Hello),
            (OutsideAgent, Hello),
            (VerifiedApp, Ping),
            (User, Ping),
            (VerifiedApp, Status),
            (User, Status),
            (orchestrator(), Status),
            (sub_orchestrator(), Status),
            (worker(), Status),
            (OutsideAgent, Status),
            (VerifiedApp, Shutdown),
            (VerifiedApp, AgentSpawn),
            (User, AgentSpawn),
            (hook(), HookDeliver),
        ]
    }

    /// The `no` cells of the table, each written out.
    fn no() -> [(Caller, OpName); 23] {
        [
            (orchestrator(), Ping),
            (sub_orchestrator(), Ping),
            (worker(), Ping),
            (hook(), Ping),
            (OutsideAgent, Ping),
            (hook(), Status),
            (User, Shutdown),
            (orchestrator(), Shutdown),
            (sub_orchestrator(), Shutdown),
            (worker(), Shutdown),
            (hook(), Shutdown),
            (OutsideAgent, Shutdown),
            (orchestrator(), AgentSpawn),
            (sub_orchestrator(), AgentSpawn),
            (worker(), AgentSpawn),
            (hook(), AgentSpawn),
            (OutsideAgent, AgentSpawn),
            (VerifiedApp, HookDeliver),
            (User, HookDeliver),
            (orchestrator(), HookDeliver),
            (sub_orchestrator(), HookDeliver),
            (worker(), HookDeliver),
            (OutsideAgent, HookDeliver),
        ]
    }

    #[test]
    fn pos_caps_table_yes_cells() {
        for (caller, op) in yes() {
            assert!(allowed(&caller, op), "{caller:?} {op:?}");
        }
    }

    #[test]
    fn neg_caps_table_no_cells() {
        for (caller, op) in no() {
            assert!(!allowed(&caller, op), "{caller:?} {op:?}");
        }
    }

    #[test]
    fn neg_app_never_gets_hook_deliver_and_cli_never_gets_shutdown() {
        assert!(!allowed(&VerifiedApp, HookDeliver));
        assert!(!allowed(&User, Shutdown));
    }

    #[test]
    fn neg_caps_table_covers_every_cell_once() {
        let callers: [Caller; 7] = [
            VerifiedApp,
            User,
            orchestrator(),
            sub_orchestrator(),
            worker(),
            hook(),
            OutsideAgent,
        ];
        let ops: [OpName; 6] = [Hello, Ping, Status, Shutdown, AgentSpawn, HookDeliver];
        let cells: Vec<(Caller, OpName)> = yes().into_iter().chain(no()).collect();
        assert_eq!(cells.len(), 42);
        for caller in &callers {
            for op in ops {
                let listed = cells.iter().filter(|(c, o)| c == caller && *o == op);
                assert_eq!(listed.count(), 1, "{caller:?} {op:?}");
            }
        }
    }
}
