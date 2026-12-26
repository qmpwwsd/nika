//! The menu bar of macOS. Linux and Windows have none.

use tauri::AppHandle;
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};

/// nika, Edit and Window. Quit is nika's own item, so that it goes the way of the tray's.
pub(crate) fn app_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let quit = MenuItemBuilder::with_id("quit", "Quit nika")
        .accelerator("CmdOrCtrl+Q")
        .build(app)?;
    let nika = SubmenuBuilder::new(app, "nika")
        .about(None)
        .separator()
        .hide()
        .separator()
        .item(&quit)
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let window = SubmenuBuilder::new(app, "Window")
        .minimize()
        .close_window()
        .build()?;
    MenuBuilder::new(app)
        .items(&[&nika, &edit, &window])
        .build()
}
