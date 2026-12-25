//! Pure screen model: it filters an agent's output, models its terminal and reads Claude's
//! screen.
#![forbid(unsafe_code)]

pub mod confirm;
#[cfg(test)]
mod corpus;
pub mod dialog;
pub mod draft;
mod filter;
#[cfg(test)]
pub(crate) mod fixture;
mod footer;
pub use filter::{Filter, Profile};
pub mod keys;
pub mod marks;
pub mod mode;
pub mod prompt;
pub mod screen;
pub mod survey;
mod term;
pub use term::Term;
mod text;
pub mod turn;
