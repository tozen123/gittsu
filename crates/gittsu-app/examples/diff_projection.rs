//! Release microbenchmark for diff projections, syntax indexing, find, list filters and
//! commit graph preparation.
use std::{hint::black_box, sync::Arc, time::Instant};

use gittsu_core::{
    CommitSummary, DiffHunk, DiffLine, DiffLineKind, FileDiff, Language, SyntaxIndex, TextQuery,
    build_commit_graph, find_in_hunks,
};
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
    // Realistic Rust source lines: keywords, a call, a string and a trailing comment.
    for count in [10_000, 200_000] {
        let line = DiffLine {
            kind: DiffLineKind::Added,
            old_line: None,
            new_line: Some(1),
            content: r#"    let value = parse_entry(&input, "key", 42); // read the entry"#.into(),
        };
        let hunks = [DiffHunk {
            header: "@@".into(),
            lines: vec![line; count].into(),
        }];
        measure(&format!("{count} Rust lines syntax index"), 1, || {
            SyntaxIndex::build(Language::Rust, black_box(&hunks))
        });
        // A query that matches nothing scans every line; one on every line stops at the cap.
        assert!(find_in_hunks(&hunks, "missing").is_empty());
        measure(&format!("{count} Rust lines find, no match"), 1, || {
            find_in_hunks(black_box(&hunks), "missing")
        });
        measure(
            &format!("{count} Rust lines find, match per line"),
            1,
            || find_in_hunks(black_box(&hunks), "ENTRY"),
        );
    }
    let fragmented = vec![hunk.clone(); 10_000];
    assert_eq!(find_in_hunks(&fragmented, "line").len(), 10_000);
    measure("10000 short hunks find", 10, || {
        find_in_hunks(black_box(&fragmented), "line")
    });
    let paths: Vec<std::path::PathBuf> = (0..10_000)
        .map(|i| format!("crates/module_{}/src/file_{i}.rs", i % 50).into())
        .collect();
    let Some(query) = TextQuery::new("MODULE_7/src") else {
        return;
    };
    assert_eq!(paths.iter().filter(|p| query.matches_path(p)).count(), 200);
    measure("10000 paths filter", 10, || {
        paths
            .iter()
            .filter(|path| query.matches_path(black_box(path)))
            .count()
    });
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
