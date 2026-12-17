//! Own one event stream per active repository. Coalesce changes while Git is busy.
use super::{
    Context, DialogState, GitBackend, OpenMenu, RepositoryId, RepositorySummary, Task, Window,
    WorkspaceView,
};
use gittsu_core::RepositoryWatch;
use std::sync::Arc;
use std::time::{Duration, Instant};

const RETRY: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(super) struct LiveRefresh {
    generation: u64,
    listener: Option<Task<()>>,
    pending: bool,
    last_read: Option<Instant>,
}

pub(super) struct Stream {
    subscription: Option<RepositoryWatch>,
    events: async_channel::Receiver<Instant>,
}

impl Stream {
    // Register before reading status, so changes during the initial read remain queued.
    pub(super) fn open(backend: &dyn GitBackend, summary: &RepositorySummary) -> Option<Self> {
        let (send, events) = async_channel::bounded(1);
        let signal = Arc::new(move |at| {
            let _ = send.force_send(at);
        });
        let subscription = match backend.watch_repository(summary, signal) {
            Ok(None) => return None,
            Ok(Some(guard)) => Some(guard),
            Err(_) => None,
        };
        Some(Self {
            subscription,
            events,
        })
    }
}

impl LiveRefresh {
    pub(super) fn begin_read(&mut self, same_repository: bool) -> bool {
        if !same_repository {
            self.generation = self.generation.wrapping_add(1);
            self.listener = None;
        }
        self.pending = false;
        self.last_read = Some(Instant::now());
        self.listener.is_none()
    }
}

impl WorkspaceView {
    pub(super) fn attach_stream(
        &mut self,
        repo: RepositoryId,
        stream: Stream,
        cx: &mut Context<Self>,
    ) {
        let generation = self.live.generation;
        self.live.listener = Some(cx.spawn(async move |this, cx| {
            let Stream {
                subscription,
                events,
            } = stream;
            while let Ok(at) = events.recv().await {
                let active = this.update(cx, |view, cx| {
                    if view.live.generation != generation
                        || view.active_repo_id.as_ref() != Some(&repo)
                    {
                        return false;
                    }
                    // A later manual or post-write read already includes this entire burst.
                    if view.live.last_read.is_some_and(|start| at < start) {
                        return true;
                    }
                    view.live.pending = true;
                    view.drain_changes(cx);
                    true
                });
                if !matches!(active, Ok(true)) {
                    return;
                }
            }
            drop(subscription);
            tracing::warn!("Live notifications stopped. Retrying on a delayed refresh");
            cx.background_executor().timer(RETRY).await;
            let _ = this.update(cx, |view, cx| {
                if view.live.generation == generation && view.active_repo_id.as_ref() == Some(&repo)
                {
                    view.live.listener = None;
                    view.live.pending = true;
                    view.drain_changes(cx);
                }
            });
        }));
    }

    pub(super) fn on_live_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Reconcile missed events (for example network mounts) after returning to the app.
        if window.is_window_active()
            && self.live.listener.is_some()
            && self.dialog.is_none()
            && self
                .live
                .last_read
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(2))
        {
            self.live.pending = true;
            self.drain_changes(cx);
        }
    }

    pub(super) fn drain_changes(&mut self, cx: &mut Context<Self>) {
        if !self.live.pending
            || self.operation.is_some()
            || self.state.load_state().is_loading()
            || matches!(
                self.dialog,
                Some(DialogState::Clone { .. } | DialogState::NewBranch { .. })
            )
        {
            return;
        }
        // A discard review must be invalidated, never replayed against the new state.
        if self.is_menu_open(OpenMenu::Branch) {
            self.open_menu = None;
            self.toggle_branch_menu(cx);
        }
        self.load_active_repository(true, cx);
    }
}
