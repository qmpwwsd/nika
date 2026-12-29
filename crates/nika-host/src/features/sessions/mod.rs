//! The `sessions` feature: who a connection is, what it may ask, and the agents the host knows.
//!
//! `Caller` and `AgentRole` are plain values that live in `shared` so the pipeline can carry them;
//! this facade is where the other features name them.

mod app;
mod domain;
mod infra;

#[cfg(test)]
pub(crate) use crate::shared::caller::AgentRole;
pub(crate) use crate::shared::caller::Caller;
pub(crate) use app::{CHUNK_MAX, ClaimError, EndReason, Next, VIEWERS_MAX, Viewer, WatchError};
pub(crate) use app::{Caps, Identity, Rate, Sessions, StartLog, StartPorts};
pub(crate) use app::{GuardedWriter, Hands, Held, Interrupt, OwnStroke, Wait, type_command};
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use app::{Rig, Terminal, Waits};
#[cfg(test)]
pub(crate) use domain::agent::AgentRecord;
pub(crate) use domain::agent::OwnedSession;
#[cfg(test)]
pub(crate) use domain::caps::allowed;
#[cfg(test)]
pub(crate) use domain::identity::{AcceptedView, AgentLookup, AgentRoot, ChainResult, PeerFacts};
pub(crate) use domain::identity::{NoAgents, PeerIdentity};
pub(crate) use domain::press::{
    InputPiece, KEYS_MAX, LiveInput, NamedKey, PASTE_MAX, Stroke, TEXT_MAX, chunks, classify,
    paste_text, typed_text,
};
pub(crate) use domain::reading::{Ask, FooterRead, Reading, VimRead};
pub(crate) use domain::refused::Refused;
#[cfg(test)]
pub(crate) use domain::runtime::LaunchPlan;
pub(crate) use domain::runtime::{
    AgentRuntime, ExitObserver, HookOutcome, HookTarget, LaunchSpec, RawHook,
};
#[cfg(test)]
pub(crate) use domain::start::{OnExit, PtySpawn, SpawnError, Spawned};
pub(crate) use domain::start::{StartError, Started};
#[cfg(test)]
pub(crate) use domain::status::{AgentEvent, AgentState};
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use domain::terminal::ProgramEnd;
pub(crate) use domain::terminal::TermIoError;
#[cfg(test)]
pub(crate) use domain::terminal::TerminalSink;
#[cfg(test)]
pub(crate) use domain::terminal::fake::FakeScreens;
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use domain::terminal::fake::{
    FakeInput, FakeResize, FakeScreen, PortRecord, ScreenRecord, read,
};
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use domain::terminal::{Output, ScreenModel, Screens};
pub(crate) use domain::terminal::{TermSize, View};
pub(crate) use infra::claude::ClaudeRuntime;
#[cfg(test)]
pub(crate) use infra::fake::FakePeerIdentity;
pub(crate) use infra::minter::RandomMinter;
pub(crate) use infra::peer::OsPeerIdentity;
pub(crate) use infra::pty::PortablePtySpawn;
pub(crate) use infra::screen::VtScreens;
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use infra::screen_contract::holds as screen_contract;
