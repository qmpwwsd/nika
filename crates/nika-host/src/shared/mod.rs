//! What every feature shares: the request pipeline and its generic stages, the op table, the
//! channel server and the caller types. A shared part names no feature.

pub(crate) mod caller;
pub(crate) mod clock;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 6 of E2.2 builds the store in compose")
)]
pub(crate) mod config_doc;
#[cfg(test)]
pub(crate) mod demo_project;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 6 of E2.2 reads the sections that use them")
)]
pub(crate) mod fields;
pub(crate) mod idle;
pub(crate) mod instance;
pub(crate) mod limiter;
pub(crate) mod log;
pub(crate) mod optable;
pub(crate) mod pipeline;
pub(crate) mod server;
mod slots;
pub(crate) mod stages;
pub(crate) mod throttle;
