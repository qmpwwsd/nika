//! No source file of the workspace holds a raw bidi or zero-width code point (N2 of 0.x): such a
//! character can make a reviewer read code that differs from the code that runs. Write it as an
//! escape.

use std::fs;
use std::path::{Path, PathBuf};

const EXTENSIONS: [&str; 4] = ["rs", "js", "css", "html"];

fn is_hidden_mark(c: char) -> bool {
    matches!(
        c,
        '\u{061c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Every source file under `dir`, without the `target` folders.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            if entry.file_name() != "target" {
                sources(&path, out)?;
            }
        } else if path
            .extension()
            .is_some_and(|e| EXTENSIONS.iter().any(|wanted| e == *wanted))
        {
            out.push(path);
        }
    }
    Ok(())
}

#[test]
fn neg_no_source_file_holds_raw_bidi_code_points() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    sources(&crates, &mut files).unwrap();
    assert!(
        files.iter().any(|f| f.ends_with("tests/source_text.rs")),
        "the walk did not reach this file"
    );

    let mut hits = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).unwrap();
        for (at, line) in text.lines().enumerate() {
            if line.chars().any(is_hidden_mark) {
                hits.push(format!("{}:{}", file.display(), at + 1));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "raw bidi or zero-width code points: {hits:#?}"
    );
}
