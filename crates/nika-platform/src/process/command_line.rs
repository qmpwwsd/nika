//! The command line and the environment block `CreateProcessW` takes, as UTF-16. No OS call is
//! made here, so the rules are tested on every OS; only the Windows start uses them.

use std::io;
use std::iter;

/// A tab, a line feed and a vertical tab: with a space, what parts the arguments of a line.
const TAB: u16 = 0x09;
const LINE_FEED: u16 = 0x0a;
const VERTICAL_TAB: u16 = 0x0b;
/// A space.
const SPACE: u16 = 0x20;
/// `"`.
const QUOTE: u16 = 0x22;
/// `=`.
const EQUALS: u16 = 0x3d;
/// `\`.
const BACKSLASH: u16 = 0x5c;

/// The command line of the program `exe` and its arguments, NUL-terminated, so that the program
/// reads back exactly these arguments.
///
/// # Errors
///
/// `InvalidInput` for a NUL anywhere, a quote in `exe`, or a batch file as `exe`: Windows runs
/// one through its shell, which would read the arguments once more (rule 3).
pub(super) fn command_line(exe: &[u16], args: &[Vec<u16>]) -> io::Result<Vec<u16>> {
    if exe.contains(&0) || exe.contains(&QUOTE) || is_batch_file(exe) {
        return Err(invalid("the program's name cannot be run"));
    }
    // The program's name is read by a simpler rule, to the next quote: it is never escaped.
    let mut line = vec![QUOTE];
    line.extend_from_slice(exe);
    line.push(QUOTE);
    for arg in args {
        if arg.contains(&0) {
            return Err(invalid("an argument cannot hold a NUL"));
        }
        line.push(SPACE);
        push_argument(&mut line, arg);
    }
    line.push(0);
    Ok(line)
}

/// Adds `arg` to `line` by the rule of the Microsoft C runtime: quoted when it is empty or holds
/// a space, a tab, a line break or a quote; inside the quotes backslashes are doubled before a
/// quote and at the end, and a quote gets one backslash more.
fn push_argument(line: &mut Vec<u16>, arg: &[u16]) {
    let parting = [SPACE, TAB, LINE_FEED, VERTICAL_TAB, QUOTE];
    if !arg.is_empty() && !arg.iter().any(|unit| parting.contains(unit)) {
        line.extend_from_slice(arg);
        return;
    }
    line.push(QUOTE);
    // The backslashes just written, which a quote would turn into escapes.
    let mut backslashes = 0;
    for &unit in arg {
        if unit == BACKSLASH {
            backslashes += 1;
        } else {
            if unit == QUOTE {
                line.extend(iter::repeat_n(BACKSLASH, backslashes + 1));
            }
            backslashes = 0;
        }
        line.push(unit);
    }
    line.extend(iter::repeat_n(BACKSLASH, backslashes));
    line.push(QUOTE);
}

/// Whether `exe` names a `.bat` or `.cmd` file, once the trailing dots and spaces that Windows
/// drops from a name are gone.
fn is_batch_file(exe: &[u16]) -> bool {
    let name = String::from_utf16_lossy(exe);
    name.trim_end_matches(['.', ' '])
        .rsplit_once('.')
        .is_some_and(|(_, extension)| {
            extension.eq_ignore_ascii_case("bat") || extension.eq_ignore_ascii_case("cmd")
        })
}

/// The environment block of a new process with exactly the variables `vars`, as name and value:
/// each `name=value` ends with a NUL, sorted by name ignoring the case, and one more NUL ends
/// the block, which holds two when there is no variable.
///
/// # Errors
///
/// `InvalidInput` for a NUL, an empty name or a `=` in a name.
pub(super) fn env_block(vars: &[(Vec<u16>, Vec<u16>)]) -> io::Result<Vec<u16>> {
    if vars.iter().any(|(name, value)| {
        name.is_empty() || name.contains(&0) || name.contains(&EQUALS) || value.contains(&0)
    }) {
        return Err(invalid("an environment variable cannot be written"));
    }
    let mut sorted: Vec<_> = vars.iter().collect();
    sorted.sort_by_cached_key(|(name, _)| upper_case(name));
    let mut block = Vec::new();
    for (name, value) in sorted {
        block.extend_from_slice(name);
        block.push(EQUALS);
        block.extend_from_slice(value);
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

/// `name` with its ASCII letters in upper case, the order Windows sorts an environment in.
fn upper_case(name: &[u16]) -> Vec<u16> {
    name.iter()
        .map(|&unit| match unit {
            0x61..=0x7a => unit - 0x20,
            _ => unit,
        })
        .collect()
}

fn invalid(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, what)
}

#[cfg(test)]
mod tests;
