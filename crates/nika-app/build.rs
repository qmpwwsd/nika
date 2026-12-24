//! Builds the Tauri context. `AppManifest` makes one permission for each command of the page, and
//! the capability of `capabilities/main.json` grants them to the window `main` only.

/// The commands of the page. `PAGE_COMMANDS` of the crate has the same list; a test compares them.
const PAGE_COMMANDS: &[&str] = &["host_call", "open_link", "window", "theme", "pick_folder"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = tauri_build::AppManifest::new().commands(PAGE_COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))?;
    Ok(())
}
