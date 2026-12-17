# Performance Engineering

gittsu is architected for responsiveness on large repositories from Milestone 0.1.

## Aspirational Performance Budgets

These are engineering targets to guide measurement and optimization, not unverified guarantees:

| Metric | Initial Target |
| --- | --- |
| Cold startup to interactive window | `< 500 ms` |
| Idle memory usage | `< 100 MB` |
| Idle CPU usage | Near `0%` |
| Scrolling frame rate | `>= 60 FPS` (target `120 FPS` on capable hardware) |
| Synchronous Git work in `render()` | `0` |
| Full collection clones per frame | `0` |
| Release executable size | `< 25 MB` |

## Milestone 0.4.2 measurement plan

Compare baseline and candidate release builds on the same machine, display scale, viewport and fixtures. Record revisions, OS, hardware, refresh rate, toolchain and sample counts. Keep the first launch separate from at least five warm launches. Report medians and ranges, including failures and timeouts.

1. Run visible smoke with 500 files and with `./scripts/smoke.ps1 -Files 10000 -DelayMs 10000`. Time launch to first workspace and loaded repository callbacks separately from snapshot preparation. Record working set and sampled CPU interval. Exclude fixture creation and the exit timer. Report unavailable timings when instrumentation is missing. Hidden runs provide no reliable frame measurements.
2. Count snapshots and selected diff loads after startup for idle, an ignored burst exceeding 256 paths, 50 saves to an unrelated file and 50 selected-file rewrites. Record event loss and time to the final accepted content. Require no idle scans or reads for proven ignored output, no redundant diff for proven unrelated saves and fresh content after relevant changes. Report conservative fallback reads separately.
3. Scroll the visible Changes list through 10,000 files, History through 200 commits and both diff modes through a large contiguous insertion and 10,000 fragmented hunks. Repeat the same input sequence and duration per build. Verify a non-default row remains selectable after scrolling. Record frame count, median and p95 frame intervals and frames exceeding the display interval using a desktop profiler. Separate initial projection and mode-switch cost from steady scrolling. Report unmeasured cases explicitly. Startup callbacks and projection microbenchmarks cannot establish scrolling FPS.

### 0.4.2 Windows measurements, December 17, 2026

The 0.4.2 working tree based on `676a22c` ran on Windows 11 Home with an i5-13420H, Intel UHD Graphics and Rust 1.100.1. The release executable measured 14,619,648 bytes. After compilation finished, five warm process launches per size used fresh isolated profiles and untracked files. Run `./scripts/smoke.ps1 -Hidden -LiveChanges -DelayMs 7000 -Files 500` and repeat with `-Files 10000`. Fixture creation precedes the timer. Every launch recorded exactly two snapshots including startup after 50 writes to one new file.

| Files | First accepted snapshot, median (range) | Sampled working set | CPU time over approximately one second |
| ---: | ---: | ---: | ---: |
| 500 | 553 ms (439?843) | 71.1?71.2 MiB | 0?15.6 ms |
| 10,000 | 1,872 ms (731?2,548) | 73.0?73.6 MiB | 0?31.3 ms |

Both medians exceed 500 ms. Snapshot acceptance and visible interactivity are separate milestones. The earlier hidden baseline failed its frame requirement and lacked an acceptance timestamp. No comparable cold-start, visible-window or GPU timing was collected, so these samples cannot establish a speedup or confirm the interactive startup budget.

The following debug GPUI samples cover a single sequential run with 60 scroll requests per fixture. Each request includes dispatch through the test context until parked. Long tail times merit desktop profiling before making smoothness claims.

| Control | Rows | Median (ms) | p95 (ms) |
| --- | ---: | ---: | ---: |
| Changes | 10,000 | 18.23 | 70.52 |
| History | 200 | 21.82 | 77.29 |
| Unified, single insertion | 200,001 | 19.32 | 49.31 |
| Split, single insertion | 200,001 | 24.62 | 83.08 |
| Unified, 10,000 hunks | 20,000 | 21.95 | 63.48 |
| Split, 10,000 hunks | 20,000 | 18.57 | 43.58 |

### Reproduce the headless scrolling check

Run these tests sequentially from the workspace root in PowerShell. The fixtures scroll in 60 steps, drain the GPUI dispatcher after each step and verify final row visibility and non-default selections. The measurements include test layout and scheduling overhead. They cannot measure GPU frame intervals.

```powershell
$previous = $env:GITTSU_PROFILE_SCROLL
try {
    $env:GITTSU_PROFILE_SCROLL = '1'
    cargo test -p gittsu-workspace --lib --locked -- --test-threads=1 --nocapture scroll_large_changes capped_wide_history
} finally {
    $env:GITTSU_PROFILE_SCROLL = $previous
}
```

## Reproducible checks for 0.4.1

```powershell
cargo run --release -p gittsu-app --example diff_projection --locked
cargo build --release -p gittsu-app --locked
(Get-Item ./target/release/gittsu.exe).Length
./scripts/smoke.ps1 -Files 10000 -DelayMs 10000
```

The release example prepares inputs before timing. It reports the median of 11 batches of constructions and drops, amortized per call. Each batch runs 1,000 unified projections, 10 split projections or 100 graph layouts. Single insertions use four-byte lines. The fragmented fixture uses 10,000 one-line hunks. Graphs use 200 synthetic commits across parallel chains. The desktop binary accepts a path and `--smoke-exit-ms`. Large synthetic data belongs in examples and test fixtures.

`DiffRows` shares the underlying hunks, builds one offset per hunk and uses binary search for visible rows. The cost depends on hunk count. A single large insertion tests the former line-copy cost. It does not represent a many-hunk diff, Git conversion, text shaping, layout, painting or scrolling FPS.

The pre-change December 2026 review timed eager projection of the same inputs individually on Windows x64. Medians were 1.233 ms, 6.029 ms and 24.237 ms, respectively. The old timing excluded destruction. Keep this historical context separate from current batch timings.

## Observed 0.4.1 measurements (Windows x64)

- **Environment:** Windows 11 Home Single Language (`x86_64-pc-windows-msvc`), Intel Core i5-13420H, 23.7 GB RAM, Intel UHD Graphics (Direct3D 11.1), `rustc 1.100.1 (20ddd0171 2026-11-25)`, `git 2.49.0.windows.1`, `--release` profile.
- **Release executable (`target/release/gittsu.exe`):** `14,199,808` bytes (`13.54 MiB`; target `< 25 MB`).
- **Release `diff_projection` example** (single-hunk insertion, median of 11 batches of 1,000 constructions + drops):
  - `10,000` lines: median `72 ns` (range `39`–`80 ns`)
  - `50,000` lines: median `36 ns` (range `36`–`38 ns`)
  - `200,000` lines: median `36 ns` (range `36`–`37 ns`)
- **Isolated Windows native smoke (`scripts/smoke.ps1`, `--release`):**
  - `500` untracked files (`-DelayMs 5000`): first workspace frame callback `248 ms`, first repository frame callback `287 ms`, post-launch sample `75.8 MiB` working set (`109.4 ms` CPU over `1,022 ms`).
  - `10,000` untracked files (`-DelayMs 10000`): first workspace frame callback `1,222 ms`, first repository frame callback `1,290 ms`, post-launch idle sample `77.2 MiB` working set (`0.0 ms` CPU over `1,000 ms`).
- **Scope limits:** These checks do not measure multi-hunk diffs, text shaping, GPU frame pacing / scrolling FPS, or sustained interactive desktop sessions.

## What to measure on a desktop

- Record build profile, hardware, OS, Git and Rust versions, repository shape and cold versus warm caches. Run the normal release profile. Build the small profile only on request.
- Measure workspace and repository frame callbacks separately. A callback indicates GPUI scheduled a frame. It cannot certify actual presentation or time to user input.
- On a representative large checkout, measure repeated refresh and repository switches, peak and idle memory, idle CPU and frame-time percentiles while scrolling files, branches and diffs. Test many small hunks as well as long lines. Keep raw results with the procedure.
- Report the actual binary size in bytes. Treat all older demo startup and synthetic fixture timings as historical. No frame-rate, memory or startup target is verified by the projection example.

## Work budgets

Keep Git, storage, network and subprocess work off the render path. Recompute selected indices and status counts when accepting a snapshot. Virtualize rows, index local branch names for membership tests and reuse successful history by root, symbolic HEAD, full tip ID and ref fingerprint. File, commit, diagnostic and tracking limits are documented in [Git backend](GIT_BACKEND.md).

## History and split projection measurements

Windows x64 release example, December 2026. The timings include index construction and destruction, excluding Git reads, text shaping, GPUI layout, painting and scrolling. They do not establish a frame rate.

| Input | Unified median | Split median |
| --- | ---: | ---: |
| 10,000 lines | 69 ns | 4,140 ns |
| 50,000 lines | 36 ns | 60,530 ns |
| 200,000 lines | 44 ns | 493,630 ns |
| 10,000 short hunks | 8,746 ns | 1,103,800 ns |

With compact History rows, median preparation for 200 commits took 50,170 ns at one lane, 87,577 ns at eight lanes and 151,950 ns at 32 lanes. Compact and Full graph share this geometry. Unchanged shared history reuses the accepted graph. Split preparation scans the lines once on demand, storing a header and contiguous runs rather than an entry for each line. Alternating edits can still require memory proportional to the number of lines.

### Windows release smoke after the history changes

The release executable measured 14,342,656 bytes. The isolated Windows fixture produced the following single-run samples on December 17, 2026.

| Untracked files | Timer | Workspace callback | Repository callback | Sampled working set | CPU sample |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 500 | 5 s | 403 ms | 445 ms | 77.3 MiB | 0.0 ms over 1,016 ms |
| 10,000 | 10 s | 1,351 ms | 1,439 ms | 78.2 MiB | 0.0 ms over 1,010 ms |

The larger fixture exceeded the 500 ms startup target. These are individual runs with uncontrolled cache warmth. The disposable checkout has no commits, so the launch check does not exercise populated graph painting. Use the separate GPUI History interaction tests for viewport regressions and desktop profiling for sustained scrolling.
