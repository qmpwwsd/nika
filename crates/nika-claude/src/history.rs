//! The history of a transcript, as the app pages through it.
//!
//! Of a line only the keys an entry shows are read (rule 4). Every text comes from a file an agent
//! can write, so it is cleaned before it leaves here.

mod entries;

#[cfg(test)]
mod tests;
