//! Main GPUI workspace entity, layout panes, keyboard navigation, and background Git orchestration.

mod git_actions;
mod loading;
mod main_pane;
mod overlays;
mod sidebar;
mod status_bar;
mod toolbar;

mod session;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gittsu_core::{
    CommitDetail, CommitGraph, CommitHistory, CommitRefKind, CommitSummary, DiffSide, FileChange,
    FileDiff, FileStatus, GitBackend, GitError, GitOperations, GraphRow, RepositoryId,
    RepositorySnapshot, RepositoryState, RepositorySummary, SidebarTab, SyncAction,
    build_commit_graph,
};
use gittsu_ui::{
    Button, ButtonVariant, CheckState, Checkbox, CommitGraphCell, ControlMetrics, EmptyState,
    ErrorState, FileRow, GittsuMark, GraphCellEdge, GraphCellLane, Icon, IconButton, LoadingState,
    SegmentItem, SegmentedControl, Spacing, StatusBadge, StatusTone, Theme, ThemeMode,
    ThemePreference, ToolbarSection, Typography,
};
use gpui::{
    Context, Div, FocusHandle, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Role, SharedString, Stateful, Subscription, Task, UniformListScrollHandle,
    Window, WindowAppearance, div, prelude::*, px, uniform_list,
};

pub use self::git_actions::OperationKind;
use self::git_actions::{
    BranchListState, DialogState, NoticeState, RunningOperation, WorkspaceInputs,
};
use crate::actions::{
    ClearSelection, CloneRepository, CommitChanges, FocusNextControl, FocusPreviousControl,
    NewBranch, OpenRepository, RefreshRepository, SelectNextItem, SelectPreviousItem, ShowChanges,
    ShowHistory, ToggleDiffView, ToggleTheme,
};
use crate::diff_viewer::{
    DiffRow, DiffViewMode, SplitDiffRow, SplitDiffRows, flatten_diff_rows, format_byte_size,
    index_split_hunks, render_diff_row, render_split_diff_row,
};

/// Blocking native folder picker callback invoked on GPUI's background executor.
pub type FolderPickerFn = Arc<dyn Fn(Option<&Path>) -> Option<PathBuf> + Send + Sync>;

/// Persistence hook invoked on GPUI's background executor when a repository opens cleanly.
pub type RecentRepoRecorderFn = Arc<dyn Fn(&Path) + Send + Sync>;

/// Persistence hook for the user's appearance choice, invoked on the background executor.
pub type ThemePreferenceSaverFn = Arc<dyn Fn(ThemePreference) + Send + Sync>;

/// Optional platform shell services injected by the composition root (`gittsu-app`).
///
/// Keeps `gittsu-workspace` decoupled from `gittsu-platform` and `gittsu-git` while
/// supporting native folder pickers, persistence, and repository mutations.
#[derive(Clone, Default)]
pub struct WorkspaceServices {
    /// Blocking native folder picker invoked on GPUI's background executor.
    pub pick_folder: Option<FolderPickerFn>,
    /// Persistence hook invoked on GPUI's background executor when a repository opens cleanly.
    pub record_recent_repo: Option<RecentRepoRecorderFn>,
    /// Repository mutations (stage, commit, branches, sync, clone). `None` keeps the
    /// workspace read-only, for example when no supported Git executable was found.
    pub git_operations: Option<Arc<dyn GitOperations>>,
    /// Folder new clones go into by default.
    pub default_clone_dir: Option<PathBuf>,
    /// Appearance choice restored at startup.
    pub theme_preference: ThemePreference,
    /// Persists a changed appearance choice.
    pub save_theme_preference: Option<ThemePreferenceSaverFn>,
}

/// Root GPUI view owning application session state and orchestrating background Git loads.
pub struct WorkspaceView {
    backend: Arc<dyn GitBackend>,
    services: WorkspaceServices,
    sessions: session::Sessions,
    window: gpui::AnyWindowHandle,
    return_focus: Option<FocusHandle>,
    cancel_focus: FocusHandle,
    confirm_focus: FocusHandle,
    choose_focus: FocusHandle,
    dialog_generation: u64,
    review_task: Option<Task<()>>,
    persistence: Option<Task<()>>,
    repositories: Vec<RepositorySummary>,
    active_repo_id: Option<RepositoryId>,
    state: RepositoryState,
    theme: Theme,
    theme_preference: ThemePreference,
    system_appearance: ThemeMode,
    request_generation: u64,
    active_load_task: Option<Task<()>>,
    diff_generation: u64,
    active_diff_task: Option<Task<()>>,
    loaded_file_diff: Option<(PathBuf, DiffSide, FileDiff)>,
    diff_side: DiffSide,
    loaded_commit_detail: Option<CommitDetail>,
    diff_loading: bool,
    diff_error: Option<GitError>,
    open_menu: Option<OpenMenu>,
    sidebar_width: f32,
    sidebar_resizing: bool,
    show_error_details: bool,
    diff_view_mode: DiffViewMode,
    cached_diff_rows: crate::diff_viewer::DiffRows,
    split: loading::SplitProjection,
    cached_commit_graph: Arc<CommitGraph>,
    operation: Option<RunningOperation>,
    operation_generation: u64,
    operation_task: Option<Task<()>>,
    progress_task: Option<Task<()>>,
    last_activity: Option<status_bar::StatusActivity>,
    status_tick_task: Option<Task<()>>,
    manual_refresh_generation: Option<u64>,
    notice: Option<NoticeState>,
    dialog: Option<DialogState>,
    branches: BranchListState,
    branch_generation: u64,
    branch_task: Option<Task<()>>,
    inputs: WorkspaceInputs,
    focus_handle: FocusHandle,
    refresh_focus_handle: FocusHandle,
    repo_selector_focus_handle: FocusHandle,
    branch_selector_focus_handle: FocusHandle,
    sync_focus_handle: FocusHandle,
    app_menu_focus_handle: FocusHandle,
    files_scroll_handle: UniformListScrollHandle,
    commits_scroll_handle: UniformListScrollHandle,
    diff_scroll_handle: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceView {
    /// Creates a new [`WorkspaceView`] with an injected [`GitBackend`] and initial repository list.
    #[must_use]
    pub fn new(
        backend: Arc<dyn GitBackend>,
        repositories: Vec<RepositorySummary>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_services(
            backend,
            repositories,
            WorkspaceServices::default(),
            window,
            cx,
        )
    }

    /// Creates a new [`WorkspaceView`] with injected [`GitBackend`] and [`WorkspaceServices`].
    ///
    /// Immediately queues a background load for the first repository when `repositories` is non-empty.
    #[must_use]
    pub fn with_services(
        backend: Arc<dyn GitBackend>,
        repositories: Vec<RepositorySummary>,
        services: WorkspaceServices,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        // Resolve the single application font once; GPUI would otherwise substitute a
        // proportional font for a missing family and misalign diff columns.
        let font_family = Typography::resolve_font_family(&cx.text_system().all_font_names());
        let system_appearance = mode_for_appearance(window.appearance());
        let theme_preference = services.theme_preference;
        let theme = Theme::for_mode(theme_preference.resolve(system_appearance == ThemeMode::Dark))
            .with_font_family(font_family);

        let inputs = WorkspaceInputs::new(&theme, cx);
        let subscriptions = inputs.subscribe(window, cx);

        let initial_id = repositories.first().map(|repo| repo.id.clone());
        let mut view = Self {
            backend,
            services,
            repositories,
            sessions: session::Sessions::default(),
            window: window.window_handle(),
            return_focus: None,
            cancel_focus: cx.focus_handle(),
            confirm_focus: cx.focus_handle(),
            choose_focus: cx.focus_handle(),
            dialog_generation: 0,
            review_task: None,
            persistence: None,
            active_repo_id: initial_id,
            state: RepositoryState::new(),
            theme,
            theme_preference,
            system_appearance,
            request_generation: 0,
            active_load_task: None,
            diff_generation: 0,
            active_diff_task: None,
            loaded_file_diff: None,
            diff_side: DiffSide::default(),
            loaded_commit_detail: None,
            diff_loading: false,
            diff_error: None,
            open_menu: None,
            sidebar_width: ControlMetrics::SIDEBAR_WIDTH,
            sidebar_resizing: false,
            show_error_details: false,
            diff_view_mode: DiffViewMode::default(),
            cached_diff_rows: crate::diff_viewer::DiffRows::default(),
            split: loading::SplitProjection::Idle,
            cached_commit_graph: Arc::new(CommitGraph::empty()),
            operation: None,
            operation_generation: 0,
            operation_task: None,
            progress_task: None,
            last_activity: None,
            status_tick_task: None,
            manual_refresh_generation: None,
            notice: None,
            dialog: None,
            branches: BranchListState::Idle,
            branch_generation: 0,
            branch_task: None,
            inputs,
            focus_handle,
            refresh_focus_handle: cx.focus_handle(),
            repo_selector_focus_handle: cx.focus_handle(),
            branch_selector_focus_handle: cx.focus_handle(),
            sync_focus_handle: cx.focus_handle(),
            app_menu_focus_handle: cx.focus_handle(),
            files_scroll_handle: UniformListScrollHandle::new(),
            commits_scroll_handle: UniformListScrollHandle::new(),
            diff_scroll_handle: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };

        if view.active_repo_id.is_some() {
            view.load_active_repository(false, cx);
        }

        view
    }

    /// Returns a read-only reference to the domain [`RepositoryState`].
    #[must_use]
    pub const fn state(&self) -> &RepositoryState {
        &self.state
    }

    /// Returns a read-only reference to the precomputed commit network graph.
    #[must_use]
    pub fn commit_graph(&self) -> &CommitGraph {
        &self.cached_commit_graph
    }

    /// Returns the currently active [`RepositoryId`], if any.
    #[must_use]
    pub const fn active_repo_id(&self) -> Option<&RepositoryId> {
        self.active_repo_id.as_ref()
    }

    /// Returns the current monotonic request generation counter.
    #[must_use]
    pub const fn request_generation(&self) -> u64 {
        self.request_generation
    }

    /// Returns the currently active [`ThemeMode`].
    #[must_use]
    pub const fn theme_mode(&self) -> ThemeMode {
        self.theme.mode
    }

    /// Returns the user's appearance choice (System, Light, or Dark).
    #[must_use]
    pub const fn theme_preference(&self) -> ThemePreference {
        self.theme_preference
    }

    /// Switches between the warm dark and warm light themes (an explicit choice).
    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.set_theme_mode(self.theme.mode.toggle(), cx);
    }

    /// Forces the light or dark appearance, keeping the resolved font family.
    pub fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        let preference = match mode {
            ThemeMode::Dark => ThemePreference::Dark,
            ThemeMode::Light => ThemePreference::Light,
        };
        self.set_theme_preference(preference, cx);
    }

    /// Applies and persists an appearance choice; `System` follows the OS appearance.
    pub fn set_theme_preference(&mut self, preference: ThemePreference, cx: &mut Context<Self>) {
        if self.theme_preference != preference {
            self.theme_preference = preference;
            if let Some(save) = self.services.save_theme_preference.clone() {
                self.persist(move || save(preference), cx);
            }
        }
        self.apply_theme(cx);
    }

    /// Recomputes the theme from the preference and the system appearance.
    fn apply_theme(&mut self, cx: &mut Context<Self>) {
        let mode = self
            .theme_preference
            .resolve(self.system_appearance == ThemeMode::Dark);
        let theme = Theme::for_mode(mode).with_font_family(self.theme.typography.font_family);
        if theme != self.theme {
            self.theme = theme;
            for input in self.inputs.all() {
                input.update(cx, |input, cx| input.set_theme(theme, cx));
            }
        }
        cx.notify();
    }

    /// Returns the current sidebar width in logical pixels.
    #[must_use]
    pub const fn sidebar_width(&self) -> f32 {
        self.sidebar_width
    }

    /// Resizes the sidebar to `requested` pixels, clamped to keep both panes usable in a
    /// window `window_width` pixels wide.
    pub fn resize_sidebar(&mut self, requested: f32, window_width: f32, cx: &mut Context<Self>) {
        let width = clamp_sidebar_width(requested, window_width);
        if (width - self.sidebar_width).abs() > f32::EPSILON {
            self.sidebar_width = width;
            cx.notify();
        }
    }

    fn close_menus(&mut self, cx: &mut Context<Self>) -> bool {
        let was_open = self.open_menu.take().is_some();
        if was_open {
            cx.notify();
        }
        was_open
    }

    /// Opens `menu`, or closes it when it is already the open one.
    fn toggle_menu(&mut self, menu: OpenMenu, cx: &mut Context<Self>) {
        self.open_menu = if self.open_menu == Some(menu) {
            None
        } else {
            Some(menu)
        };
        cx.notify();
    }

    fn is_menu_open(&self, menu: OpenMenu) -> bool {
        self.open_menu == Some(menu)
    }

    /// Returns the active [`RepositorySummary`], if any.
    #[must_use]
    pub fn active_repository(&self) -> Option<&RepositorySummary> {
        let id = self.active_repo_id.as_ref()?;
        self.repositories.iter().find(|repo| &repo.id == id)
    }

    /// Returns the active file diff currently displayed (either inline or loaded on demand).
    #[must_use]
    pub fn active_file_diff(&self) -> Option<&FileDiff> {
        let change = self.state.selected_file_change()?;
        if let Some((loaded_path, side, diff)) = &self.loaded_file_diff
            && loaded_path.as_path() == change.path.as_path()
            && *side == self.diff_side
        {
            return Some(diff);
        }
        Some(&change.diff)
    }

    /// Returns the active commit detail loaded on demand for the currently selected commit, if any.
    #[must_use]
    pub fn active_commit_detail(&self) -> Option<&CommitDetail> {
        let commit = self.state.selected_commit_summary()?;
        self.loaded_commit_detail
            .as_ref()
            .filter(|detail| detail.commit_id == commit.id)
    }

    // Preserve acceptance order without waiting for disk I/O on the foreground executor.
    fn persist(&mut self, write: impl FnOnce() + Send + 'static, cx: &mut Context<Self>) {
        let previous = self.persistence.take();
        self.persistence = Some(cx.background_executor().spawn(async move {
            if let Some(task) = previous {
                task.await;
            }
            write();
        }));
    }

    /// Opens the native folder picker on a background thread and loads the chosen repository.
    pub fn open_repository_dialog(&mut self, cx: &mut Context<Self>) {
        if self.dialog.is_some() {
            return;
        }
        let generation = self.request_generation;
        self.open_menu = None;
        let Some(pick_folder) = self.services.pick_folder.clone() else {
            return;
        };
        let initial_dir = self
            .active_repository()
            .and_then(|repo| repo.path.parent().map(Path::to_path_buf));

        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { pick_folder(initial_dir.as_deref()) })
                .await;

            if let Some(path) = picked {
                let _ = this.update(cx, |view, cx| {
                    if view.request_generation == generation && view.dialog.is_none() {
                        view.open_repository_path(path, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// Opens a local directory path, promoting or adding it to the repository list and loading it.
    pub fn open_repository_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_menu = None;
        let name = path.file_name().map_or_else(
            || "repository".to_owned(),
            |s| s.to_string_lossy().into_owned(),
        );
        let id = RepositoryId::local(&path);

        if let Some(existing_idx) = self
            .repositories
            .iter()
            .position(|repo| repo.path == path || repo.id == id)
        {
            let existing = self.repositories.remove(existing_idx);
            let existing_id = existing.id.clone();
            self.repositories.insert(0, existing);
            self.activate_repository(existing_id, cx);
        } else {
            self.repositories.insert(
                0,
                RepositorySummary {
                    id: id.clone(),
                    name,
                    path,
                },
            );
            self.activate_repository(id, cx);
        }

        self.show_error_details = false;
        self.clear_diff_cache();
        self.load_active_repository(false, cx);
    }

    /// Switches to another repository by [`RepositoryId`] and triggers a background load.
    pub fn select_repository(&mut self, id: RepositoryId, cx: &mut Context<Self>) {
        self.open_menu = None;
        let same_repo = self.active_repo_id.as_ref() == Some(&id);
        if same_repo && self.state.load_state().error().is_none() {
            cx.notify();
            return;
        }
        if !self.repositories.iter().any(|repo| repo.id == id) {
            return;
        }

        self.activate_repository(id, cx);
        self.show_error_details = false;
        self.clear_diff_cache();
        self.load_active_repository(false, cx);
    }

    /// Refreshes the currently active repository on the background executor.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.active_repo_id.is_some() {
            self.load_active_repository(true, cx);
            self.manual_refresh_generation = Some(self.request_generation);
        }
    }

    /// Returns the currently active [`DiffViewMode`] (`Unified` or `Split`).
    #[must_use]
    pub const fn diff_view_mode(&self) -> DiffViewMode {
        self.diff_view_mode
    }

    /// Switches the diff presentation layout (`Unified` or `Split`).
    pub fn set_diff_view_mode(&mut self, mode: DiffViewMode, cx: &mut Context<Self>) {
        if self.diff_view_mode == mode {
            return;
        }
        self.diff_view_mode = mode;
        self.prepare_split(cx);
        cx.notify();
    }

    /// Toggles between unified and split diff views.
    pub fn toggle_diff_view_mode(&mut self, cx: &mut Context<Self>) {
        self.set_diff_view_mode(self.diff_view_mode.toggled(), cx);
    }

    /// Switches the active sidebar tab (`Changes` or `History`) and updates the diff projection.
    pub fn set_tab(&mut self, tab: SidebarTab, cx: &mut Context<Self>) {
        if self.state.active_tab() == tab {
            return;
        }
        self.state.set_tab(tab);
        self.sync_selected_diff(cx);
        cx.notify();
    }

    /// Selects a changed file by exact path identity and loads/updates its diff projection.
    pub fn select_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        let reselected = self.state.selected_file() == Some(path);
        if self.state.select_file(path) {
            if !reselected && let Some(change) = self.state.selected_file_change() {
                self.diff_side = change.default_diff_side();
            }
            self.sync_selected_diff(cx);
            cx.notify();
        }
    }

    /// Selects a commit by exact ID and loads/updates its commit detail diff projection.
    pub fn select_commit(&mut self, commit_id: &str, cx: &mut Context<Self>) {
        if self.state.select_commit(commit_id) {
            self.sync_selected_diff(cx);
            cx.notify();
        }
    }

    /// Moves selection down one item in the active sidebar list.
    pub fn select_next_item(&mut self, cx: &mut Context<Self>) {
        if self.state.select_next() {
            self.sync_selected_diff(cx);
            cx.notify();
        }
    }

    /// Moves selection up one item in the active sidebar list.
    pub fn select_previous_item(&mut self, cx: &mut Context<Self>) {
        if self.state.select_previous() {
            self.sync_selected_diff(cx);
            cx.notify();
        }
    }

    /// Dismisses an open dialog or dropdown overlay, or clears selection in the active tab.
    pub fn clear_selection_or_overlay(&mut self, cx: &mut Context<Self>) {
        if self.dialog.is_some() {
            self.close_dialog(cx);
            return;
        }
        if self.close_menus(cx) {
            return;
        }
        if self.state.clear_selection() {
            self.clear_diff_cache();
            cx.notify();
        }
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.theme.colors;

        let root = div().id("workspace-root");
        Self::track_sidebar_drag(root, cx)
            .key_context("Workspace")
            .role(Role::Application)
            .aria_label("gittsu Git client")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &ClearSelection, _, cx| {
                this.clear_selection_or_overlay(cx);
            }))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.modal_tab(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.modal_tab(true, window, cx);
            }))
            .when(self.dialog.is_none(), |root| {
                root.on_action(cx.listener(|this, _: &ShowChanges, _, cx| {
                    this.set_tab(SidebarTab::Changes, cx);
                }))
                .on_action(cx.listener(|this, _: &ShowHistory, _, cx| {
                    this.set_tab(SidebarTab::History, cx);
                }))
                .on_action(cx.listener(|this, _: &RefreshRepository, _, cx| {
                    this.refresh(cx);
                }))
                .on_action(cx.listener(|this, _: &SelectNextItem, _, cx| {
                    this.select_next_item(cx);
                }))
                .on_action(cx.listener(|this, _: &SelectPreviousItem, _, cx| {
                    this.select_previous_item(cx);
                }))
                .on_action(cx.listener(|this, _: &ToggleTheme, _, cx| {
                    this.toggle_theme(cx);
                }))
                .on_action(cx.listener(|this, _: &ToggleDiffView, _, cx| {
                    this.toggle_diff_view_mode(cx);
                }))
                .on_action(cx.listener(|this, _: &OpenRepository, _, cx| {
                    this.open_repository_dialog(cx);
                }))
                .on_action(cx.listener(|this, _: &CommitChanges, _, cx| {
                    this.commit(cx);
                }))
                .on_action(cx.listener(|this, _: &NewBranch, window, cx| {
                    this.open_new_branch_dialog(window, cx);
                }))
                .on_action(cx.listener(
                    |this, _: &CloneRepository, window, cx| {
                        this.open_clone_dialog(window, cx);
                    },
                ))
            })
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.text_primary)
            .font_family(self.theme.typography.font_family)
            .child(self.render_toolbar(cx))
            .children(self.render_notice(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(self.render_sidebar(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(self.render_main_pane(cx)),
                    ),
            )
            .child(self.render_status_bar(cx))
            .child(self.render_sidebar_resize_handle(cx))
            .when_some(self.open_menu, |this, menu| {
                this.child(Self::render_menu_backdrop(cx))
                    .child(match menu {
                        OpenMenu::Repository => self.render_repo_dropdown(cx).into_any_element(),
                        OpenMenu::Branch => self.render_branch_menu(cx).into_any_element(),
                        OpenMenu::App => self.render_app_menu(cx).into_any_element(),
                    })
            })
            .children(self.render_dialog(cx))
    }
}

impl WorkspaceView {
    /// Transparent backdrop under an open menu: a click anywhere outside the menu closes it.
    fn render_menu_backdrop(cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("menu-backdrop")
            .absolute()
            .top(px(ControlMetrics::TOOLBAR_HEIGHT))
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.close_menus(cx);
                }),
            )
    }

    /// Window-wide pointer tracking for an in-progress sidebar drag.
    fn track_sidebar_drag(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
            if !this.sidebar_resizing {
                return;
            }
            if event.pressed_button == Some(MouseButton::Left) {
                let window_width = f32::from(window.viewport_size().width);
                this.resize_sidebar(f32::from(event.position.x), window_width, cx);
            } else {
                // The button was released outside the window.
                this.sidebar_resizing = false;
                cx.notify();
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _: &MouseUpEvent, _, cx| {
                if this.sidebar_resizing {
                    this.sidebar_resizing = false;
                    cx.notify();
                }
            }),
        )
    }
}

/// The popover menu currently open, if any (at most one at a time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenMenu {
    /// Recent-repository dropdown under the repository section.
    Repository,
    /// Branch list under the branch section.
    Branch,
    /// Hamburger application menu.
    App,
}

/// Maps the OS window appearance to a theme mode.
/// One row of the changes list: staging checkbox, path, and per-side status badges.
fn render_change_row(
    ix: usize,
    change: &FileChange,
    is_selected: bool,
    can_stage: bool,
    theme: &Theme,
    cx: &mut Context<WorkspaceView>,
) -> FileRow {
    let path_for_click = change.path.clone();
    let path_for_check = change.path.clone();
    let check_state = match (change.has_staged(), change.has_unstaged()) {
        (true, false) => CheckState::Checked,
        (true, true) => CheckState::Indeterminate,
        _ => CheckState::Unchecked,
    };
    let check_label = if check_state == CheckState::Checked {
        format!("Unstage {}", change.display_path())
    } else {
        format!("Stage {}", change.display_path())
    };

    let mut row = FileRow::new(
        ("file-row", ix),
        change.file_name_display(),
        change.parent_dir_display().map(Into::into),
        is_selected,
        *theme,
    )
    .checkbox(
        Checkbox::new(
            SharedString::from(format!("file-check-{ix}")),
            check_state,
            check_label,
            *theme,
        )
        .disabled(!can_stage)
        .on_click(cx.listener(move |view, _, _, cx| {
            view.toggle_file_staged(&path_for_check, cx);
        })),
    )
    .on_click(cx.listener(move |view, _, window, cx| {
        window.focus(&view.focus_handle, cx);
        view.select_file(&path_for_click, cx);
    }));

    if let Some(staged) = change.staged {
        let (icon, tone) = file_badge(staged);
        row = row.staged_badge(icon, tone);
    }
    if let Some(unstaged) = change.unstaged {
        let (icon, tone) = file_badge(unstaged);
        row = row.unstaged_badge(icon, tone);
    }
    row
}

const fn mode_for_appearance(appearance: WindowAppearance) -> ThemeMode {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeMode::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => ThemeMode::Light,
    }
}

/// Hit-area width of the sidebar resize handle, centered on the sidebar's right edge.
const SIDEBAR_HANDLE_WIDTH: f32 = 6.0;

/// Clamps a requested sidebar width so the sidebar stays within
/// [`ControlMetrics::SIDEBAR_MIN_WIDTH`]..[`ControlMetrics::SIDEBAR_MAX_WIDTH`] and the main
/// pane keeps at least [`ControlMetrics::MAIN_PANE_MIN_WIDTH`].
fn clamp_sidebar_width(requested: f32, window_width: f32) -> f32 {
    let max = ControlMetrics::SIDEBAR_MAX_WIDTH
        .min(window_width - ControlMetrics::MAIN_PANE_MIN_WIDTH)
        .max(ControlMetrics::SIDEBAR_MIN_WIDTH);
    requested.clamp(ControlMetrics::SIDEBAR_MIN_WIDTH, max)
}

const fn file_badge(status: FileStatus) -> (Icon, StatusTone) {
    match status {
        FileStatus::Added | FileStatus::Untracked => (Icon::Plus, StatusTone::Success),
        FileStatus::Modified => (Icon::Dot, StatusTone::Warning),
        FileStatus::Deleted => (Icon::Minus, StatusTone::Danger),
        FileStatus::Conflicted => (Icon::CircleAlert, StatusTone::Danger),
        FileStatus::Renamed => (Icon::ArrowRight, StatusTone::Accent),
    }
}

fn build_graph_cell(
    row: &GraphRow,
    max_lanes: usize,
    is_selected: bool,
    theme: &Theme,
) -> CommitGraphCell {
    CommitGraphCell::new(
        row.lane,
        row.color_index,
        row.is_merge,
        is_selected,
        row.has_incoming,
        max_lanes,
        *theme,
    )
    .pass_through(
        row.pass_through
            .iter()
            .map(|lane| GraphCellLane {
                lane: lane.lane,
                color_index: lane.color_index,
            })
            .collect(),
    )
    .incoming(
        row.incoming
            .iter()
            .map(|edge| GraphCellEdge {
                from_lane: edge.from_lane,
                to_lane: edge.to_lane,
                color_index: edge.color_index,
            })
            .collect(),
    )
    .outgoing(
        row.outgoing
            .iter()
            .map(|edge| GraphCellEdge {
                from_lane: edge.from_lane,
                to_lane: edge.to_lane,
                color_index: edge.color_index,
            })
            .collect(),
    )
}

fn render_commit_row(
    index: usize,
    commit: &CommitSummary,
    graph_row: Option<&GraphRow>,
    max_lanes: usize,
    is_selected: bool,
    theme: &Theme,
    cx: &mut Context<WorkspaceView>,
) -> gpui::Stateful<gpui::Div> {
    let colors = theme.colors;
    let typography = theme.typography;
    let commit_id = commit.id.clone();
    let graph_cell = graph_row.map(|row| build_graph_cell(row, max_lanes, is_selected, theme));

    div()
        .id(("commit-row", index))
        .debug_selector(move || format!("commit-row-{index}"))
        .role(Role::ListItem)
        .aria_label(commit.summary.clone())
        .flex()
        .items_center()
        .w_full()
        .h(px(ControlMetrics::COMMIT_ROW_HEIGHT))
        .bg(if is_selected {
            colors.surface_selected
        } else {
            colors.surface
        })
        .cursor_pointer()
        .hover(move |style| {
            if is_selected {
                style.bg(colors.surface_selected)
            } else {
                style.bg(colors.surface_hover)
            }
        })
        .on_click(cx.listener(move |view, _, _, cx| {
            view.select_commit(&commit_id, cx);
        }))
        .children(graph_cell)
        .child(
            div()
                .debug_selector(move || format!("commit-text-{index}"))
                .flex()
                .flex_col()
                .justify_center()
                .flex_1()
                .min_w_0()
                .h_full()
                .pr(px(Spacing::MD))
                .gap(px(Spacing::XS))
                .border_b_1()
                .border_color(colors.border_subtle)
                .child(render_commit_summary_line(commit, is_selected, theme))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(Spacing::SM))
                        .text_size(px(typography.caption))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(Spacing::SM))
                                .min_w_0()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .text_color(colors.accent_text)
                                        .child(commit.short_id.clone()),
                                )
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .text_color(colors.text_secondary)
                                        .child(commit.author_name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(colors.text_muted)
                                .child(commit.timestamp_display.clone()),
                        ),
                ),
        )
}

fn render_commit_summary_line(commit: &CommitSummary, is_selected: bool, theme: &Theme) -> Div {
    let colors = theme.colors;
    let typography = theme.typography;
    let visible_refs = commit.refs.iter().take(2);
    let extra_refs = commit.refs.len().saturating_sub(2);

    div()
        .flex()
        .items_center()
        .gap(px(Spacing::XS))
        .w_full()
        .min_w_0()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(typography.body))
                .font_weight(if is_selected {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(colors.text_primary)
                .child(commit.summary.clone()),
        )
        .children(visible_refs.map(|commit_ref| {
            let tone = match commit_ref.kind {
                CommitRefKind::Head => StatusTone::Accent,
                CommitRefKind::LocalBranch => StatusTone::Success,
                CommitRefKind::Tag => StatusTone::Warning,
                CommitRefKind::RemoteBranch => StatusTone::Muted,
            };
            StatusBadge::new(commit_ref.name.clone(), tone, *theme)
        }))
        .when(extra_refs > 0, |el| {
            el.child(StatusBadge::new(
                format!("+{extra_refs}"),
                StatusTone::Muted,
                *theme,
            ))
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
