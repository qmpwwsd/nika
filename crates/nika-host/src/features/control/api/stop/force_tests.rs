//! `session.end` with `force: true`, through the op as the host registers it: it is Force end,
//! which types nothing.

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use fake_claude::machine::Setup;
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use nika_kernel::proto::Request;
use serde_json::{Value, json};

// The api's own `register`: the feature's root is above this layer.
use super::super::register;
use crate::features::control::app::{Activity, ControlService};
use crate::features::sessions::{Rig, Sessions, read};
use crate::shared::caller::Caller;
use crate::shared::clock::Clock;
use crate::shared::events::EventBus;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, RequestCtx};

const WAIT: Duration = Duration::from_secs(5);

/// The op for `caller` over an idle Claude. The test clock goes on while it runs, so that an End
/// that types would finish and not hang.
fn force(
    rig: &Rig,
    table: &Arc<OpTable>,
    id: &AgentId,
    caller: Caller,
) -> Result<Value, ErrorBody> {
    let (done, answer) = mpsc::channel();
    let (table, args) = (
        Arc::clone(table),
        json!({"agent": id.as_str(), "force": true}),
    );
    thread::spawn(move || {
        let entry = table.get(OpName::SessionEnd).expect("registered");
        (entry.check)(&args).expect("arguments");
        let mut ctx = RequestCtx::new(ConnInfo::test());
        ctx.caller = Some(caller);
        ctx.req = Some(Request {
            v: 1,
            id: 1,
            op: OpName::SessionEnd.as_str().to_owned(),
            args,
        });
        done.send((entry.run)(&ctx))
    });
    let since = Instant::now();
    loop {
        if let Ok(answer) = answer.recv_timeout(Duration::from_millis(5)) {
            return answer;
        }
        assert!(since.elapsed() < WAIT, "no answer");
        rig.advance(10);
    }
}

#[test]
fn neg_force_on_the_wire_is_force_end_and_never_types_an_exit() {
    let rig = Rig::new(Setup::default());
    let sessions = Arc::new(Sessions::new());
    let id = AgentId::from_bytes([0x33; 8]);
    let clock: Arc<dyn Clock> = rig.clock.clone();
    sessions.add_terminal(id.clone(), Arc::clone(&rig.terminal), Arc::clone(&clock));
    let activity = Activity::new(EventBus::new(), clock);
    let service = Arc::new(ControlService::new(sessions, activity));
    let table = Arc::new(register(OpTable::new(), &service));

    let app = force(&rig, &table, &id, Caller::VerifiedApp).expect_err("refused");
    assert_eq!(app.reason.as_deref(), Some("not-ended-yet"), "{app:?}");

    let user = force(&rig, &table, &id, Caller::User).expect_err("refused");
    assert_eq!(user.code, ErrorCode::Forbidden);

    assert_eq!(read(&rig.machine).log(), Vec::<Vec<u8>>::new());
}
