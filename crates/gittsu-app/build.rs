//! Build script embedding the gittsu icon and version info into the Windows executable.
//!
//! GPUI's Windows backend loads the window, taskbar, and Alt+Tab icon from icon
//! resource ID `1` of the running module; Explorer uses the same resource for the
//! `.exe` file icon, and the version block names the app "gittsu" in Task Manager and
//! file properties. On non-Windows targets `embed-resource` is a no-op.

use std::process::ExitCode;

fn main() -> ExitCode {
    println!("cargo:rerun-if-changed=assets/gittsu.rc");
    println!("cargo:rerun-if-changed=assets/gittsu.ico");

    let version = env!("CARGO_PKG_VERSION");
    let numeric = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
        "0",
    ]
    .join(",");
    let macros = [
        format!("GITTSU_VERSION={numeric}"),
        format!("GITTSU_VERSION_STR=\"{version}\""),
    ];

    match embed_resource::compile(
        "assets/gittsu.rc",
        embed_resource::ParamsMacrosAndIncludeDirs(&macros, ["assets"]),
    )
    .manifest_optional()
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            println!("cargo:warning=failed to embed gittsu Windows resources: {err}");
            ExitCode::FAILURE
        }
    }
}
