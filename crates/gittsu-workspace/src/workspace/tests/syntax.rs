//! Diff syntax highlighting: projection lifetime, languages and stale worker results.
use super::*;
use crate::workspace::loading::SyntaxProjection;

fn added(count: usize, content: &str) -> DiffHunk {
    DiffHunk {
        header: "@@ -0,0 +1 @@".into(),
        lines: vec![
            DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(1),
                content: content.into(),
            };
            count
        ]
        .into(),
    }
}

/// Standard fixture with three files: a small Rust diff, a large Rust diff and Markdown.
fn backend_with_files() -> MockGitBackend {
    let mut backend = MockGitBackend::standard();
    let mut snapshot = backend
        .load_snapshot(&backend.repositories()[0])
        .expect("fixture");
    snapshot.changes = vec![
        make_change(
            "src/lib.rs",
            FileDiff::unified(Arc::from([added(1, "pub fn ok() -> bool { true }")])),
        ),
        make_change(
            "src/big.rs",
            FileDiff::unified(Arc::from([added(5_000, "let x = \"s\"; // c")])),
        ),
        make_change(
            "README.md",
            FileDiff::unified(Arc::from([added(1, "fn not code here")])),
        ),
    ]
    .into();
    backend.insert_snapshot(snapshot);
    backend
}

fn visible_line_tokens(ws: &WorkspaceView) -> Vec<Token> {
    let Some(index) = ws.syntax.index() else {
        return Vec::new();
    };
    (0..ws.cached_diff_rows.len().min(8))
        .filter_map(|ix| match ws.cached_diff_rows.get(ix)? {
            DiffRow::Line { content, .. } => Some(super::super::main_pane::line_tokens(
                index,
                ws.cached_diff_rows.line_position(ix),
                &content,
            )),
            DiffRow::HunkHeader { .. } => None,
        })
        .flatten()
        .collect()
}

#[gpui::test]
fn small_known_diffs_are_highlighted_without_a_plain_frame(cx: &mut TestAppContext) {
    let (view, _ops, cx) =
        workspace_with_operations(cx, backend_with_files(), WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.select_file(Path::new("src/lib.rs"), cx);
        // Ready immediately, before any worker runs.
        let index = ws.syntax.index().expect("small diffs are indexed inline");
        assert_eq!(index.language(), Language::Rust);
        let kinds: Vec<_> = visible_line_tokens(ws).iter().map(|t| t.kind).collect();
        assert!(kinds.contains(&gittsu_core::TokenKind::Keyword));
        assert!(kinds.contains(&gittsu_core::TokenKind::Number));
    });
    assert!(cx.debug_bounds("diff-row-1").is_some());
    click(cx, "file-diff-view-split");
    assert!(cx.debug_bounds("split-diff-row-1").is_some());

    view.update(cx, |ws, cx| ws.select_file(Path::new("README.md"), cx));
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(matches!(ws.syntax, SyntaxProjection::Plain));
        assert!(!ws.cached_diff_rows.is_empty(), "plain files still render");
    });
}

#[gpui::test]
fn large_diffs_are_indexed_on_a_worker_and_stale_results_are_dropped(cx: &mut TestAppContext) {
    let (view, _ops, cx) =
        workspace_with_operations(cx, backend_with_files(), WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.select_file(Path::new("src/big.rs"), cx);
        assert!(matches!(ws.syntax, SyntaxProjection::Preparing { .. }));
    });
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(ws.syntax.index().is_some());
        let kinds: Vec<_> = visible_line_tokens(ws).iter().map(|t| t.kind).collect();
        assert!(kinds.contains(&gittsu_core::TokenKind::String));
        assert!(kinds.contains(&gittsu_core::TokenKind::Comment));
    });

    // Start indexing again, then switch to a plain file before the worker finishes.
    view.update(cx, |ws, cx| {
        ws.select_file(Path::new("README.md"), cx);
        ws.select_file(Path::new("src/big.rs"), cx);
        assert!(matches!(ws.syntax, SyntaxProjection::Preparing { .. }));
        ws.select_file(Path::new("README.md"), cx);
    });
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(
            matches!(view.read(cx).syntax, SyntaxProjection::Plain),
            "a late index for the previous file must not apply"
        );
    });
}

#[gpui::test]
fn a_repository_switch_drops_a_pending_syntax_index(cx: &mut TestAppContext) {
    let backend = backend_with_files();
    let clean = backend.repositories()[1].id.clone();
    let (view, _ops, cx) = workspace_with_operations(cx, backend, WorkspaceServices::default());
    view.update(cx, |ws, cx| {
        ws.select_file(Path::new("src/big.rs"), cx);
        assert!(matches!(ws.syntax, SyntaxProjection::Preparing { .. }));
        ws.select_repository(clean, cx);
    });
    cx.run_until_parked();
    cx.read(|cx| {
        let ws = view.read(cx);
        assert!(
            ws.cached_diff_rows.is_empty(),
            "the clean repository has no diff"
        );
        assert!(
            matches!(ws.syntax, SyntaxProjection::Plain),
            "the previous repository's index must not apply"
        );
    });
}
