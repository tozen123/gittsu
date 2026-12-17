//! Release microbenchmark for both diff projections and commit graph preparation.
use std::{hint::black_box, sync::Arc, time::Instant};

use gittsu_core::{CommitSummary, DiffHunk, DiffLine, DiffLineKind, FileDiff, build_commit_graph};
use gittsu_git::diff::compute_unified_diff;
use gittsu_workspace::diff_viewer::{build_split_diff_rows, flatten_diff_rows};

fn measure<T>(name: &str, iterations: u128, build: impl Fn() -> T) {
    let mut samples = [0; 11];
    for sample in &mut samples {
        let start = Instant::now();
        for _ in 0..iterations {
            black_box(build());
        }
        *sample = start.elapsed().as_nanos() / iterations;
    }
    samples.sort_unstable();
    println!(
        "{name}, median {} ns, range {} to {} ns",
        samples[5], samples[0], samples[10]
    );
}

fn projections(label: &str, diff: &FileDiff, expected: usize) {
    assert_eq!(flatten_diff_rows(diff).len(), expected);
    assert_eq!(build_split_diff_rows(diff).len(), expected);
    measure(&format!("{label} unified"), 1000, || {
        flatten_diff_rows(black_box(diff))
    });
    measure(&format!("{label} split"), 10, || {
        build_split_diff_rows(black_box(diff))
    });
}

fn main() {
    for count in [10_000, 50_000, 200_000] {
        let bytes = "abc\n".repeat(count);
        let diff = compute_unified_diff(b"", bytes.as_bytes(), None);
        projections(&format!("{count} lines"), &diff, count + 1);
    }
    let hunk = DiffHunk {
        header: "@@".into(),
        lines: Arc::from([DiffLine {
            kind: DiffLineKind::Added,
            old_line: None,
            new_line: Some(1),
            content: "line".into(),
        }]),
    };
    projections(
        "10000 short hunks",
        &FileDiff::unified(vec![hunk; 10_000].into()),
        20_000,
    );
    for lanes in [1, 8, 32] {
        let commits: Vec<_> = (0..200)
            .map(|i| CommitSummary {
                id: i.to_string(),
                parents: if i + lanes < 200 {
                    Arc::from([(i + lanes).to_string()])
                } else {
                    Arc::from([])
                },
                refs: Arc::from([]),
                short_id: String::new(),
                summary: String::new(),
                body: None,
                author_name: String::new(),
                author_email: String::new(),
                timestamp_display: String::new(),
                changed_files: Arc::from([]),
                diff: FileDiff::Pending,
            })
            .collect();
        assert_eq!(build_commit_graph(&commits).max_lanes(), lanes);
        measure(&format!("200 commits, {lanes} lanes"), 100, || {
            build_commit_graph(black_box(&commits))
        });
    }
}
