//! Guards that no test of the running code can reach: the Windows manifest of the test programs,
//! the settings of the one window, and the list of capability files.

use std::fs;
use std::io;
use std::path::Path;

fn here(file: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(file)
}

fn read(file: &str) -> String {
    let text = fs::read_to_string(here(file));
    assert!(text.is_ok(), "{file}");
    text.unwrap_or_default()
}

/// Rust source without line comments and white space, so only code is searched. A block comment
/// is refused: it could hide a line from this reader.
fn code(source: &str) -> String {
    assert!(!source.contains("/*"), "block comment");
    source
        .lines()
        .map(|line| {
            // `//` after a colon is a part of an address in a string.
            let cut = line
                .match_indices("//")
                .find(|(at, _)| !line[..*at].ends_with(':'))
                .map_or(line.len(), |(at, _)| at);
            &line[..cut]
        })
        .flat_map(str::split_whitespace)
        .collect()
}

/// The guards of `window::build` that `source` lacks, or calls more than once.
fn missing_guards(source: &str) -> Vec<&'static str> {
    let code = code(source);
    let body = code
        .split_once("fnbuild<")
        .and_then(|(_, rest)| rest.split_once("builder.build()}"))
        .map_or("", |(body, _)| body);
    let mut missing: Vec<&'static str> = [
        ".on_navigation(nav::own_page)",
        ".on_new_window(|_,_|NewWindowResponse::Deny)",
        ".on_download(|_,_|false)",
        ".disable_drag_drop_handler()",
        ".devtools(false)",
        ".incognito(fake)",
        ".additional_browser_args(guard::WEBVIEW2_ARGS)",
    ]
    .into_iter()
    .filter(|guard| {
        // The method's name and `(`, so that `Type::method(…)` counts as a call too.
        let call = guard[1..].split_inclusive('(').next().unwrap_or_default();
        !body.contains(guard) || body.matches(call).count() != 1
    })
    .collect();
    // A second builder would make a window that has none of them.
    let builder = "WebviewWindowBuilder::new(";
    if body.matches(builder).count() != 1 {
        missing.push(builder);
    }
    missing
}

#[test]
fn pos_the_one_instance_plugin_is_registered_only_after_the_look() {
    let lib = code(&read("src/lib.rs"));
    let init = "tauri_plugin_single_instance::init(";
    assert_eq!(lib.matches(init).count(), 1);
    let gated =
        format!("ifinstance::may_lock(&context.config().identifier){{builder.plugin({init}");
    assert!(lib.contains(&gated));
}

/// Another process's words reach the closure, so it uses none of them.
#[test]
fn neg_a_second_launch_only_shows_the_window() {
    let lib = code(&read("src/lib.rs"));
    let only = "tauri_plugin_single_instance::init(|app,_argv,_cwd|{window::show(app);}))";
    assert!(lib.contains(only));
}

/// On Linux a dialog reads its message as a format, so a project named `%n` must not reach it
/// as written.
#[test]
fn neg_every_dialog_message_goes_through_the_format_guard() {
    let system = code(&read("src/life/system.rs"));
    let guard = "fnmessage(text:&str)->String{dialog_text(text,cfg!(target_os=\"linux\"))}";
    assert!(system.contains(guard));
    let shown = system.matches(".message(").count();
    assert!(shown > 0);
    assert_eq!(system.matches(".message(message(text))").count(), shown);
}

/// The names in `dir`, folders among them, sorted.
fn names_in(dir: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

#[test]
fn pos_the_window_is_built_with_every_guard() {
    assert_eq!(
        missing_guards(&read("src/window.rs")),
        Vec::<&str>::new(),
        "src/window.rs"
    );
}

#[test]
fn neg_a_guard_in_a_comment_or_after_build_does_not_count() {
    let source = "fn build<R>() {\n    // .devtools(false)\n    x(\"https://a\") // .incognito(fake)\n    builder.build()\n}\n.on_download(|_, _| false)";
    let missing = missing_guards(source);
    assert!(missing.contains(&".devtools(false)"));
    assert!(missing.contains(&".incognito(fake)"));
    assert!(missing.contains(&".on_download(|_,_|false)"));
    assert!(missing.contains(&".additional_browser_args(guard::WEBVIEW2_ARGS)"));
    assert!(missing.contains(&".disable_drag_drop_handler()"));
    assert!(code(source).contains("https://a"));
}

/// A later call of a guard would override the first one.
#[test]
fn neg_a_second_call_of_a_guard_does_not_count() {
    let window = read("src/window.rs");
    for again in [
        ".on_navigation(|_|true)",
        ".on_new_window(|_,_|NewWindowResponse::Allow)",
        ".on_download(|_,_|true)",
        ".disable_drag_drop_handler()",
        ".devtools(true)",
        ".incognito(false)",
        ".additional_browser_args(\"\")",
    ] {
        let source = window.replace(
            "builder.build()",
            &format!("builder{again}; builder.build()"),
        );
        assert_eq!(missing_guards(&source).len(), 1, "{again}");
    }
}

/// A second builder would make a window that has none of the guards.
#[test]
fn neg_a_second_window_builder_does_not_count() {
    let source = read("src/window.rs").replace(
        "builder.build()",
        "let builder = WebviewWindowBuilder::new(app, MAIN, page); builder.build()",
    );
    assert_eq!(missing_guards(&source), ["WebviewWindowBuilder::new("]);
}

/// Tauri takes every file of the folder as a capability, so a second one would widen access.
#[test]
fn pos_the_only_capability_file_is_main_json() {
    let names = names_in(&here("capabilities")).map_err(|error| error.to_string());
    assert_eq!(names, Ok(vec!["main.json".to_owned()]));
}

#[test]
fn neg_a_second_file_or_folder_is_listed() {
    let dir = std::env::temp_dir().join(format!("nika-app-guards-{}", std::process::id()));
    let made = fs::create_dir_all(dir.join("more")).and_then(|()| {
        fs::write(dir.join("main.json"), "{}")?;
        fs::write(dir.join("extra.toml"), "")
    });
    let names = made.and_then(|()| names_in(&dir));
    let removed = fs::remove_dir_all(&dir);
    assert_eq!(
        names.map_err(|error| error.to_string()),
        Ok(["extra.toml", "main.json", "more"]
            .map(str::to_owned)
            .to_vec())
    );
    assert!(removed.is_ok());
}

/// The dependency on Common Controls 6.0.0.0 that `tauri-build` would link into programs only.
/// Test programs need it too: without it Windows stops them at load.
#[test]
fn pos_the_windows_manifest_names_common_controls_6_and_nothing_more() {
    let manifest: String = read("windows-app-manifest.xml")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        manifest,
        concat!(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"> "#,
            "<dependency> <dependentAssembly> <assemblyIdentity ",
            r#"type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" "#,
            r#"processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*" /> "#,
            "</dependentAssembly> </dependency> </assembly>",
        )
    );
}

#[test]
fn pos_build_rs_hands_the_manifest_to_the_linker_once() {
    let script = code(&read("build.rs"));
    for line in [
        "WindowsAttributes::new_without_app_manifest()",
        "cargo:rustc-link-arg=/MANIFEST:EMBED",
        "cargo:rustc-link-arg=/MANIFESTINPUT:",
        "cargo:rerun-if-changed=",
        "join(\"windows-app-manifest.xml\")",
        "CARGO_CFG_TARGET_OS",
        "CARGO_CFG_TARGET_ENV",
    ] {
        assert_eq!(script.matches(line).count(), 1, "{line}");
    }
}
