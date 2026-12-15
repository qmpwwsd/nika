//! The composition root: builds the op table and the pipeline from the features and serves the
//! channel with them. It is the one place that knows which stages there are and in what order.

use std::convert::Infallible;
use std::sync::Arc;

use nika_kernel::proto::{HostInfo, PROTO};
use nika_platform::channel::Listener;
use nika_platform::user::Owner;

use crate::features::host::{self, HostService};
use crate::features::sessions::{Caps, Identity, Sessions};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::Pipeline;
use crate::shared::server::Server;
use crate::shared::stages::{Args, Decode, Version};

/// Serves the clients that come in on `listener`, for ever, on the calling thread. Only
/// connections of `owner` are served; any other is dropped unread.
pub(crate) fn serve(listener: &Listener, owner: &Owner) -> Infallible {
    assemble(owner.clone()).serve(listener)
}

/// The server for `owner`: the host's ops and the stages in front of them.
fn assemble(owner: Owner) -> Server {
    let sessions = Arc::new(Sessions::new());
    let info = HostInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        pid: std::process::id(),
    };
    let service = Arc::new(HostService::new(info, Arc::clone(&sessions)));
    let table = Arc::new(host::register(OpTable::new(), &service));
    let pipeline = Arc::new(pipeline(&table, &sessions));
    Server::new(owner, pipeline, table)
}

/// The stages, in the fixed order of the spec's chain: decode, protocol version, caller identity,
/// role cap, argument check. The frame size is checked before the pipeline, and E1.3 puts the
/// rate limit between the cap and the argument check.
fn pipeline(table: &Arc<OpTable>, sessions: &Arc<Sessions>) -> Pipeline {
    let live = Arc::clone(sessions);
    Pipeline::new(vec![
        Box::new(Decode::new(table.ops())),
        Box::new(Version::new(PROTO, Box::new(move || live.agent_count()))),
        Box::new(Identity),
        Box::new(Caps),
        Box::new(Args::new(Arc::clone(table))),
    ])
}

#[cfg(test)]
mod tests {
    use nika_kernel::ops::OpName;

    use super::*;

    #[test]
    fn pos_stage_order_is_fixed() {
        let server = assemble(Owner::Uid(1000));
        assert_eq!(
            server.stage_names(),
            ["decode", "version", "identity", "caps", "args"]
        );
    }

    #[test]
    fn pos_the_host_serves_exactly_its_four_ops() {
        let table = Arc::new(host::register(
            OpTable::new(),
            &Arc::new(HostService::new(
                HostInfo {
                    version: "1".to_owned(),
                    pid: 1,
                },
                Arc::new(Sessions::new()),
            )),
        ));
        assert_eq!(
            table.ops(),
            [
                OpName::Hello,
                OpName::Ping,
                OpName::Status,
                OpName::Shutdown
            ]
        );
        // The ops without a handler in E1.2 are not served.
        assert!(table.get(OpName::AgentSpawn).is_none());
        assert!(table.get(OpName::HookDeliver).is_none());
    }
}
