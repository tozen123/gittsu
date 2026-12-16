//! Repeatable row preparation benchmark. Run as a release example, outside the desktop binary.
use std::{hint::black_box, time::Instant};

use gittsu_git::diff::compute_unified_diff;
use gittsu_workspace::diff_viewer::flatten_diff_rows;

fn main() {
    for count in [10_000, 50_000, 200_000] {
        let bytes = "abc\n".repeat(count);
        let diff = compute_unified_diff(b"", bytes.as_bytes(), None);
        let mut samples = [0; 11];
        for sample in &mut samples {
            let start = Instant::now();
            for _ in 0..1_000 {
                black_box(flatten_diff_rows(black_box(&diff)));
            }
            *sample = start.elapsed().as_nanos() / 1_000;
            let rows = flatten_diff_rows(&diff);
            assert_eq!(rows.len(), count + 1);
            for i in 0..40 {
                black_box(rows.get(count - i));
            }
        }
        samples.sort_unstable();
        println!(
            "{count} lines, projection median {} ns, range {} to {} ns",
            samples[5], samples[0], samples[10]
        );
    }
}
