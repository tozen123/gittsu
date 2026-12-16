//! Executable entry point for gittsu.
//!
//! Suppresses the Windows console window in release/small builds while keeping
//! diagnostic console output available in debug builds.

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

fn main() -> std::process::ExitCode {
    gittsu_app::run()
}
