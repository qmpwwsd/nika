//! The one reader of `Cargo.toml` for the rules: the lines with their table, the dependency tables,
//! the package a dependency line names and the feature lists. The workspace has no TOML crate, so
//! this reads only the forms the rules need.

/// A line without its comment. A `#` inside a string is text; in a `"` string a backslash takes
/// the next character.
fn uncommented(line: &str) -> &str {
    let mut quote = None;
    let mut escaped = false;
    for (at, c) in line.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' && q == '"' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '#' => return &line[..at],
            _ => {}
        }
    }
    line
}

/// Every line of a manifest with its number and the name of its table, comments cut off. A
/// header's name is trimmed: `[ features ]` is the table `features`.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = (usize, &str, &str)> {
    let code = text.lines().map(uncommented);
    (1..).zip(code).scan("", |table, (n, line)| {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[') {
            *table = header.trim_end_matches(']').trim();
        }
        Some((n, *table, line))
    })
}

/// One string of a list that can turn features on.
pub(crate) struct Entry<'a> {
    pub(crate) line: usize,
    pub(crate) table: &'a str,
    /// The feature that lists it in `[features]`; `features` for a dependency.
    pub(crate) list: &'a str,
    pub(crate) value: &'a str,
}

/// The strings of every list in `[features]` and of every `features = [...]` of a dependency. A
/// list may run over several lines.
pub(crate) fn entries(text: &str) -> Vec<Entry<'_>> {
    let mut out = Vec::new();
    // The list that a line above opened and no `]` has closed.
    let mut open = None;
    for (line, table, code) in lines(text) {
        let started = open.map(|list| (list, code));
        let Some((list, rest)) = started.or_else(|| opened(table, code)) else {
            continue;
        };
        let closed = rest.split_once(']');
        let inside = closed.map_or(rest, |(inside, _)| inside);
        let values = inside.split(',').map(unquoted).filter(|v| !v.is_empty());
        out.extend(values.map(|value| Entry {
            line,
            table,
            list,
            value,
        }));
        open = closed.is_none().then_some(list);
    }
    out
}

/// The list that a line opens: its name and the text after the `[`.
fn opened<'a>(table: &str, line: &'a str) -> Option<(&'a str, &'a str)> {
    if table == "features" {
        let (name, value) = line.split_once('=')?;
        return Some((unquoted(name), value.trim_start().strip_prefix('[')?));
    }
    // A dependency's `features = [`, also in an inline table or as a dotted key.
    line.match_indices('[').find_map(|(at, _)| {
        let before = line[..at].trim_end().strip_suffix('=')?;
        let key = unquoted(before.rsplit(['{', ',', '.']).next()?);
        (key == "features").then(|| (key, &line[at + 1..]))
    })
}

/// `value` without the spaces and quotes around it.
pub(crate) fn unquoted(value: &str) -> &str {
    value.trim().trim_matches(['"', '\''])
}

/// For a table of dependencies: whether they are dev-dependencies, and the dependency that a
/// `[dependencies.<name>]` header names. Such a table may also sit below `target.<spec>.` or be
/// the workspace's.
pub(crate) fn dependency_table(table: &str) -> Option<(bool, Option<&str>)> {
    const KINDS: [&str; 3] = ["dependencies", "build-dependencies", "dev-dependencies"];
    let parts: Vec<&str> = table.split('.').map(unquoted).collect();
    let at = parts.iter().position(|part| KINDS.contains(part))?;
    (at == 0 || matches!(parts[0], "target" | "workspace"))
        .then(|| (parts[at] == "dev-dependencies", parts.get(at + 1).copied()))
}

/// The package that a line of a dependency table declares, `named` being the dependency of the
/// table's header. Limit: a line of a multi-line list that is a bare `"name"` (the last item, no
/// comma) reads as a dependency `name`; that fails closed, as a false report and never a miss.
pub(crate) fn declared<'a>(line: &'a str, named: Option<&'a str>) -> Option<&'a str> {
    let package = line.split(['{', ',', '}']).find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        // The key may be dotted: `<name>.package = "…"`.
        (unquoted(key).rsplit('.').next() == Some("package")).then(|| unquoted(value))
    });
    match named {
        // The header declares the dependency; a `package` line below it renames it.
        Some(name) if line.starts_with('[') => Some(name),
        Some(_) => package,
        None => package.or_else(|| line.split(['=', '.']).next().map(unquoted)),
    }
}

#[test]
fn neg_spaced_headers_are_trimmed() {
    let text = "[ features ]\ndefault = []\n[  dependencies  ]  # shipped\nx = 1\n";
    let got: Vec<_> = lines(text).collect();
    assert_eq!(
        got,
        [
            (1, "features", "[ features ]"),
            (2, "features", "default = []"),
            (3, "dependencies", "[  dependencies  ]"),
            (4, "dependencies", "x = 1"),
        ]
    );
}

#[test]
fn pos_lines_keep_their_table_and_lose_their_comments() {
    let got: Vec<_> = lines("# top\n[a]\nk = 1 # c\n\n[b.c]\nv = 2\n").collect();
    assert_eq!(
        got,
        [
            (1, "", ""),
            (2, "a", "[a]"),
            (3, "a", "k = 1"),
            (4, "a", ""),
            (5, "b.c", "[b.c]"),
            (6, "b.c", "v = 2"),
        ]
    );
}

#[test]
fn neg_a_hash_inside_a_string_is_no_comment() {
    let cases = [
        "k = \"a#b\"",
        "k = 'a#b'",
        "k = \"a\\\"#b\"",
        "[target.'cfg(feature = \"#\")'.dependencies]",
    ];
    for case in cases {
        let text = format!("{case} # c\n");
        let got: Vec<_> = lines(&text).map(|(_, _, code)| code).collect();
        assert_eq!(got, [case]);
    }
    // A backslash ends nothing in a literal string.
    let got: Vec<_> = lines("k = 'a\\' # c\n").map(|(_, _, code)| code).collect();
    assert_eq!(got, ["k = 'a\\'"]);
}

#[test]
fn pos_dependency_tables_of_every_kind_and_place() {
    let cases = [
        ("dependencies", Some((false, None))),
        ("build-dependencies", Some((false, None))),
        ("dev-dependencies", Some((true, None))),
        ("dependencies.foo", Some((false, Some("foo")))),
        ("target.'cfg(unix)'.dependencies", Some((false, None))),
        ("target.'cfg(unix)'.build-dependencies", Some((false, None))),
        (
            "target.'cfg(unix)'.dev-dependencies.foo",
            Some((true, Some("foo"))),
        ),
        ("workspace.dependencies", Some((false, None))),
    ];
    for (table, want) in cases {
        assert_eq!(dependency_table(table), want, "{table}");
    }
}

#[test]
fn neg_other_tables_are_not_dependency_tables() {
    for table in [
        "",
        "package",
        "features",
        "lints",
        "package.metadata.demo.dependencies",
    ] {
        assert_eq!(dependency_table(table), None, "{table}");
    }
}

#[test]
fn pos_declared_names_the_package_of_every_form() {
    let cases = [
        ("nika-host.workspace = true", None, Some("nika-host")),
        (
            "\"nika-host\" = { workspace = true }",
            None,
            Some("nika-host"),
        ),
        (
            "r = { package = \"nika-cli\", path = \"../x\" }",
            None,
            Some("nika-cli"),
        ),
        ("host.package = \"nika-host\"", None, Some("nika-host")),
        (
            "[dependencies.nika-screen]",
            Some("nika-screen"),
            Some("nika-screen"),
        ),
        ("package = \"nika-app\"", Some("other"), Some("nika-app")),
        ("workspace = true", Some("other"), None),
    ];
    for (line, named, want) in cases {
        assert_eq!(declared(line, named), want, "{line}");
    }
}

#[test]
fn pos_entries_run_over_lines_and_skip_comments() {
    let text = "[features]\ndefault = [\n  \"a\", # see [1]\n  \"b\",\n]\nx = [\"c\"]\n";
    let got: Vec<_> = entries(text)
        .iter()
        .map(|e| (e.line, e.list, e.value))
        .collect();
    assert_eq!(
        got,
        [(3, "default", "a"), (4, "default", "b"), (6, "x", "c")]
    );
}

#[test]
fn neg_entries_skip_lines_that_open_no_list() {
    let text =
        "[dependencies]\nserde = \"1\"\nnika = { workspace = true }\n[features]\nfast = []\n";
    assert!(entries(text).is_empty());
}
