//! Reads Rust sources for the rules: lists the files, blanks comments and literals, and pulls out
//! the paths.

use std::fs;
use std::path::{Path, PathBuf};

/// Every file below `dir`, sorted. Links are not followed; a missing folder has none.
pub(crate) fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => out.extend(files(&entry.path())),
            Ok(kind) if kind.is_file() => out.push(entry.path()),
            _ => {}
        }
    }
    out.sort();
    out
}

/// Every `.rs` file below `dir`, sorted.
pub(crate) fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let is_rust = |p: &PathBuf| p.extension().is_some_and(|e| e == "rs");
    files(dir).into_iter().filter(is_rust).collect()
}

/// `src` with every comment and every string and char literal blanked, line breaks kept.
pub(crate) fn code_only(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < chars.len() {
        let end = blank_end(&chars, i);
        if end > i {
            let blank = |&c: &char| if c == '\n' { '\n' } else { ' ' };
            out.extend(chars[i..end].iter().map(blank));
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Where the comment or literal that starts at `i` ends; `i` when none starts there.
fn blank_end(c: &[char], i: usize) -> usize {
    let next = c.get(i + 1).copied();
    match c[i] {
        '/' if next == Some('/') => (i..c.len()).find(|&j| c[j] == '\n').unwrap_or(c.len()),
        '/' if next == Some('*') => block_comment_end(c, i),
        '"' => string_end(c, i + 1),
        '\'' => char_end(c, i),
        'r' | 'b' | 'c' if i == 0 || !is_word(c[i - 1]) => prefixed_end(c, i),
        _ => i,
    }
}

/// The end of the block comment at `i`; block comments nest.
fn block_comment_end(c: &[char], i: usize) -> usize {
    let (mut j, mut depth) = (i + 2, 1);
    while j < c.len() && depth > 0 {
        match (c[j], c.get(j + 1)) {
            ('/', Some('*')) => (j, depth) = (j + 2, depth + 1),
            ('*', Some('/')) => (j, depth) = (j + 2, depth - 1),
            _ => j += 1,
        }
    }
    j
}

/// The end of a quoted string whose content starts at `from`.
fn string_end(c: &[char], from: usize) -> usize {
    let mut j = from;
    while j < c.len() {
        match c[j] {
            '\\' => j += 2,
            '"' => return j + 1,
            _ => j += 1,
        }
    }
    c.len()
}

/// The end of the char literal at `i`; `i` for a lifetime or a loop label.
fn char_end(c: &[char], i: usize) -> usize {
    match c.get(i + 1) {
        Some('\\') => {
            let close = (i + 3..c.len()).find(|&j| c[j] == '\'');
            close.map_or(c.len(), |j| j + 1)
        }
        Some(_) if c.get(i + 2) == Some(&'\'') => i + 3,
        _ => i,
    }
}

/// The end of a literal with a prefix (`b'x'`, `b"…"`, `c"…"`, `r#"…"#`, `br"…"`) at `i`; `i` when
/// the letter starts something else.
fn prefixed_end(c: &[char], i: usize) -> usize {
    let mut j = i + usize::from(c[i] != 'r');
    let raw = c.get(j) == Some(&'r');
    j += usize::from(raw);
    let hashes = c[j..].iter().take_while(|&&x| x == '#').count();
    if raw {
        j += hashes;
    }
    match c.get(j) {
        Some('"') if raw => raw_end(c, j + 1, hashes),
        Some('"') => string_end(c, j + 1),
        Some('\'') if c[i] == 'b' && !raw => char_end(c, j),
        _ => i,
    }
}

/// The end of a raw string whose content starts at `from` and closes with `hashes` `#`.
fn raw_end(c: &[char], from: usize, hashes: usize) -> usize {
    let closes =
        |j: usize| c[j] == '"' && c[j + 1..].iter().take_while(|&&x| x == '#').count() >= hashes;
    let close = (from..c.len()).find(|&j| closes(j));
    close.map_or(c.len(), |j| j + 1 + hashes)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_name(token: &str) -> bool {
    !token.is_empty() && token.chars().all(is_word)
}

/// The words and punctuation marks of blanked code (`::` is one mark), each with its line.
fn tokens(code: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    for (n, line) in code.lines().enumerate() {
        let mut rest = line.trim_start();
        while let Some(first) = rest.chars().next() {
            let len = if is_word(first) {
                rest.find(|c| !is_word(c)).unwrap_or(rest.len())
            } else if rest.starts_with("::") {
                2
            } else {
                first.len_utf8()
            };
            out.push((n + 1, &rest[..len]));
            rest = rest[len..].trim_start();
        }
    }
    out
}

/// The token at `i`, or nothing past the end.
fn text<'a>(t: &[(usize, &'a str)], i: usize) -> &'a str {
    t.get(i).map_or("", |token| token.1)
}

/// A `use` or `extern crate` statement starts at `i`; `use<'a>` captures and `r#use` do not count.
fn starts_use(t: &[(usize, &str)], i: usize) -> bool {
    let before = i.checked_sub(1).map_or("", |j| text(t, j));
    match text(t, i) {
        "use" => text(t, i + 1) != "<" && before != "#",
        "crate" => before == "extern",
        _ => false,
    }
}

/// For each token, the names of the `mod name { … }` blocks around it, outermost first.
fn inline_modules<'a>(t: &[(usize, &'a str)]) -> Vec<Vec<&'a str>> {
    // One entry per open brace: the module's name when the brace opens one.
    let mut open: Vec<Option<&str>> = Vec::new();
    let mut out = Vec::with_capacity(t.len());
    for i in 0..t.len() {
        out.push(open.iter().flatten().copied().collect());
        match text(t, i) {
            "{" => open.push((i >= 2 && text(t, i - 2) == "mod").then(|| text(t, i - 1))),
            "}" => {
                open.pop();
            }
            _ => {}
        }
    }
    out
}

/// A child module that a file declares, with the inline modules around the declaration.
type Child<'a> = (Vec<&'a str>, &'a str);

/// The `mod name;` and `mod name { … }` declarations of the whole file, wherever they stand.
fn child_modules<'a>(t: &[(usize, &'a str)], inline: &[Vec<&'a str>]) -> Vec<Child<'a>> {
    let declares = |&i: &usize| {
        let raw = i.checked_sub(1).is_some_and(|j| text(t, j) == "#");
        text(t, i) == "mod"
            && !raw
            && is_name(text(t, i + 1))
            && matches!(text(t, i + 2), ";" | "{")
    };
    let found = (0..t.len()).filter(declares);
    found.map(|i| (inline[i].clone(), text(t, i + 1))).collect()
}

/// `path` with a leading `self`, `super` or child module replaced by what it names. `module` is the
/// file's module path, `inline` the modules around the statement and `children` the modules that
/// the file declares: only one declared in the module of the statement is in scope there.
fn absolute(module: &[&str], inline: &[&str], children: &[Child<'_>], path: &str) -> String {
    let (names, alias) = path.split_at(path.find(' ').unwrap_or(path.len()));
    let mut base = [module, inline].concat();
    let mut segments = names.split("::").peekable();
    if segments.next_if_eq(&"self").is_none() {
        let in_scope = |first: &&str| {
            let here = |(scope, name): &Child<'_>| scope == inline && name == first;
            children.iter().any(here)
        };
        if segments.peek() == Some(&"super") {
            while segments.next_if_eq(&"super").is_some() {
                base.pop();
            }
        } else if !segments.peek().is_some_and(in_scope) {
            return path.to_owned();
        }
    }
    base.extend(segments);
    base.join("::") + alias
}

/// Every path of every `use` statement (braces, `self` and `as` flattened; an alias stays as
/// ` as name`), with the line of the statement. `extern crate a as b;` counts as `use a as b;`.
/// `self`, `super` and the child modules that the file declares are resolved from `module`, the
/// file's module path, plus the inline modules around the statement.
pub(crate) fn use_paths(code: &str, module: &[&str]) -> Vec<(usize, String)> {
    let t = tokens(code);
    let inline = inline_modules(&t);
    let children = child_modules(&t, &inline);
    let mut out = Vec::new();
    for (i, &(line, _)) in t.iter().enumerate() {
        if starts_use(&t, i) {
            let mut leaves = Vec::new();
            tree(&t, &mut (i + 1), "", &mut leaves);
            let resolve = |path: &String| absolute(module, &inline[i], &children, path);
            out.extend(leaves.iter().map(|path| (line, resolve(path))));
        }
    }
    out
}

/// Parses the use tree at `*at` below `prefix` and pushes its leaves.
fn tree(t: &[(usize, &str)], at: &mut usize, prefix: &str, out: &mut Vec<String>) {
    let mut path = prefix.to_owned();
    loop {
        let word = text(t, *at);
        match word {
            "::" => {}
            "{" => {
                *at += 1;
                return group(t, at, &path, out);
            }
            "*" => {
                *at += 1;
                path = join(&path, word);
                break;
            }
            // `{self}` names the prefix itself.
            "self" if !path.is_empty() => {}
            "as" => break,
            _ if is_name(word) => path = join(&path, word),
            _ => break,
        }
        *at += 1;
    }
    if text(t, *at) == "as" {
        path = format!("{path} as {}", text(t, *at + 1));
        *at += 2;
    }
    if !path.is_empty() {
        out.push(path);
    }
}

/// Parses the members of a `{…}` group whose opening brace is behind `*at`.
fn group(t: &[(usize, &str)], at: &mut usize, prefix: &str, out: &mut Vec<String>) {
    while text(t, *at) != "}" {
        let before = *at;
        tree(t, at, prefix, out);
        if text(t, *at) == "," {
            *at += 1;
        }
        // Malformed or unfinished code must not loop.
        if *at == before {
            return;
        }
    }
    *at += 1;
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}::{name}")
    }
}

/// Every path of two or more segments outside `use` statements, with its line. A leading `::` is
/// dropped, and `self`, `super` and child modules are resolved as in [`use_paths`].
pub(crate) fn qualified_paths(code: &str, module: &[&str]) -> Vec<(usize, String)> {
    let t = tokens(code);
    let inline = inline_modules(&t);
    let children = child_modules(&t, &inline);
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        if starts_use(&t, i) {
            while i < t.len() && text(&t, i) != ";" {
                i += 1;
            }
        } else if is_name(text(&t, i)) {
            let mut end = i;
            while text(&t, end + 1) == "::" && is_name(text(&t, end + 2)) {
                end += 2;
            }
            if end > i {
                let path: String = t[i..=end].iter().map(|token| token.1).collect();
                out.push((t[i].0, absolute(module, &inline[i], &children, &path)));
                i = end;
            }
        }
        i += 1;
    }
    out
}
