//! What every feature shares: the request pipeline and its generic stages, the op table, the
//! channel server and the caller types. A shared part names no feature.

pub(crate) mod caller;
pub(crate) mod clock;
pub(crate) mod config_doc;
#[cfg(test)]
pub(crate) mod config_fixture;
pub(crate) mod deadline;
#[cfg(test)]
pub(crate) mod demo_project;
pub(crate) mod events;
pub(crate) mod fields;
pub(crate) mod fitting;
pub(crate) mod idle;
pub(crate) mod instance;
pub(crate) mod limiter;
pub(crate) mod log;
pub(crate) mod op_args;
pub(crate) mod optable;
pub(crate) mod own_file;
pub(crate) mod pipeline;
pub(crate) mod server;
mod slots;
pub(crate) mod stages;
pub(crate) mod takeover;
pub(crate) mod throttle;
