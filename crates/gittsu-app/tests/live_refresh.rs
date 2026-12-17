//! Exercise native filesystem delivery through the real Changes view.
// Fixture and UI setup failures should identify the missing prerequisite.
#![allow(clippy::expect_used)]

use gittsu_core::{FileDiff, GitBackend};
use gittsu_git::GixGitBackend;
use gittsu_workspace::WorkspaceView;
use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px};
use std::{
    fs,
    path::Path,
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

fn wait_for_update(cx: &mut VisualTestContext, ready: impl Fn(&mut VisualTestContext) -> bool) {
    // Native notifications run outside GPUI's simulated clock.
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "native edit never reached the view"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui::test]
fn native_edits_update_the_list_and_selected_diff(cx: &mut TestAppContext) {
    // GPUI must accept real OS watcher wakeups from another thread.
    cx.dispatcher.allow_parking();
    let fixture = tempfile::tempdir().expect("temporary checkout");
    let root = fixture.path();
    assert!(
        Command::new("git")
            .current_dir(root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", root.join("empty.config"))
            .args(["init", "--quiet", "-b", "main"])
            .status()
            .expect("git init")
            .success()
    );
    let backend = Arc::new(GixGitBackend::new());
    let summary = backend
        .discover_repository(root)
        .expect("discover checkout");
    let (view, cx) =
        cx.add_window_view(|window, cx| WorkspaceView::new(backend, vec![summary], window, cx));
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .state()
                .snapshot()
                .expect("initial status")
                .changes
                .is_empty()
        );
    });
    fs::write(root.join("a.txt"), "first\n").expect("create first file");
    fs::write(root.join("b.txt"), "second\n").expect("create second file");
    wait_for_update(cx, |cx| cx.debug_bounds("file-check-1").is_some());
    let check = cx
        .debug_bounds("file-check-1")
        .expect("visible second checkbox");
    assert!(check.size.height > px(0.));
    cx.simulate_click(check.center() + point(px(60.), px(0.)), Modifiers::none());
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).state().selected_file(),
            Some(Path::new("b.txt"))
        );
    });
    fs::write(root.join("b.txt"), "edited\n").expect("rewrite selected file");
    wait_for_update(cx, |cx| {
        cx.read(|cx| matches!(view.read(cx).active_file_diff(),
        Some(FileDiff::Unified { hunks, .. }) if hunks.iter().any(|h| h.lines.iter().any(|l| l.content.trim() == "edited"))))
    });
    assert!(cx.debug_bounds("diff-row-1").is_some());
}
