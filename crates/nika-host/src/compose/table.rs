use std::sync::Arc;

use nika_kernel::proto::{HostInfo, Proto};
use nika_platform::user::Owner;

use super::reading::Reading;
use super::terminal;
use crate::features::agents::{self, AgentSpawner};
use crate::features::control::{self, ControlService};
use crate::features::hooks::{self as hook_ops, HookChannel};
use crate::features::host::{self, HostService, ViewService};
use crate::features::projects::{self, Projects};
use crate::features::sessions::{Caps, Identity, Rate, Sessions};
use crate::features::settings::{self, Lists, SettingsService};
use crate::shared::clock::Clock;
use crate::shared::limiter::{RATE_BURST, RATE_PER_SEC, RateLimiter};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::Pipeline;
use crate::shared::server::Server;
use crate::shared::stages::{Alive, Args, Decode, StillThere, Version};

/// The server for `owner`: the host's ops and the stages in front of them, announcing `proto`,
/// with `identity` deciding who each connection is and the rate limit counting by `clock`.
pub(super) fn assemble(
    owner: Owner,
    proto: Proto,
    identity: Identity,
    clock: Arc<dyn Clock>,
) -> Server {
    assemble_over(
        &Arc::new(Sessions::new()),
        owner,
        proto,
        identity,
        limiter_over(clock),
        Extras::default(),
    )
}

/// What a host's table has beyond the ops every server answers.
#[derive(Default)]
pub(super) struct Extras<'a> {
    /// Adds `agent.spawn`.
    pub(super) spawner: Option<&'a Arc<AgentSpawner>>,
    /// Adds `hook.deliver`.
    pub(super) hooks: Option<HookChannel>,
    /// Adds the `projects.*` ops.
    pub(super) projects: Option<&'a Arc<Projects>>,
    /// Adds `settings.get`, `settings.set` and `notices.seen`.
    pub(super) settings: Option<&'a Arc<SettingsService>>,
    /// Adds the ops of the lists the Settings page picks from.
    pub(super) lists: Option<&'a Arc<Lists>>,
    /// Adds `snapshot.get`, `subscribe` and `unsubscribe`.
    pub(super) views: Option<&'a Arc<ViewService>>,
    /// Adds the ops of history, commands, plugins, skills and the removed list.
    pub(super) reading: Option<&'a Reading>,
    /// Adds `session.view`, `session.resize` and `session.attach`.
    pub(super) control: Option<&'a Arc<ControlService>>,
    /// Reads a client again for the ops that ask for it; without it they are all refused.
    pub(super) still_there: Option<StillThere>,
}

impl<'a> Extras<'a> {
    /// All of them, as the host that serves has them.
    pub(super) fn of_the_host(
        spawner: &'a Arc<AgentSpawner>,
        hooks: HookChannel,
        projects: &'a Arc<Projects>,
        settings: &'a Arc<SettingsService>,
        lists: &'a Arc<Lists>,
    ) -> Self {
        Self {
            spawner: Some(spawner),
            hooks: Some(hooks),
            projects: Some(projects),
            settings: Some(settings),
            lists: Some(lists),
            views: None,
            reading: None,
            control: None,
            still_there: None,
        }
    }

    /// These, and the ops with which the app and the command line reach an agent's terminal,
    /// with the recheck of the client that `session.attach` asks for.
    pub(super) fn controlling(self, control: &'a Arc<ControlService>) -> Self {
        Self {
            control: Some(control),
            still_there: Some(terminal::still_there()),
            ..self
        }
    }

    /// These, and the ops of `reading`, when the host has it.
    pub(super) fn with_reading(self, reading: Option<&'a Reading>) -> Self {
        Self { reading, ..self }
    }

    /// These, and the ops that show the app the list of sessions.
    pub(super) fn showing(self, views: &'a Arc<ViewService>) -> Self {
        Self {
            views: Some(views),
            ..self
        }
    }
}

/// The rate limiter a host counts with (S7), by the time of `clock`.
pub(super) fn limiter_over(clock: Arc<dyn Clock>) -> Arc<RateLimiter> {
    Arc::new(RateLimiter::new(RATE_PER_SEC, RATE_BURST, clock))
}

/// The ops a server answers: the ones every server has, and those of the `extras`.
pub(super) fn op_table(sessions: &Arc<Sessions>, proto: Proto, extras: Extras<'_>) -> OpTable {
    let info = HostInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        pid: std::process::id(),
    };
    let service = Arc::new(HostService::new(info, Arc::clone(sessions), proto));
    let mut ops = host::register(OpTable::new(), &service);
    if let Some(spawner) = extras.spawner {
        ops = agents::register(ops, spawner);
    }
    if let Some(channel) = extras.hooks {
        ops = hook_ops::register(ops, sessions, channel);
    }
    if let Some(list) = extras.projects {
        ops = projects::register(ops, list);
    }
    if let Some(service) = extras.settings {
        ops = settings::register(ops, service);
    }
    if let Some(lists) = extras.lists {
        ops = settings::register_lists(ops, lists);
    }
    if let Some(views) = extras.views {
        ops = host::register_views(ops, views);
    }
    if let Some(reading) = extras.reading {
        ops = reading.register(ops);
    }
    if let Some(service) = extras.control {
        ops = control::register(ops, service);
    }
    ops
}

/// [`assemble`] over the agent table `sessions`, which the host's hook listener shares, and the
/// rate `limiter`, which the host keeps a hand on. The table also has the ops of the `extras`.
pub(super) fn assemble_over(
    sessions: &Arc<Sessions>,
    owner: Owner,
    proto: Proto,
    identity: Identity,
    limiter: Arc<RateLimiter>,
    extras: Extras<'_>,
) -> Server {
    // Fails closed: with no way to read a client again, no op that asks for it runs.
    let still_there = extras.still_there.clone();
    let still_there = still_there.unwrap_or_else(|| Arc::new(|_| false));
    let table = Arc::new(op_table(sessions, proto, extras));
    // The server reads each client at its accept as the `identity` stage reads processes.
    let arrivals = identity.clone();
    let pipeline = Arc::new(pipeline(
        &table,
        sessions,
        proto,
        identity,
        limiter,
        still_there,
    ));
    Server::new(owner, pipeline, table)
        .arriving(Arc::new(move |accepted| arrivals.arrive(accepted)))
}

/// The stages, in the fixed order of the spec's chain: decode, protocol version, caller identity,
/// role cap, rate limit (counting with `limiter`), client still there (`still_there`), argument
/// check. The frame size is checked before the pipeline.
pub(super) fn pipeline(
    table: &Arc<OpTable>,
    sessions: &Arc<Sessions>,
    proto: Proto,
    identity: Identity,
    limiter: Arc<RateLimiter>,
    still_there: StillThere,
) -> Pipeline {
    let live = Arc::clone(sessions);
    Pipeline::new(vec![
        Box::new(Decode::new(table.ops())),
        Box::new(Version::new(proto, Box::new(move || live.agent_count()))),
        Box::new(identity),
        Box::new(Caps),
        Box::new(Rate::new(limiter)),
        Box::new(Alive::new(Arc::clone(table), still_there)),
        Box::new(Args::new(Arc::clone(table))),
    ])
}
