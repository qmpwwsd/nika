//! The header of a command or skill file: `key: value` lines between a first line `---` and the
//! next one, as `parseFrontmatter` of 0.x reads them. No YAML library: the few keys nika reads
//! are scalars, and a `description` may be a block.

use std::collections::BTreeMap;

/// The bytes of a file a header is looked for in (rule 4).
pub const HEAD_MAX: usize = 4096;

/// What the head of a file says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Header {
    /// It has no header.
    None,
    /// It starts a header that is not closed within [`HEAD_MAX`] bytes: a line that is not seen
    /// could hide the file, so the file is not listed.
    Unclosed,
    /// The `key: value` lines of the header.
    Fields(BTreeMap<String, String>),
}

/// The header of `text`, of which only the first [`HEAD_MAX`] bytes are looked at. Quotes around
/// a value are dropped. Lines that are not `key: value` are ignored, but for the indented lines of
/// a `description` block, which are joined by one blank.
#[must_use]
pub fn parse(text: &str) -> Header {
    let head = &text[..text.floor_char_boundary(HEAD_MAX)];
    let mut lines = head
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line));
    if lines.next().is_none_or(|first| first.trim_end() != "---") {
        return Header::None;
    }
    let mut block = Vec::new();
    for line in lines {
        if line.trim_end() == "---" {
            return Header::Fields(fields(&block));
        }
        block.push(line);
    }
    Header::Unclosed
}

fn fields(block: &[&str]) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    let mut lines = block.iter().peekable();
    while let Some(line) = lines.next() {
        let Some((key, raw)) = key_line(line) else {
            continue;
        };
        let raw = raw.trim();
        let value = if key == "description" && is_block_header(raw) {
            let mut parts = Vec::new();
            while let Some(next) = lines.next_if(|next| is_of_block(next)) {
                parts.extend(Some(next.trim()).filter(|part| !part.is_empty()));
            }
            parts.join(" ")
        } else {
            scalar(raw)
        };
        fields.insert(key.to_owned(), value);
    }
    fields
}

/// `key: value` or `key:`; the key is a letter or `_`, then letters, digits, `_` and `-`.
fn key_line(line: &str) -> Option<(&str, &str)> {
    let (key, rest) = line.split_once(':')?;
    let named = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let starts = key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    let spaced = rest.is_empty() || rest.starts_with([' ', '\t']);
    (starts && key.chars().all(named) && spaced).then_some((key, rest))
}

/// `>` or `|`, then an optional `+` or `-`, then an optional digit.
fn is_block_header(value: &str) -> bool {
    let Some(rest) = value.strip_prefix(['>', '|']) else {
        return false;
    };
    let rest = rest.strip_prefix(['+', '-']).unwrap_or(rest);
    rest.len() <= 1 && rest.bytes().all(|b| b.is_ascii_digit())
}

fn is_of_block(line: &str) -> bool {
    line.starts_with([' ', '\t']) || line.trim().is_empty()
}

/// A value on its key's line: a block header reads as nothing, a pair of quotes is dropped.
fn scalar(value: &str) -> String {
    if is_block_header(value) {
        return String::new();
    }
    ['"', '\'']
        .iter()
        .find_map(|&q| value.strip_prefix(q)?.strip_suffix(q))
        .unwrap_or(value)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(text: &str) -> BTreeMap<String, String> {
        match parse(text) {
            Header::Fields(fields) => fields,
            other => panic!("{other:?} for {text:?}"),
        }
    }

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn pos_front_matter() {
        let text = "---\nname: demo\nargument-hint: \"<a> [b]\"\nuser-invocable: 'false'\n\
                    empty:\n---\nbody: no\n";
        assert_eq!(
            fields(text),
            map(&[
                ("argument-hint", "<a> [b]"),
                ("empty", ""),
                ("name", "demo"),
                ("user-invocable", "false"),
            ])
        );
        // CRLF, and a space after the dashes.
        assert_eq!(fields("--- \r\nname: a\r\n---\r\n"), map(&[("name", "a")]));
        // Only `description` reads its block; a block header elsewhere is empty.
        for mark in [">", "|", ">-", "|+2"] {
            let text = format!("---\ndescription: {mark}\n  one\n\n  two\nname: |\n  x\n---\n");
            assert_eq!(
                fields(&text),
                map(&[("description", "one two"), ("name", "")]),
                "{mark}"
            );
        }
        // One quote is not a pair of quotes.
        assert_eq!(fields("---\na: \"x\n---\n"), map(&[("a", "\"x")]));
    }

    /// A header whose closing dashes end at byte `end`.
    fn closed_at(end: usize) -> String {
        let start = "---\nname: a\n# ";
        let text = format!("{start}{}\n---\n", "x".repeat(end - start.len() - 4));
        assert_eq!(&text[end - 3..end], "---");
        text
    }

    #[test]
    fn pos_a_header_closed_at_the_last_byte_of_the_head_is_read() {
        assert_eq!(fields(&closed_at(HEAD_MAX)), map(&[("name", "a")]));
    }

    #[test]
    fn neg_a_header_closed_one_byte_after_the_head_is_not() {
        assert_eq!(parse(&closed_at(HEAD_MAX + 1)), Header::Unclosed);
    }

    #[test]
    fn neg_front_matter() {
        for text in [
            "",
            "name: a\n",
            "\n---\nname: a\n---\n",
            "----\n",
            "\u{feff}---\n",
        ] {
            assert_eq!(parse(text), Header::None, "{text:?}");
        }
        assert_eq!(parse("---\nname: a\n"), Header::Unclosed);
        // Closed after the first 4,096 bytes.
        let late = format!("---\nname: a\n# {}\n---\n", "x".repeat(4096));
        assert_eq!(parse(&late), Header::Unclosed);
        // Two bytes a letter, so the cut falls inside one.
        let split = format!("---\nk: {}\n---\n", "é".repeat(4096));
        assert_eq!(parse(&split), Header::Unclosed);
        let text = "---\n- a\n# x\n b: 1\n1a: 2\nk:v\n__proto__: x\n---\n";
        assert_eq!(fields(text), map(&[("__proto__", "x")]));
    }
}
