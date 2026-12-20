use super::*;

pub(super) enum SplitProjection {
    Idle,
    Preparing { _task: Task<()> },
    Ready(SplitDiffRows),
}

impl SplitProjection {
    pub(super) const fn rows(&self) -> Option<&SplitDiffRows> {
        match self {
            Self::Ready(rows) => Some(rows),
            _ => None,
        }
    }
}

/// Diffs up to this many lines are lexed while accepting them, so they never flash
/// unhighlighted. Larger diffs are indexed on a worker.
const SYNC_SYNTAX_LINES: usize = 2_000;

/// Syntax state for the displayed diff, tied to its shared hunk allocation.
pub(super) enum SyntaxProjection {
    /// Unknown language or no rows: render plain text.
    Plain,
    /// A worker is lexing a large diff. Rows render plain until it finishes.
    Preparing { _task: Task<()> },
    /// Start states for every line.
    Ready(Arc<SyntaxIndex>),
}

impl SyntaxProjection {
    pub(super) fn index(&self) -> Option<&SyntaxIndex> {
        match self {
            Self::Ready(index) => Some(index),
            _ => None,
        }
    }
}

impl WorkspaceView {
    pub(super) fn set_cached_diff(&mut self, diff: &FileDiff, cx: &mut Context<Self>) {
        if !matches!(diff, FileDiff::Unified { hunks, .. } if Arc::ptr_eq(hunks,self.cached_diff_rows.hunks()))
        {
            self.cached_diff_rows = flatten_diff_rows(diff);
            self.split = SplitProjection::Idle;
            self.prepare_syntax(cx);
            self.refresh_find(cx);
        }
        self.prepare_split(cx);
    }

    /// Language of the file whose diff is displayed.
    fn diff_language(&self) -> Option<Language> {
        match self.state.active_tab() {
            SidebarTab::Changes => Language::from_path(self.state.selected_file()?),
            SidebarTab::History => Language::from_path(
                self.loaded_commit_detail
                    .as_ref()?
                    .changed_files
                    .get(self.commit_file)?,
            ),
        }
    }

    pub(super) fn prepare_syntax(&mut self, cx: &mut Context<Self>) {
        if !self.services.syntax_highlighting {
            self.syntax = SyntaxProjection::Plain;
            return;
        }
        let hunks = Arc::clone(self.cached_diff_rows.hunks());
        let language = if hunks.is_empty() {
            None
        } else {
            self.diff_language()
        };
        let Some(language) = language else {
            self.syntax = SyntaxProjection::Plain;
            return;
        };
        let lines: usize = hunks.iter().map(|hunk| hunk.lines.len()).sum();
        if lines <= SYNC_SYNTAX_LINES {
            self.syntax = SyntaxProjection::Ready(Arc::new(SyntaxIndex::build(language, &hunks)));
            return;
        }
        let source = Arc::clone(&hunks);
        let generation = self.diff_generation;
        let repo = self.active_repo_id.clone();
        let task = cx.spawn(async move |this, cx| {
            let index = cx
                .background_executor()
                .spawn(async move { SyntaxIndex::build(language, &hunks) })
                .await;
            let _ = this.update(cx, |ws, cx| {
                if ws.diff_generation == generation
                    && ws.active_repo_id == repo
                    && Arc::ptr_eq(ws.cached_diff_rows.hunks(), &source)
                {
                    ws.syntax = SyntaxProjection::Ready(Arc::new(index));
                    cx.notify();
                }
            });
        });
        self.syntax = SyntaxProjection::Preparing { _task: task };
    }

    pub(super) fn prepare_split(&mut self, cx: &mut Context<Self>) {
        if self.diff_view_mode != DiffViewMode::Split
            || self.cached_diff_rows.is_empty()
            || !matches!(self.split, SplitProjection::Idle)
        {
            return;
        }
        let hunks = Arc::clone(self.cached_diff_rows.hunks());
        let source = Arc::clone(&hunks);
        let generation = self.diff_generation;
        let repo = self.active_repo_id.clone();
        let task = cx.spawn(async move |this, cx| {
            let rows = cx
                .background_executor()
                .spawn(async move { index_split_hunks(hunks) })
                .await;
            let _ = this.update(cx, |ws, cx| {
                if ws.diff_generation == generation
                    && ws.active_repo_id == repo
                    && Arc::ptr_eq(ws.cached_diff_rows.hunks(), &source)
                {
                    ws.split = SplitProjection::Ready(rows);
                    ws.scroll_to_find_match();
                    cx.notify();
                }
            });
        });
        self.split = SplitProjection::Preparing { _task: task };
    }

    pub(super) fn clear_cached_diff_rows(&mut self) {
        self.cached_diff_rows = crate::diff_viewer::DiffRows::default();
        self.split = SplitProjection::Idle;
        self.syntax = SyntaxProjection::Plain;
        self.find.invalidate();
    }

    pub(super) fn clear_diff_cache(&mut self) {
        self.diff_generation = self.diff_generation.wrapping_add(1);
        self.active_diff_task = None;
        self.loaded_file_diff = None;
        self.loaded_commit_detail = None;
        self.diff_loading = false;
        self.diff_error = None;
        self.clear_cached_diff_rows();
    }

    pub(super) fn load_active_repository(&mut self, same_repository: bool, cx: &mut Context<Self>) {
        let Some(target_repo) = self.active_repository().cloned() else {
            return;
        };

        let subscribe = self.live.begin_read(same_repository);
        self.request_generation = self.request_generation.wrapping_add(1);
        let generation = self.request_generation;
        let target_id = target_repo.id.clone();
        let discover = self.pending_discovery.contains(&target_id);
        let backend = Arc::clone(&self.backend);
        self.dismiss_dialog(cx);

        let previous = self
            .state
            .snapshot()
            .filter(|s| s.summary.id == target_id)
            .map(|s| (s.history.clone(), Arc::clone(&self.cached_commit_graph)));
        self.state.begin_load(same_repository);
        self.load_phase = gittsu_core::LoadPhase::Opening;
        let show_progress = self.state.snapshot().is_none();
        let (progress, phases) = async_channel::bounded(1);
        if !same_repository {
            self.history_layout = history::HistoryLayout::Compact;
            self.clear_diff_cache();
        }
        cx.notify();

        tracing::debug!(
            generation,
            same_repository,
            "starting background repository load"
        );

        // Start the read now rather than when the foreground first polls the task. At
        // startup that overlaps the repository read with the first window frame.
        let work = cx.background_executor().spawn(async move {
            let started = std::time::Instant::now();
            let discovered = if discover {
                match backend.discover_repository(&target_repo.path) {
                    Ok(found) => found,
                    Err(error) => return (None, None, Err(error)),
                }
            } else {
                target_repo
            };
            let discovered_at = started.elapsed();
            let stream = if subscribe {
                if show_progress {
                    let _ = progress.force_send((gittsu_core::LoadPhase::Watching, None));
                }
                live::Stream::open(backend.as_ref(), &discovered)
            } else {
                None
            };
            let watched_at = started.elapsed();
            let mut loaded_at = watched_at;
            let result = backend
                .load_snapshot_with_progress(&discovered, &|phase, preview| {
                    if show_progress {
                        let _ = progress.force_send((phase, preview.cloned()));
                    }
                })
                .map(|snapshot| {
                    loaded_at = started.elapsed();
                    let graph = previous
                        .and_then(|(history, graph)| {
                            std::ptr::eq(history.commits(), snapshot.history.commits())
                                .then_some(graph)
                        })
                        .unwrap_or_else(|| {
                            Arc::new(build_commit_graph(snapshot.history.commits()))
                        });
                    (snapshot, graph)
                });
            let finished = started.elapsed();
            // Phase durations only, never paths or names.
            tracing::debug!(
                discover_us = discovered_at.as_micros(),
                watch_us = watched_at.saturating_sub(discovered_at).as_micros(),
                snapshot_us = loaded_at.saturating_sub(watched_at).as_micros(),
                graph_us = finished.saturating_sub(loaded_at).as_micros(),
                "load worker phases"
            );
            (discover.then_some(discovered), stream, result)
        });
        self.active_load_task = Some(cx.spawn(async move |this, cx| {
            while let Ok((phase, preview)) = phases.recv().await {
                if phases.is_closed() {
                    break;
                }
                let _ = this.update(cx, |view, cx| {
                    if view.request_generation == generation
                        && view.active_repo_id.as_ref() == Some(&target_id)
                    {
                        view.load_phase = phase;
                        if let Some(snapshot) = preview {
                            view.show_verified_changes(snapshot, cx);
                        }
                        cx.notify();
                    }
                });
            }
            let (resolved, stream, result) = work.await;

            let _ = this.update(cx, |view, cx| {
                view.finish_load(target_id, generation, resolved, stream, result, cx);
            });
        }));
    }

    pub(super) fn show_verified_changes(
        &mut self,
        snapshot: RepositorySnapshot,
        cx: &mut Context<Self>,
    ) {
        if self.state.snapshot().is_some()
            || !matches!(snapshot.history, CommitHistory::Loading)
            || !self
                .active_repository()
                .is_some_and(|r| r.id == snapshot.summary.id && r.path == snapshot.summary.path)
        {
            return;
        }
        self.state.apply_snapshot(snapshot);
        // Keep mutations and watcher refreshes gated until this worker finishes.
        self.state.begin_load(true);
        self.sync_selected_diff(cx);
    }

    fn finish_load(
        &mut self,
        target_id: RepositoryId,
        generation: u64,
        resolved: Option<RepositorySummary>,
        stream: Option<live::Stream>,
        result: Result<(RepositorySnapshot, Arc<CommitGraph>), GitError>,
        cx: &mut Context<Self>,
    ) {
        if self.request_generation != generation || self.active_repo_id.as_ref() != Some(&target_id)
        {
            return;
        }
        // Pin even when the first status read fails. A retry must never
        // discover a parent if this checkout subsequently disappears.
        let target_id = if let Some(root) = resolved {
            self.pending_discovery.remove(&target_id);
            self.repositories
                .retain(|r| r.id != target_id && r.id != root.id);
            let id = root.id.clone();
            self.repositories.insert(0, root);
            self.activate_repository(id.clone(), cx);
            id
        } else {
            target_id
        };
        let accepting = std::time::Instant::now();
        if let Some(stream) = stream {
            self.attach_stream(target_id.clone(), stream, cx);
        }
        self.apply_background_result(&target_id, generation, result, cx);
        tracing::debug!(
            accept_us = accepting.elapsed().as_micros(),
            "snapshot accepted on the UI thread"
        );
    }

    fn update_repository_name(&mut self, summary: &RepositorySummary) {
        if let Some(entry) = self
            .repositories
            .iter_mut()
            .find(|repo| repo.id == summary.id)
        {
            entry.name.clone_from(&summary.name);
        }
    }

    /// Applies an asynchronous background load result only if both repository identity
    /// and request generation still match the active session.
    pub(super) fn apply_background_result(
        &mut self,
        repo_id: &RepositoryId,
        generation: u64,
        result: Result<(RepositorySnapshot, Arc<CommitGraph>), GitError>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.request_generation || self.active_repo_id.as_ref() != Some(repo_id) {
            tracing::debug!(
                generation,
                active_generation = self.request_generation,
                "discarding stale background repository response"
            );
            return;
        }

        let result = result.and_then(|(snapshot, graph)| {
            if &snapshot.summary.id == repo_id
                && self
                    .active_repository()
                    .is_some_and(|root| root.path == snapshot.summary.path)
            {
                Ok((snapshot, graph))
            } else {
                Err(GitError::BackendFailure {
                    message: "Repository identity changed while loading. Reopen the repository."
                        .into(),
                    detail: String::new(),
                })
            }
        });
        match result {
            Ok((snapshot, graph)) => {
                self.update_repository_name(&snapshot.summary);
                let finishing_preview = self.state.snapshot().is_some_and(|s| {
                    matches!(s.history, CommitHistory::Loading)
                        && Arc::ptr_eq(&s.changes, &snapshot.changes)
                });
                if (finishing_preview
                    || !matches!(
                        self.state.load_state(),
                        gittsu_core::LoadState::Refreshing(_)
                    ))
                    && let Some(record) = self.services.record_recent_repo.clone()
                {
                    let path = snapshot.summary.path.clone();
                    self.persist(move || record(&path), cx);
                }
                let snapshot_id = snapshot.summary.id.clone();
                let manual = self.manual_refresh_generation == Some(generation);
                self.cached_commit_graph = graph;
                let previous_file = self
                    .state
                    .selected_file_change()
                    .filter(|file| {
                        self.state.active_tab() == SidebarTab::Changes
                            && self.loaded_file_diff.is_some()
                            && !self.diff_loading
                            && matches!(file.diff, FileDiff::Pending)
                            && self.live.excludes(&file.path)
                            && file
                                .previous_path
                                .as_deref()
                                .is_none_or(|path| self.live.excludes(path))
                            && self.state.snapshot().is_some_and(|old| {
                                old.summary == snapshot.summary
                                    && old.branch == snapshot.branch
                                    && old.commit_review.is_some()
                                    && old.commit_review == snapshot.commit_review
                            })
                    })
                    .cloned();
                self.state.apply_snapshot(snapshot);
                let reuse_file = previous_file
                    .as_ref()
                    .is_some_and(|file| self.state.selected_file_change() == Some(file));
                if self.manual_refresh_generation == Some(generation) {
                    self.manual_refresh_generation = None;
                    self.record_activity(&snapshot_id, "Refreshed", cx);
                }
                self.show_error_details = false;
                // A worktree edit cannot change the contents of the selected commit.
                let reuse_detail = self.state.active_tab() == SidebarTab::History
                    && self.loaded_commit_detail.as_ref().is_some_and(|detail| {
                        self.state.selected_commit() == Some(detail.commit_id.as_str())
                    });
                if !finishing_preview || self.state.active_tab() == SidebarTab::History {
                    if !reuse_detail && !reuse_file {
                        self.clear_diff_cache();
                    }
                    self.sync_selected_diff(cx);
                }
                self.refresh_github_link(manual, cx);
            }
            Err(error) => {
                tracing::warn!("repository load failed");
                if self.manual_refresh_generation == Some(generation) {
                    self.manual_refresh_generation = None;
                }
                self.cached_commit_graph = Arc::new(CommitGraph::empty());
                self.state.apply_failure(error);
                self.clear_diff_cache();
                self.show_error_details = false;
            }
        }
        self.drain_changes(cx);
        cx.notify();
    }

    pub(super) fn sync_selected_diff(&mut self, cx: &mut Context<Self>) {
        self.diff_error = None;
        // Inline selections must also invalidate a pending worker for the previous tab.
        if self.diff_loading {
            self.clear_diff_cache();
        }

        match self.state.active_tab() {
            SidebarTab::Changes => {
                let Some(snapshot) = self.state.snapshot() else {
                    self.clear_diff_cache();
                    return;
                };
                let Some(change) = self.state.selected_file_change().cloned() else {
                    self.clear_diff_cache();
                    return;
                };
                if change.is_conflicted() {
                    self.clear_diff_cache();
                    return;
                }
                if !change.has_side(self.diff_side) {
                    self.diff_side = change.default_diff_side();
                }

                if !matches!(change.diff, FileDiff::Pending) {
                    self.diff_loading = false;
                    self.loaded_file_diff = None;
                    self.set_cached_diff(&change.diff, cx);
                    return;
                }

                if let Some((loaded_path, side, diff)) = &self.loaded_file_diff
                    && loaded_path.as_path() == change.path.as_path()
                    && *side == self.diff_side
                {
                    let diff = diff.clone();
                    self.diff_loading = false;
                    self.set_cached_diff(&diff, cx);
                    return;
                }

                self.spawn_file_diff_load(snapshot.summary.clone(), change, cx);
            }
            SidebarTab::History => {
                let Some(snapshot) = self.state.snapshot() else {
                    self.clear_diff_cache();
                    return;
                };
                let Some(commit) = self.state.selected_commit_summary().cloned() else {
                    self.clear_diff_cache();
                    return;
                };

                if !matches!(commit.diff, FileDiff::Pending) {
                    self.diff_loading = false;
                    self.loaded_commit_detail = None;
                    self.set_cached_diff(&commit.diff, cx);
                    return;
                }

                if let Some(detail) = &self.loaded_commit_detail
                    && detail.commit_id == commit.id
                {
                    let diff = detail.file_preview(self.commit_file).clone();
                    self.diff_loading = false;
                    self.set_cached_diff(&diff, cx);
                    return;
                }

                self.spawn_commit_detail_load(snapshot.summary.clone(), commit.id, cx);
            }
        }
    }

    fn spawn_file_diff_load(
        &mut self,
        summary: RepositorySummary,
        change: FileChange,
        cx: &mut Context<Self>,
    ) {
        self.diff_generation = self.diff_generation.wrapping_add(1);
        let diff_gen = self.diff_generation;
        let repo_id = summary.id.clone();
        let target_path = change.path.clone();
        let side = self.diff_side;
        let backend = Arc::clone(&self.backend);

        self.diff_loading = true;
        self.loaded_file_diff = None;
        self.clear_cached_diff_rows();

        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { backend.load_file_diff(&summary, &change, side) })
                .await;

            let _ = this.update(cx, |view, cx| {
                if view.diff_generation != diff_gen
                    || view.active_repo_id.as_ref() != Some(&repo_id)
                    || view.state.selected_file() != Some(target_path.as_path())
                    || view.diff_side != side
                {
                    return;
                }
                view.diff_loading = false;
                match result {
                    Ok(diff) => {
                        view.set_cached_diff(&diff, cx);
                        view.loaded_file_diff = Some((target_path, side, diff));
                        view.diff_error = None;
                    }
                    Err(err) => {
                        view.clear_cached_diff_rows();
                        view.diff_error = Some(err);
                    }
                }
                cx.notify();
            });
        });

        self.active_diff_task = Some(task);
    }

    fn spawn_commit_detail_load(
        &mut self,
        summary: RepositorySummary,
        commit_id: String,
        cx: &mut Context<Self>,
    ) {
        self.diff_generation = self.diff_generation.wrapping_add(1);
        let diff_gen = self.diff_generation;
        let repo_id = summary.id.clone();
        let target_commit_id = commit_id.clone();
        self.commit_file = 0;
        let backend = Arc::clone(&self.backend);

        self.diff_loading = true;
        self.loaded_commit_detail = None;
        self.clear_cached_diff_rows();

        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { backend.load_commit_detail(&summary, &commit_id) })
                .await;

            let _ = this.update(cx, |view, cx| {
                if view.diff_generation != diff_gen
                    || view.active_repo_id.as_ref() != Some(&repo_id)
                    || view.state.selected_commit() != Some(target_commit_id.as_str())
                {
                    return;
                }
                view.diff_loading = false;
                match result {
                    Ok(detail) => {
                        // Store the detail first: the displayed file's language comes from it.
                        let preview = detail.file_preview(0).clone();
                        view.loaded_commit_detail = Some(detail);
                        view.set_cached_diff(&preview, cx);
                        view.diff_error = None;
                    }
                    Err(err) => {
                        view.clear_cached_diff_rows();
                        view.diff_error = Some(err);
                    }
                }
                cx.notify();
            });
        });

        self.active_diff_task = Some(task);
    }
}
