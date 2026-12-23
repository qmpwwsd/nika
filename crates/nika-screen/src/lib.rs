//! Pure screen model: SGR whitelist, output filter and parsers of Claude's terminal screen.
#![forbid(unsafe_code)]

// Task 3 of E4.1 cleans the prompt's texts with `nika_kernel::text::clean`; until then this
// keeps Cargo from reporting the dependency as unused.
use nika_kernel as _;

#[cfg(test)]
pub(crate) mod fixture;
pub mod screen;
mod text;
