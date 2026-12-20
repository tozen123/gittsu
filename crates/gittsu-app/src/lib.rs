//! Composition root and application lifecycle for the gittsu desktop Git client.

#[cfg(not(windows))]
compile_error!("gittsu currently targets Windows only.");

mod github;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use gittsu_core::{GitBackend, GitOperations, RepositoryId, RepositorySummary};
use gittsu_git::{CliGitOperations, GixGitBackend};
use gittsu_platform::{
    AppPaths, RecentRepositoriesStore, SettingsStore, default_clone_directory,
    pick_repository_folder,
};
use gittsu_ui::{Assets, ThemePreference};
use gittsu_workspace::{WorkspaceServices, WorkspaceView, default_keybindings};
use gpui::{
    App, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions, actions, prelude::*, px,
    size,
};
use tracing_subscriber::EnvFilter;

actions!(
    gittsu_app,
    [
        /// Quit the gittsu desktop application cleanly.
        QuitApp,
    ]
);

/// Parsed startup configuration from command-line arguments.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct StartupConfig {
    /// Optional local repository path passed on the command line.
    pub local_path: Option<PathBuf>,
    /// Optional automated smoke-test exit timer in milliseconds.
    pub smoke_exit_ms: Option<u64>,
}

impl StartupConfig {
    /// Parses CLI arguments while preserving raw OS path identity.
    #[must_use]
    pub fn parse_args<I>(args: I) -> Self
    where
        I: IntoIterator<Item = OsString>,
    {
        let mut config = Self::default();
        let mut iter = args.into_iter().skip(1);

        while let Some(arg) = iter.next() {
            if let Some(flag) = arg.to_str()
                && flag == "--smoke-exit-ms"
            {
                if let Some(next) = iter.next()
                    && let Some(ms_str) = next.to_str()
                    && let Ok(ms) = ms_str.parse::<u64>()
                {
                    config.smoke_exit_ms = Some(ms);
                }
                continue;
            }

            if config.local_path.is_none() {
                config.local_path = Some(PathBuf::from(arg));
            }
        }

        config
    }
}

/// Runs the gittsu native desktop application.
pub fn run() -> ExitCode {
    init_logging();

    let config = StartupConfig::parse_args(std::env::args_os());
    run_with_config(&config)
}

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .compact()
        .try_init();
}

#[derive(Default)]
struct StartupTimings {
    repository_loaded: std::cell::Cell<bool>,
    first_frame: std::cell::Cell<Option<Duration>>,
    repository_frame: std::cell::Cell<Option<Duration>>,
}

impl StartupTimings {
    fn complete(&self, hidden: bool, repository: bool) -> bool {
        if hidden {
            return repository && self.repository_loaded.get();
        }
        self.first_frame.get().is_some() && (!repository || self.repository_frame.get().is_some())
    }
}

fn observe_startup(
    window: &mut gpui::Window,
    cx: &mut App,
    view: &gpui::Entity<WorkspaceView>,
    start: Instant,
    timings: &std::rc::Rc<StartupTimings>,
) {
    let frame = timings.clone();
    window.on_next_frame(move |_, _| {
        let elapsed = start.elapsed();
        frame.first_frame.set(Some(elapsed));
        tracing::info!(
            elapsed_ms = elapsed.as_millis(),
            "first workspace frame callback"
        );
    });
    let ready = timings.clone();
    let mut scheduled = false;
    let mut status_seen = false;
    window
        .observe(view, cx, move |view, window, cx| {
            let state = view.read(cx).state();
            if !status_seen && state.snapshot().is_some() {
                status_seen = true;
                tracing::info!(
                    elapsed_ms = start.elapsed().as_millis(),
                    "first verified working tree accepted"
                );
            }
            if !scheduled && state.snapshot().is_some() && !state.load_state().is_loading() {
                scheduled = true;
                ready.repository_loaded.set(true);
                tracing::info!(
                    elapsed_ms = start.elapsed().as_millis(),
                    "first repository snapshot accepted"
                );
                let ready = ready.clone();
                window.on_next_frame(move |_, _| {
                    let elapsed = start.elapsed();
                    ready.repository_frame.set(Some(elapsed));
                    tracing::info!(
                        elapsed_ms = elapsed.as_millis(),
                        "first repository frame callback"
                    );
                });
            }
        })
        .detach();
}

fn resolve_paths(config: &StartupConfig) -> anyhow::Result<AppPaths> {
    if config.smoke_exit_ms.is_some()
        && let Some(root) = std::env::var_os("GITTSU_SMOKE_HOME")
    {
        let base = Path::new(&root);
        return Ok(AppPaths::from_roots(base, base));
    }
    AppPaths::resolve().context("resolve OS standard directories")
}

fn observe_motion_preference(window: &mut gpui::Window, cx: &gpui::Context<WorkspaceView>) {
    cx.observe_window_activation(window, |_, window, cx| {
        if window.is_window_active() {
            cx.set_reduce_motion(gittsu_platform::reduced_motion());
        }
    })
    .detach();
}

fn run_with_config(config: &StartupConfig) -> ExitCode {
    let startup_instant = Instant::now();

    let app_paths = resolve_paths(config)
        .map_err(|_| {
            tracing::warn!("continuing without resolved OS standard directories");
        })
        .ok();
    let recent_store = app_paths
        .as_ref()
        .map(|paths| Arc::new(RecentRepositoriesStore::from_app_paths(paths)));
    let settings_store = app_paths
        .as_ref()
        .map(|paths| Arc::new(SettingsStore::from_app_paths(paths)));

    let repositories = load_initial_repositories(recent_store.as_deref());
    let backend: Arc<dyn GitBackend> = Arc::new(GixGitBackend::new());
    let mut services = build_workspace_services(recent_store, settings_store);
    services.initial_folder.clone_from(&config.local_path);
    // Isolated smoke profiles never read or change the user's GitHub sign-in.
    let isolated =
        config.smoke_exit_ms.is_some() && std::env::var_os("GITTSU_SMOKE_HOME").is_some();
    if !isolated {
        services.forge = github::services();
    }

    tracing::info!(
        repository_count = repositories.len(),
        github = services.forge.is_some(),
        "launching gittsu native window"
    );

    let expects_repository = config.local_path.is_some() || !repositories.is_empty();
    let smoke_exit_ms = config.smoke_exit_ms;

    let timings = std::rc::Rc::new(StartupTimings::default());
    let observed = timings.clone();
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            cx.set_reduce_motion(gittsu_platform::reduced_motion());
            bind_application_actions(cx);
            let window_bounds = compute_initial_window_bounds(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(window_bounds)),
                window_min_size: Some(size(px(900.0), px(600.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("gittsu".into()),
                    ..Default::default()
                }),
                focus: true,
                show: true,
                ..Default::default()
            };

            let backend_for_window = Arc::clone(&backend);
            let repos_for_window = repositories.clone();
            let services_for_window = services.clone();

            let opened = cx.open_window(options, move |window, cx| {
                let view = cx.new(|cx| {
                    observe_motion_preference(window, cx);
                    let workspace = WorkspaceView::with_services(
                        backend_for_window,
                        repos_for_window,
                        services_for_window,
                        window,
                        cx,
                    );
                    // Local reads use gix and never need to wait for the system Git probe.
                    let probe = cx
                        .background_executor()
                        .spawn(async { detect_git_operations() });
                    cx.spawn(async move |this, cx| {
                        if let (Some(ops), Some(version)) = probe.await {
                            let _ = this.update(cx, |view, cx| {
                                view.enable_git_operations(ops, version, cx);
                            });
                        }
                    })
                    .detach();
                    workspace
                });
                observe_startup(window, cx, &view, startup_instant, &observed);
                view
            });
            cx.spawn(async move |cx| {
                if opened.await.is_err() {
                    tracing::error!("Could not open the main window");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();

            cx.activate(true);

            if let Some(delay_ms) = smoke_exit_ms {
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(delay_ms))
                        .await;
                    cx.update(|cx| {
                        tracing::info!(delay_ms, "smoke-exit timer elapsed; closing cleanly");
                        cx.quit();
                    });
                })
                .detach();
            }
        });
    startup_result(config, &timings, expects_repository)
}

fn startup_result(
    config: &StartupConfig,
    timings: &StartupTimings,
    expects_repository: bool,
) -> ExitCode {
    if config.smoke_exit_ms.is_some()
        && !timings.complete(
            std::env::var_os("GITTSU_SMOKE_HIDDEN").is_some()
                && std::env::var_os("GITTSU_SMOKE_HOME").is_some(),
            expects_repository,
        )
    {
        tracing::error!("Smoke timer expired before required startup evidence");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn load_initial_repositories(store: Option<&RecentRepositoriesStore>) -> Vec<RepositorySummary> {
    let mut repositories: Vec<RepositorySummary> = Vec::new();

    if let Some(recent_store) = store {
        match recent_store.load() {
            Ok(paths) => {
                for path in paths {
                    // The recent store strips the Windows verbatim drive prefix for display.
                    // Restore it lexically so a replaced symlink cannot change a saved root.
                    let path = if matches!(path.components().next(), Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
                    {
                        let mut native = std::ffi::OsString::from(r"\\?\");
                        native.push(path);
                        PathBuf::from(native)
                    } else {
                        path
                    };
                    let summary = summary_from_path(&path);
                    if !repositories
                        .iter()
                        .any(|existing| existing.path == summary.path)
                    {
                        repositories.push(summary);
                    }
                }
            }
            Err(_) => {
                tracing::warn!("failed to load recent repositories list");
            }
        }
    }

    repositories
}

fn summary_from_path(path: &Path) -> RepositorySummary {
    let name = path.file_name().map_or_else(
        || "repository".to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    RepositorySummary {
        id: RepositoryId::local(path),
        name,
        path: path.to_path_buf(),
    }
}

/// Settings key holding the persisted [`ThemePreference`].
const THEME_SETTING_KEY: &str = "theme";
const DIFF_VIEW_SETTING_KEY: &str = "diff_view";
const SYNTAX_SETTING_KEY: &str = "syntax_highlighting";
const CLONE_DIR_SETTING_KEY: &str = "default_clone_dir";

/// Finds a usable system Git for mutations; `None` keeps gittsu read-only.
fn detect_git_operations() -> (Option<Arc<dyn GitOperations>>, Option<String>) {
    if let Ok(ops) = CliGitOperations::detect() {
        let version = ops.executable().version().to_owned();
        tracing::info!("system Git detected, staging, commits and sync enabled");
        (Some(Arc::new(ops)), Some(version))
    } else {
        tracing::warn!("system Git unavailable, running read-only");
        (None, None)
    }
}

fn load_theme_preference(store: Option<&SettingsStore>) -> ThemePreference {
    let Some(store) = store else {
        return ThemePreference::default();
    };
    if let Ok(value) = store.get(THEME_SETTING_KEY) {
        value
            .as_deref()
            .and_then(ThemePreference::from_key)
            .unwrap_or_default()
    } else {
        tracing::warn!("failed to read settings, using system theme");
        ThemePreference::default()
    }
}

fn build_workspace_services(
    store: Option<Arc<RecentRepositoriesStore>>,
    settings: Option<Arc<SettingsStore>>,
) -> WorkspaceServices {
    let pick_folder = Arc::new(|initial_dir: Option<&Path>| pick_repository_folder(initial_dir));
    let record_recent_repo = store.map(|recent_store| {
        Arc::new(move |path: &Path| {
            if recent_store.record(path).is_err() {
                tracing::warn!("failed to persist recent repository path");
            }
        }) as Arc<dyn Fn(&Path) + Send + Sync>
    });

    let theme_preference = load_theme_preference(settings.as_deref());
    let diff_view_mode = settings
        .as_deref()
        .and_then(|s| s.get(DIFF_VIEW_SETTING_KEY).ok().flatten())
        .map_or(gittsu_workspace::DiffViewMode::Unified, |val| {
            if val == "split" {
                gittsu_workspace::DiffViewMode::Split
            } else {
                gittsu_workspace::DiffViewMode::Unified
            }
        });
    let syntax_highlighting = settings
        .as_deref()
        .and_then(|s| s.get(SYNTAX_SETTING_KEY).ok().flatten())
        .is_none_or(|val| val != "false");
    let default_clone_dir = settings
        .as_deref()
        .and_then(|s| s.get(CLONE_DIR_SETTING_KEY).ok().flatten())
        .filter(|val| !val.trim().is_empty())
        .map(PathBuf::from)
        .or_else(default_clone_directory);

    let save_theme_preference = settings.clone().map(|settings| {
        Arc::new(move |preference: ThemePreference| {
            if settings.set(THEME_SETTING_KEY, preference.key()).is_err() {
                tracing::warn!("failed to persist theme preference");
            }
        }) as Arc<dyn Fn(ThemePreference) + Send + Sync>
    });
    let save_setting = settings.map(|settings| {
        Arc::new(move |key: &str, value: &str| {
            if settings.set(key, value).is_err() {
                tracing::warn!("failed to persist user setting");
            }
        }) as gittsu_workspace::SettingSaverFn
    });

    WorkspaceServices {
        initial_folder: None,
        pick_folder: Some(pick_folder),
        pick_editor: Some(Arc::new(gittsu_platform::pick_conflict_editor)),
        shell_target: Some(Arc::new(gittsu_platform::shell_target)),
        record_recent_repo,
        git_operations: None,
        git_version: None,
        default_clone_dir,
        theme_preference,
        save_theme_preference,
        diff_view_mode,
        syntax_highlighting,
        save_setting,
        forge: None,
    }
}

fn compute_initial_window_bounds(cx: &App) -> Bounds<gpui::Pixels> {
    let mut target_width = 1200.0_f32;
    let mut target_height = 800.0_f32;

    if let Some(display) = cx.primary_display() {
        let bounds = display.bounds();
        let max_width = f32::from(bounds.size.width) * 0.9;
        let max_height = f32::from(bounds.size.height) * 0.9;
        if max_width > 900.0 {
            target_width = target_width.min(max_width);
        }
        if max_height > 600.0 {
            target_height = target_height.min(max_height);
        }
    }

    Bounds::centered(None, size(px(target_width), px(target_height)), cx)
}

fn bind_application_actions(cx: &mut App) {
    cx.bind_keys(default_keybindings());
    cx.bind_keys(gittsu_ui::text_input::keybindings());

    cx.bind_keys([KeyBinding::new("ctrl-q", QuitApp, None)]);

    cx.on_action(|_: &QuitApp, cx| {
        cx.quit();
    });

    cx.on_window_closed(|cx, _window_id| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_local_path() {
        let args = vec![
            OsString::from("gittsu"),
            OsString::from("E:\\repos\\sample"),
        ];
        let parsed = StartupConfig::parse_args(args);
        assert_eq!(parsed.local_path, Some(PathBuf::from("E:\\repos\\sample")));
    }

    #[test]
    fn theme_preference_defaults_to_system_and_round_trips_through_settings()
    -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(load_theme_preference(None), ThemePreference::System);

        let temp = std::env::temp_dir().join(format!("gittsu-app-settings-{}", std::process::id()));
        let store = SettingsStore::new(temp.join("settings.txt"));
        assert_eq!(load_theme_preference(Some(&store)), ThemePreference::System);
        for preference in ThemePreference::ALL {
            store.set(THEME_SETTING_KEY, preference.key())?;
            assert_eq!(load_theme_preference(Some(&store)), preference);
        }
        store.set(THEME_SETTING_KEY, "sepia")?;
        assert_eq!(load_theme_preference(Some(&store)), ThemePreference::System);
        std::fs::remove_dir_all(&temp)?;
        Ok(())
    }

    #[test]
    fn hidden_smoke_requires_snapshot_and_visible_smoke_requires_frames() {
        let timings = StartupTimings::default();
        assert!(!timings.complete(true, true));
        timings.repository_loaded.set(true);
        assert!(timings.complete(true, true));
        assert!(!timings.complete(false, true));
        timings.first_frame.set(Some(Duration::ZERO));
        assert!(!timings.complete(false, true));
        timings.repository_frame.set(Some(Duration::ZERO));
        assert!(timings.complete(false, true));
    }

    #[test]
    fn parses_smoke_exit_timer() {
        let args = vec![
            OsString::from("gittsu"),
            OsString::from("--smoke-exit-ms"),
            OsString::from("250"),
        ];
        let parsed = StartupConfig::parse_args(args);
        assert_eq!(parsed.smoke_exit_ms, Some(250));
    }
}
