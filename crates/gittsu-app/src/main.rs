//! Executable entry point for gittsu.
//!
//! Suppresses the Windows console window in release/small builds while keeping
//! diagnostic console output available in debug builds.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    gittsu_app::run()
}
