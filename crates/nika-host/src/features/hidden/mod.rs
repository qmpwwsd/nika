//! The `hidden` feature: the sessions and folders the user removed from the list.

mod api;
#[cfg(test)]
mod api_tests;
mod app;
mod domain;
mod infra;
#[cfg(test)]
mod tests;

#[cfg_attr(
    not(test),
    expect(
        unused_imports,
        reason = "Task 15 of E3.2 builds the host's table with it"
    )
)]
pub(crate) use api::register;
pub(crate) use app::HiddenService;
pub(crate) use infra::file::HiddenStore;
// For the tests of the view service, which is above this feature.
#[cfg(test)]
pub(crate) use domain::store::Target;
#[cfg(test)]
pub(crate) use infra::fake::FakeHiddenFile;
