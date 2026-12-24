//! The desktop app's program.
#![forbid(unsafe_code)]
// A release build on Windows opens no console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    nika_app::run()
}
