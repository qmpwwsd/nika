//! The one module that prints. A line is made of fixed words and error kinds, never of text the OS
//! supplies or of a path.

use std::fmt;
use std::io::{self, Write};

/// Writes `line` to stderr, after the program's name.
pub(crate) fn error(line: fmt::Arguments<'_>) {
    // Nothing more can be done when stderr cannot be written.
    let _ = writeln!(io::stderr().lock(), "nika: {line}");
}
