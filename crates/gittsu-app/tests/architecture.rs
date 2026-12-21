//! Automated architecture and crate-boundary enforcement tests for gittsu.
//!
//! Uses `cargo_metadata` and focused source inspection to enforce the engineering rules
//! documented in `docs/ARCHITECTURE.md` and `AGENTS.md`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use cargo_metadata::{DependencyKind, MetadataCommand};

fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("crates/gittsu-app must live two levels beneath workspace root")
        .to_path_buf()
}

#[test]
fn windows_ci_checks_the_declared_minimum_rust_version() {
    let workflow = fs::read_to_string(workspace_root().join(".github/workflows/ci.yml"))
        .expect("read CI workflow");
    let minimum = env!("CARGO_PKG_RUST_VERSION");
    let toolchain = format!("{minimum}.0");
    let job = workflow
        .split_once("  windows-msrv:")
        .expect("Windows minimum Rust job")
        .1;
    for step in [
        format!("- uses: dtolnay/rust-toolchain@{toolchain}"),
        format!("- run: cargo +{toolchain} check --workspace --all-targets --locked"),
    ] {
        assert!(
            job.lines().any(|line| line.trim() == step),
            "missing {step}"
        );
    }
}

fn normal_dependencies_by_crate() -> HashMap<String, HashSet<String>> {
    let metadata = MetadataCommand::new()
        .manifest_path(workspace_root().join("Cargo.toml"))
        .no_deps()
        .exec()
        .expect("cargo metadata must succeed");

    let mut map = HashMap::new();
    for pkg in metadata.packages {
        let deps: HashSet<String> = pkg
            .dependencies
            .into_iter()
            .filter(|dep| matches!(dep.kind, DependencyKind::Normal | DependencyKind::Build))
            .map(|dep| dep.name)
            .collect();
        map.insert(pkg.name.to_string(), deps);
    }
    map
}

#[test]
fn enforces_strict_workspace_dependency_boundaries() {
    let deps = normal_dependencies_by_crate();

    let allowed: [(&str, &[&str]); 7] = [
        ("gittsu-core", &[]),
        ("gittsu-git", &["gittsu-core", "gix", "notify"]),
        ("gittsu-github", &["gittsu-core", "ureq", "serde_json"]),
        (
            "gittsu-platform",
            &["keyring-core", "windows-native-keyring-store"],
        ),
        ("gittsu-ui", &["gpui"]),
        ("gittsu-workspace", &["gittsu-core", "gittsu-ui", "gpui"]),
        (
            "gittsu-app",
            &[
                "gittsu-core",
                "gittsu-git",
                "gittsu-github",
                "gittsu-platform",
                "gittsu-ui",
                "gittsu-workspace",
                "gpui",
                "gpui_platform",
            ],
        ),
    ];
    assert_eq!(
        allowed.len(),
        deps.len(),
        "Review boundaries for every new workspace member"
    );
    for (name, approved) in allowed {
        for dep in deps.get(name).expect("missing workspace crate") {
            if deps.contains_key(dep)
                || dep.starts_with("gittsu-")
                || matches!(
                    dep.as_str(),
                    "gix"
                        | "gpui"
                        | "gpui_platform"
                        | "notify"
                        | "ureq"
                        | "serde_json"
                        | "keyring-core"
                        | "windows-native-keyring-store"
                )
            {
                assert!(
                    approved.contains(&dep.as_str()),
                    "forbidden normal or build dependency {name} -> {dep}"
                );
            }
        }
    }
}

#[test]
fn all_workspace_crates_inherit_workspace_lints() {
    let root = workspace_root();
    let crates = [
        "gittsu-core",
        "gittsu-git",
        "gittsu-github",
        "gittsu-platform",
        "gittsu-ui",
        "gittsu-workspace",
        "gittsu-app",
    ];

    for crate_name in crates {
        let manifest_path = root.join("crates").join(crate_name).join("Cargo.toml");
        let content = fs::read_to_string(&manifest_path).expect("failed to read crate Cargo.toml");

        assert!(
            content.contains("[lints]") && content.contains("workspace = true"),
            "crate `{crate_name}` must inherit `[lints] workspace = true`"
        );
    }
}

fn rust_sources(dir: &Path) -> Vec<PathBuf> {
    let mut sources = Vec::new();
    for entry in fs::read_dir(dir).expect("read source directory") {
        let entry = entry.expect("source entry");
        let kind = entry.file_type().expect("source type");
        let path = entry.path();
        if kind.is_dir() {
            sources.extend(rust_sources(&path));
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "rs") {
            sources.push(path);
        }
    }
    sources
}

#[test]
fn scanner_visits_nested_operations_and_views() {
    let src = workspace_root().join("crates/gittsu-workspace/src");
    let sources = rust_sources(&src);
    for file in [
        "workspace/git_actions.rs",
        "workspace/git_actions/staging.rs",
        "workspace/git_actions/discard.rs",
        "workspace/git_actions/commit.rs",
        "workspace/git_actions/conflicts.rs",
        "workspace/git_actions/branches.rs",
        "workspace/git_actions/sync.rs",
        "workspace/git_actions/clone.rs",
        "workspace/overlays.rs",
        "workspace/main_pane.rs",
        "workspace/history.rs",
        "workspace/changes.rs",
        "diff_viewer/split.rs",
        "diff_viewer/unified.rs",
    ] {
        assert!(
            sources.contains(&src.join(file)),
            "missing nested module {file}"
        );
    }
}

#[test]
fn git_actions_keep_one_shared_write_lifecycle() {
    let root = workspace_root().join("crates/gittsu-workspace/src/workspace");
    let coordinator = fs::read_to_string(root.join("git_actions.rs")).expect("coordinator");
    assert!(coordinator.contains("fn start_operation<"));
    for (module, entry) in [
        ("staging", "stage_paths"),
        ("conflicts", "mark_resolved"),
        ("discard", "confirm_discard"),
        ("commit", "commit"),
        ("branches", "switch_branch"),
        ("sync", "run_sync_action"),
        ("clone", "start_clone"),
    ] {
        let feature = fs::read_to_string(root.join(format!("git_actions/{module}.rs")))
            .expect("feature actions");
        let method = format!("pub fn {entry}(");
        assert!(
            feature.contains(&method) && !coordinator.contains(&method),
            "{module} owns {entry}"
        );
        assert!(
            feature.contains("self.start_repository_operation(")
                || feature.contains("self.start_operation("),
            "{module} bypasses operation coordination"
        );
        for slot in [
            "self.operation_task =",
            "self.operation_generation =",
            "self.progress_task =",
        ] {
            assert!(!feature.contains(slot), "{module} owns shared state {slot}");
        }
    }
}

#[test]
fn feature_views_use_centralized_theme_tokens_without_hardcoded_hex_colors() {
    let workspace_src = workspace_root().join("crates/gittsu-workspace/src");
    for path in rust_sources(&workspace_src) {
        let production_section = fs::read_to_string(&path)
            .expect("read rs file")
            .split_whitespace()
            .collect::<String>();
        assert!(
            !production_section.contains("rgb(0x") && !production_section.contains("rgba(0x"),
            "hardcoded hex color found in {}; use gittsu_ui::Theme tokens instead",
            path.display()
        );
    }
}

#[test]
fn subprocess_execution_stays_isolated_outside_core_ui_workspace_and_platform() {
    let root = workspace_root();
    for crate_name in [
        "gittsu-core",
        "gittsu-github",
        "gittsu-ui",
        "gittsu-workspace",
        "gittsu-platform",
        "gittsu-app",
    ] {
        let src_dir = root.join("crates").join(crate_name).join("src");
        for path in rust_sources(&src_dir) {
            let production_section = fs::read_to_string(&path)
                .expect("read rs file")
                .split_whitespace()
                .collect::<String>();
            assert!(
                !production_section.contains("std::process::Command")
                    && !production_section.contains("process::Command"),
                "subprocess execution is forbidden in `{crate_name}` ({})",
                path.display()
            );
        }
    }
}

/// Complement interaction tests with a narrow check for direct work in presentation modules.
/// This cannot detect indirect calls or aliases. Review callback boundaries separately.
#[test]
fn presentation_modules_delegate_loading_and_projection() {
    let src = workspace_root().join("crates/gittsu-workspace/src/workspace");
    for module in [
        "sidebar",
        "history",
        "changes",
        "context_menu",
        "repository_picker",
        "toolbar",
        "main_pane",
        "commit_detail",
        "overlays",
        "settings",
        "github/render",
    ] {
        let file = src.join(format!("{module}.rs"));
        let source = fs::read_to_string(file).expect("read pane");
        let code = source
            .lines()
            .map(|line| line.split("//").next().unwrap_or_default())
            .flat_map(str::split_whitespace)
            .collect::<String>();
        for call in [
            "build_commit_graph(",
            "index_split_hunks(",
            "build_split_diff_rows(",
            "flatten_diff_rows(",
            ".background_executor(",
            ".spawn(",
            ".backend.",
            ".watch_repository(",
            "std::fs::",
        ] {
            assert!(
                !code.contains(call),
                "{module} must delegate {call} to the state or loading layer"
            );
        }
    }
}

#[test]
fn presentation_keeps_root_typography_and_finite_motion() {
    let root = workspace_root();
    let window = root.join("crates/gittsu-workspace/src/workspace.rs");
    for dir in ["crates/gittsu-ui/src", "crates/gittsu-workspace/src"] {
        for path in rust_sources(&root.join(dir)) {
            let source = fs::read_to_string(&path).expect("read presentation source");
            let code = source.split_whitespace().collect::<String>();
            assert_eq!(
                code.matches(".font_family(").count(),
                usize::from(path == window),
                "font family must be inherited in {}",
                path.display()
            );
            for banned in [
                ".shadow_lg(",
                ".shadow_xl(",
                ".repeat_synced(",
                ".text_xs(",
                ".text_sm(",
            ] {
                assert!(!code.contains(banned), "{banned} in {}", path.display());
            }
            for size in code.split(".text_size(px(").skip(1) {
                assert!(
                    !size.starts_with(|ch: char| ch.is_ascii_digit()),
                    "literal text size in {}",
                    path.display()
                );
            }
        }
    }
}

fn text_sources(dir: &Path, sources: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read directory") {
        let path = entry.expect("directory entry").path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if path.is_dir() {
            if !matches!(name, "target" | ".git" | "assets") {
                text_sources(&path, sources);
            }
        } else if path
            .extension()
            .is_some_and(|ext| ext == "rs" || ext == "md" || ext == "toml")
        {
            sources.push(path);
        }
    }
}

/// UTF-8 text decoded as Windows-1252 and saved again turns `…` into a run starting with
/// U+00C3 U+00A2, and lossy conversion leaves U+FFFD. Both have reached the UI and the docs before.
#[test]
fn sources_and_docs_contain_no_mojibake() {
    let root = workspace_root();
    let mut sources = vec![root.join("README.md"), root.join("AGENTS.md")];
    text_sources(&root.join("crates"), &mut sources);
    text_sources(&root.join("docs"), &mut sources);
    // Built from escapes so this file does not match itself.
    let markers = [
        "\u{00C3}\u{00A2}",
        "\u{00E2}\u{20AC}",
        "\u{00C2}\u{00A0}",
        "\u{FFFD}",
    ];
    for path in sources {
        let text = fs::read_to_string(&path).expect("source must be UTF-8");
        for marker in markers {
            assert!(
                !text.contains(marker),
                "{} contains mis-encoded text ({:?})",
                path.display(),
                marker
            );
        }
    }
}
