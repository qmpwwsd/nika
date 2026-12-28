//! What the host answers about itself: the use cases behind its own ops, and the order in which it
//! hardens its process and listens.

use std::sync::Arc;

use nika_kernel::error::ErrorBody;
use nika_kernel::ids::{AgentName, ProjectKey};
use nika_kernel::proto::{HelloReply, HostInfo, Proto, StatusData, Topic};
use nika_kernel::view::Snapshot;
use serde_json::{Value, to_value};

use crate::features::hidden::HiddenService;
use crate::features::host::domain::{self, Hardening, HardeningError, ShutdownArgs};
use crate::features::index::Index;
use crate::features::sessions::{Caller, Sessions};
use crate::shared::events::EventBus;

/// Hardens the host and only then runs `listen`, which is what binds its listener (S3): a host
/// that cannot be hardened never listens.
///
/// # Errors
///
/// The error of the hardening, and then `listen` has not run; else what `listen` gives.
pub(crate) fn harden_then<T, E: From<HardeningError>>(
    hardening: &dyn Hardening,
    listen: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    hardening.apply()?;
    listen()
}

/// What the app is shown of the host: the list of sessions, asked for or pushed.
pub(crate) struct ViewService {
    index: Arc<Index>,
    hidden: Arc<HiddenService>,
    bus: Arc<EventBus>,
}

impl ViewService {
    /// The views of `index` without what `hidden` removed, pushed through `bus`.
    pub(crate) const fn new(
        index: Arc<Index>,
        hidden: Arc<HiddenService>,
        bus: Arc<EventBus>,
    ) -> Self {
        Self { index, hidden, bus }
    }

    /// The list of sessions as it is now.
    pub(crate) fn snapshot(&self) -> Snapshot {
        self.index.snapshot(&self.hidden.removed())
    }

    /// Publishes the list of sessions when a connection asked for it, and reads nothing when none
    /// did. The bus sends a list only to a connection that does not have it yet.
    pub(crate) fn tick(&self) {
        if !self.bus.wanted(Topic::Agents) {
            return;
        }
        // A snapshot is plain data with text keys, so it always encodes.
        if let Ok(list) = to_value(self.snapshot()) {
            self.bus.publish(Topic::Agents, list);
        }
    }
}

/// The host's view of itself and of the agents it runs.
pub(crate) struct HostService {
    info: HostInfo,
    sessions: Arc<Sessions>,
    proto: Proto,
}

impl HostService {
    /// A service for a host described by `info` that knows `sessions` and announces `proto`.
    pub(crate) const fn new(info: HostInfo, sessions: Arc<Sessions>, proto: Proto) -> Self {
        Self {
            info,
            sessions,
            proto,
        }
    }

    /// The reply to the `hello` of `caller`; `agent` is the project and name of the agent the
    /// caller is, or is the hook of.
    pub(crate) fn hello(
        &self,
        caller: &Caller,
        agent: Option<(ProjectKey, AgentName)>,
    ) -> HelloReply {
        domain::hello_reply(&self.info, self.proto, caller.kind(), agent)
    }

    /// The agents `caller` may see.
    pub(crate) fn status(&self, caller: &Caller) -> StatusData {
        domain::status_reply(self.sessions.rows(caller))
    }

    /// The reply to `shutdown`, which `caps` lets only the verified app ask. The server stops the
    /// host once it has sent a reply that allows it. While an agent runs and `end_agents` is not
    /// set, the answer is `conflict` `not-idle` and the host keeps running (T8-2): the agents and
    /// the holds the host keeps for them stay as they are. An allowed shutdown takes no new agent
    /// from the count on, so no start slips in while the host stops.
    pub(crate) fn shutdown(&self, args: ShutdownArgs) -> Result<Value, ErrorBody> {
        domain::shutdown_reply(self.sessions.close_door(args.end_agents), args)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::RefCell;
    use std::io;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::time::Duration;

    use nika_kernel::error::ErrorCode;
    use nika_kernel::ids::{AgentId, AgentToken, HookToken, ModelId, SessionId};
    use nika_kernel::proto::{CallerKind, Event, PROTO};
    use serde_json::json;

    use super::*;
    use crate::features::hidden::{FakeHiddenFile, Target};
    use crate::features::index::{FakeGit, FakeSource, IndexPorts, NoGeneral};
    use crate::features::projects::{OsFolders, Projects, ProjectsSection};
    use crate::features::sessions::{AgentEvent, AgentRecord, AgentRole, AgentState};
    use crate::features::settings::{SettingsSection, SettingsService};
    use crate::shared::clock::FakeClock;
    use crate::shared::config_fixture::ConfigDir;
    use crate::shared::events::Mailbox;

    /// A view service over a fake of Claude's files and a config folder of its own.
    pub(crate) struct Views {
        _config: ConfigDir,
        pub(crate) source: Arc<FakeSource>,
        pub(crate) sessions: Arc<Sessions>,
        pub(crate) hidden: Arc<HiddenService>,
        pub(crate) bus: Arc<EventBus>,
        pub(crate) service: Arc<ViewService>,
    }

    pub(crate) fn views() -> Views {
        let config = ConfigDir::new();
        let clock = Arc::new(FakeClock::new());
        let store = Arc::new(config.store(
            vec![Arc::new(SettingsSection), Arc::new(ProjectsSection)],
            clock.clone(),
        ));
        let source = Arc::new(FakeSource::default());
        let sessions = Arc::new(Sessions::new());
        let projects = Arc::new(Projects::new(
            store.clone(),
            Arc::new(OsFolders),
            clock.clone(),
            None,
        ));
        let index = Arc::new(Index::new(IndexPorts {
            source: source.clone(),
            sessions: sessions.clone(),
            projects: projects.clone(),
            settings: Arc::new(SettingsService::new(store)),
            general: Arc::new(NoGeneral),
            git: Arc::new(FakeGit::default()),
            clock: clock.clone(),
            home: None,
            temp_root: None,
        }));
        let hidden = Arc::new(HiddenService::new(
            Arc::new(FakeHiddenFile::default()),
            index.clone(),
            projects,
            clock,
        ));
        let bus = EventBus::new();
        let service = Arc::new(ViewService::new(index, hidden.clone(), Arc::clone(&bus)));
        Views {
            _config: config,
            source,
            sessions,
            hidden,
            bus,
            service,
        }
    }

    /// The events waiting in `mailbox`, with a limit so that a missing one fails the test.
    fn events(mailbox: &Arc<Mailbox>) -> Vec<Event> {
        let (send, receive) = mpsc::channel();
        let taking = Arc::clone(mailbox);
        std::thread::spawn(move || send.send(taking.next()));
        receive
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn pos_the_view_leaves_out_what_was_removed() {
        let views = views();
        let session = SessionId::parse("11111111-1111-4111-8111-111111111111").unwrap();
        let agent = AgentId::from_bytes([1; 8]);
        views
            .sessions
            .insert(AgentRecord {
                id: agent.clone(),
                project: ProjectKey::parse("1111111111111111").unwrap(),
                name: AgentName::parse("agent-1").unwrap(),
                model: ModelId::parse("claude-haiku-5-5").unwrap(),
                role: AgentRole::Agent,
                session: session.clone(),
                process: None,
                agent_token: AgentToken::from_bytes([1; 32]),
                hook_token: HookToken::from_bytes([1; 32]),
                state: AgentState::started(1_000),
            })
            .unwrap();
        views
            .sessions
            .apply(&agent, AgentEvent::Exited { code: Some(0) }, None, 2_000)
            .unwrap();
        assert_eq!(views.service.snapshot().hidden, 0);

        views.hidden.remove(Target::Session(session)).unwrap();

        assert_eq!(views.service.snapshot().hidden, 1);
    }

    #[test]
    fn neg_a_tick_without_a_subscriber_reads_nothing() {
        let views = views();
        let unsubscribed = views.bus.mailbox();

        views.service.tick();

        assert_eq!(views.source.reads.load(Ordering::SeqCst), 0);
        drop(unsubscribed);
    }

    #[test]
    fn pos_a_tick_publishes_the_snapshot() {
        let views = views();
        let mailbox = views.bus.mailbox();
        mailbox.subscribe(&[Topic::Agents]);

        views.service.tick();

        let events = events(&mailbox);
        assert_eq!((events[0].ev.as_str(), events[0].seq), ("agents", 1));
        let snapshot = serde_json::to_value(views.service.snapshot()).unwrap();
        assert_eq!(events[0].data, snapshot);
    }

    /// Records that it was applied and answers `result`.
    struct Recording<'a> {
        calls: &'a RefCell<Vec<&'static str>>,
        result: Result<(), HardeningError>,
    }

    impl Hardening for Recording<'_> {
        fn apply(&self) -> Result<(), HardeningError> {
            self.calls.borrow_mut().push("harden");
            self.result
        }

        fn policy(&self) -> &'static str {
            "recording"
        }
    }

    /// Runs [`harden_then`] with a port that answers `result` and a listener that records itself,
    /// and gives the calls made and the outcome.
    fn run_both(
        result: Result<(), HardeningError>,
    ) -> (Vec<&'static str>, Result<(), HardeningError>) {
        let calls = RefCell::new(Vec::new());
        let hardening = Recording {
            calls: &calls,
            result,
        };
        let outcome = harden_then(&hardening, || {
            calls.borrow_mut().push("bind");
            Ok(())
        });
        (calls.into_inner(), outcome)
    }

    #[test]
    fn pos_hardening_runs_before_the_listener_binds() {
        let (calls, outcome) = run_both(Ok(()));
        assert_eq!(calls, ["harden", "bind"]);
        assert_eq!(outcome, Ok(()));
    }

    #[test]
    fn neg_hardening_error_stops_the_host_before_bind() {
        let refused = HardeningError {
            kind: io::ErrorKind::PermissionDenied,
            code: Some(5),
        };
        let (calls, outcome) = run_both(Err(refused));
        assert_eq!(calls, ["harden"]);
        assert_eq!(outcome, Err(refused));
    }

    fn service() -> HostService {
        let info = HostInfo {
            version: "1.0.0-dev.1".to_owned(),
            pid: 4242,
        };
        HostService::new(info, Arc::new(Sessions::new()), PROTO)
    }

    #[test]
    fn pos_hello_tells_the_user_what_the_host_is() {
        let reply = service().hello(&Caller::User, None);
        assert_eq!(reply.host.pid, 4242);
        assert_eq!(reply.caller.kind, CallerKind::User);
        assert_eq!((reply.caller.project, reply.caller.name), (None, None));
    }

    #[test]
    fn pos_status_of_a_host_with_no_agents_is_empty() {
        assert_eq!(service().status(&Caller::User).agents, Vec::new());
    }

    #[test]
    fn pos_shutdown_of_a_host_with_no_agents_is_empty_either_way() {
        for end_agents in [false, true] {
            let reply = service().shutdown(ShutdownArgs { end_agents });
            assert_eq!(reply, Ok(json!({})), "{end_agents}");
        }
    }

    /// A running agent of the table's own, for the tests of `shutdown`.
    fn running_agent() -> AgentRecord {
        AgentRecord {
            id: AgentId::from_bytes([1; 8]),
            project: ProjectKey::parse("2222222222222222").unwrap(),
            name: AgentName::parse("demo").unwrap(),
            model: ModelId::parse("claude-haiku-5-5").unwrap(),
            role: AgentRole::Agent,
            session: SessionId::from_random([1; 16]),
            process: None,
            agent_token: AgentToken::from_bytes([1; 32]),
            hook_token: HookToken::from_bytes([2; 32]),
            state: AgentState::started(1_000),
        }
    }

    #[test]
    fn neg_shutdown_without_end_agents_while_an_agent_lives_is_not_idle() {
        let sessions = Arc::new(Sessions::new());
        sessions.insert(running_agent()).unwrap();
        let info = HostInfo {
            version: "1.0.0-dev.1".to_owned(),
            pid: 4242,
        };
        let service = HostService::new(info, sessions, PROTO);

        let kept = service.shutdown(ShutdownArgs { end_agents: false });
        let ended = service.shutdown(ShutdownArgs { end_agents: true });

        let not_idle = ErrorBody {
            code: ErrorCode::Conflict,
            reason: Some("not-idle".to_owned()),
            detail: None,
        };
        assert_eq!(kept, Err(not_idle));
        assert_eq!(ended, Ok(json!({})));
    }

    #[test]
    fn neg_a_start_after_the_door_closed_is_refused_and_a_refused_shutdown_leaves_it_open() {
        let sessions = Arc::new(Sessions::new());
        sessions.insert(running_agent()).unwrap();
        let info = HostInfo {
            version: "1.0.0-dev.1".to_owned(),
            pid: 4242,
        };
        let service = HostService::new(info, Arc::clone(&sessions), PROTO);
        let another = |n: u8| AgentRecord {
            id: AgentId::from_bytes([n; 8]),
            name: AgentName::parse(&format!("demo-{n}")).unwrap(),
            ..running_agent()
        };

        service
            .shutdown(ShutdownArgs { end_agents: false })
            .expect_err("an agent lives");
        let after_refusal = sessions.insert(another(2));
        service.shutdown(ShutdownArgs { end_agents: true }).unwrap();
        let after_shutdown = sessions.insert(another(3));

        assert_eq!(after_refusal, Ok(()));
        assert!(after_shutdown.is_err());
    }
}
