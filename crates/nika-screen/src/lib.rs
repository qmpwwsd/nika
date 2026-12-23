//! Pure screen model: SGR whitelist, output filter and parsers of Claude's terminal screen.
#![forbid(unsafe_code)]

#[cfg(test)]
pub(crate) mod fixture;
mod footer;
pub mod mode;
pub mod screen;
mod text;
