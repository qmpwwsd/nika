//! What the app really ships: "release" means built without `test-fakes`.
#![cfg(not(feature = "test-fakes"))]

use std::fs;
use std::path::{Path, PathBuf};

use tauri::utils::assets::AssetKey;
use tauri::{Context, Wry};

fn source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src")
}

/// Every file under `dir` as its address, `/` first.
fn files_under(dir: &Path, prefix: &str, out: &mut Vec<String>) {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    for entry in entries {
        let name = format!("{prefix}/{}", entry.file_name().to_string_lossy());
        if entry.path().is_dir() {
            files_under(&entry.path(), &name, out);
        } else {
            out.push(name);
        }
    }
}

fn keys(context: &Context<Wry>) -> Vec<String> {
    let mut keys: Vec<String> = context
        .assets()
        .iter()
        .map(|(key, _)| key.into_owned())
        .collect();
    keys.sort();
    keys
}

/// The plain bytes of a file; `iter` gives compressed ones.
fn body(context: &Context<Wry>, key: &str) -> Vec<u8> {
    let found = context.assets().get(&AssetKey::from(key));
    found.map_or_else(Vec::new, std::borrow::Cow::into_owned)
}

#[test]
fn pos_the_bundle_holds_exactly_the_files_of_ui_src() {
    let context = nika_app::context::<Wry>();
    let mut files = Vec::new();
    files_under(&source(), "", &mut files);
    files.sort();
    assert_eq!(keys(&context), files);
    for file in files.iter().filter(|file| *file != "/index.html") {
        let wanted = fs::read(source().join(file.trim_start_matches('/'))).unwrap_or_default();
        assert_eq!(body(&context, file), wanted, "{file}");
    }
    // Tauri rewrites the page while it embeds it, so only that it is there is checked.
    assert_ne!(body(&context, "/index.html"), Vec::<u8>::new());
}

#[test]
fn neg_no_shipped_file_names_the_fake_host() {
    let context = nika_app::context::<Wry>();
    for key in keys(&context) {
        assert!(!key.starts_with("/dev/"), "{key}");
        assert!(!key.starts_with("/test/"), "{key}");
        let text = String::from_utf8_lossy(&body(&context, &key)).into_owned();
        for name in ["fake-host", "createFakeHost", "Fake data"] {
            assert!(!text.contains(name), "{key}: {name}");
        }
    }
}

#[test]
fn pos_the_search_reads_real_text() {
    let context = nika_app::context::<Wry>();
    let text = String::from_utf8_lossy(&body(&context, "/app/index.js")).into_owned();
    assert!(text.contains("__TAURI__"));
}
