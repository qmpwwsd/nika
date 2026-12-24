//! Builds the Tauri context. `AppManifest` makes one permission for each command of the page, and
//! the capability of `capabilities/main.json` grants them to the window `main` only.

use std::env;
use std::path::PathBuf;

use tauri_build::{AppManifest, Attributes, WindowsAttributes};

/// The commands of the page. `PAGE_COMMANDS` of the crate has the same list; a test compares them.
const PAGE_COMMANDS: &[&str] = &["host_call", "open_link", "window", "theme", "pick_folder"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = AppManifest::new().commands(PAGE_COMMANDS);
    let mut attributes = Attributes::new().app_manifest(manifest);
    // The script runs on the build machine, so the target is read here, not with `cfg`.
    let target = |name| env::var(name).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ENV") == "msvc" {
        attributes = attributes.windows_attributes(WindowsAttributes::new_without_app_manifest());
        link_windows_manifest()?;
    }
    tauri_build::try_build(attributes)?;
    Ok(())
}

/// `tauri-build` links its Windows manifest into programs only, and a test program that uses
/// Common Controls 6 does not start without it. So the linker gets the manifest here, for every
/// program of this crate, and `tauri-build` adds none.
fn link_windows_manifest() -> Result<(), env::VarError> {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("windows-app-manifest.xml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    Ok(())
}
