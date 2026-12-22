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

### Packed history on Windows, December 18, 2026

Compared the existing release executable at `cb1e7af` with the working tree on Windows 11 Home, i5-13420H and Rust 1.100.1. A disposable checkout contained 2,000 linear commits and 2,000 packed remote-tracking refs, each pointing to a distinct commit. Both builds used the same checkout and fresh isolated profiles. Alternating the launch order across pairs, run each executable hidden with `--smoke-exit-ms 4500` and Git debug logging. Write one untracked file after the first snapshot and read `history_us` from both snapshot phase records.

| Measurement | Original median (range) | Updated median (range) |
| --- | ---: | ---: |
| Initial history | 106.9 ms (77.9–116.6) | 12.1 ms (11.1–15.5) |
| Unchanged history after an edit | 105.1 ms (75.0–131.7) | 14.1 ms (7.7–18.3) |
| Launch to first accepted snapshot | 472 ms (388–565) | 344 ms (300–393) |

Each column uses five warm launches after compilation finished. The first launch per build took 645 ms and 382 ms respectively to accept the snapshot. All 12 launches in this batch succeeded. An earlier original-build launch timed out at 30 seconds during verification, and a subsequent full batch overlapped debug linking. Both were excluded from this batch. The timeout cause is unresolved. Hidden launches do not measure a visible frame or scrolling. Smaller ref sets may show much less benefit.

### Windows Git process waits, December 18, 2026

The previous Git runner slept 40 ms between exit checks. A Windows subprocess probe compared that loop with a bounded process-handle wait on the same machine. Each case used one warm-up and ten measured runs of real Git. The fetch used a disposable local remote with no new objects. The probe compared the Windows process exit timestamp with the time the caller observed completion.

| Command | Median delay with polling (range) | Median delay with bounded waits (range) |
| --- | ---: | ---: |
| `git --version` | 33.2 ms (2.0–42.1) | 0.8 ms (0.3–1.0) |
| `git fetch --prune --progress -- origin` | 27.1 ms (9.3–38.5) | 1.0 ms (0.2–5.0) |

These figures isolate the wait strategy in a separate probe. They exclude time spent in Git, network transfer, pipe drainage and the subsequent repository refresh. The runner tests exercise timeout, wakeup and late cancellation directly.

### 0.5.0 Windows measurements, December 18, 2026

The 0.5.0 working tree based on `afd6760` ran on the same i5-13420H laptop with Rust 1.100.1. The release executable measured 14,763,008 bytes, up 143,360 bytes from 0.4.2 for syntax highlighting, filters and find. Five hidden launches per size used `./scripts/smoke.ps1 -Hidden -LiveChanges -DelayMs 7000 -Files 500` and `-Files 10000`. Every launch recorded exactly two snapshots after 50 external writes.

| Files | First accepted snapshot, median (range) | Sampled working set | CPU time over approximately one second |
| ---: | ---: | ---: | ---: |
| 500 | 453 ms (389–538) | 71.2–71.3 MiB | 0 ms |
| 10,000 | 2,093 ms (1,815–4,093) | 72.9–73.1 MiB | 0–15.6 ms |

One visible launch of each size gave these callbacks:

| Files | First workspace frame | Snapshot accepted | First repository frame | Working set |
| ---: | ---: | ---: | ---: | ---: |
| 500 | 1,236 ms | 1,274 ms | 1,281 ms | 76.0 MiB |
| 10,000 | 747 ms | 905 ms | 907 ms | 78.1 MiB |

The 500-file hidden median now meets the 500 ms target, but the 10,000-file case and both visible launches miss it. Startup phase logging shows where the time goes. Set `RUST_LOG=gittsu_git=debug,gittsu_workspace=debug` to log `snapshot phases` (open, review, branch, status, recheck and history), `load worker phases` (discover, watch, snapshot and graph) and the UI-thread acceptance time. Profiling 10,000-file launches with these logs gave the following results:

- Status took 50–100 ms on an idle machine. Earlier 220–560 ms samples coincided with other system load. An isolated `gix` status probe took 25–45 ms warm.
- Accepting the snapshot on the UI thread took under 10 ms.
- Window creation and the first frame took 360–1,333 ms. This comes before any repository work and dominates visible startup.
- The repository load now starts on a worker immediately, without waiting for the foreground executor to poll it. This brought acceptance to about 80–95 ms after the first frame, a small gain.

Three visible launches on the gittsu repository itself used an isolated profile. The snapshot took 43–83 ms on the worker, of which history took 23–51 ms and status 11–16 ms. Acceptance followed the first frame by 39–83 ms, but the first frame took 675–2,173 ms. In an earlier batch, one launch logged only its workspace frame before exiting. Three repeat launches with exit codes captured all succeeded, so that launch was not investigated further.

The hidden 10,000-file runs start straight after the script writes the fixture. Windows file scanning of the new files is a likely cause of their slower status, but this was not isolated. Window creation belongs to GPUI and the graphics driver. It needs desktop profiling before any claim of a faster interactive window.

### 0.6 GitHub integration size, December 18, 2026

Adding the GitHub client, native TLS and Credential Manager storage brought the release executable to 15,400,448 bytes (14.69 MiB), 637,440 bytes more than 0.5.0 and still under the 25 MB budget. A single hidden 500-file launch with the new binary accepted its first snapshot after 770 ms, with a 71.4 MiB working set and 0 ms CPU in the one-second sample. That one run is slower than the five-run 0.5.0 range above and is not a measured regression. The isolated smoke profile never creates the GitHub services, and a signed-out session makes no GitHub request, so startup does no extra network work.

### 0.4.2 Windows measurements, December 17, 2026

The 0.4.2 working tree based on `676a22c` ran on Windows 11 Home with an i5-13420H, Intel UHD Graphics and Rust 1.100.1. The release executable measured 14,619,648 bytes. After compilation finished, five warm process launches per size used fresh isolated profiles and untracked files. Run `./scripts/smoke.ps1 -Hidden -LiveChanges -DelayMs 7000 -Files 500` and repeat with `-Files 10000`. Fixture creation precedes the timer. Every launch recorded exactly two snapshots including startup after 50 writes to one new file.

| Files | First accepted snapshot, median (range) | Sampled working set | CPU time over approximately one second |
| ---: | ---: | ---: | ---: |
| 500 | 553 ms (439–843) | 71.1–71.2 MiB | 0–15.6 ms |
| 10,000 | 1,872 ms (731–2,548) | 73.0–73.6 MiB | 0–31.3 ms |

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

### Syntax index preparation, December 18, 2026

Run `cargo run --release -p gittsu-app --example diff_projection --locked`. Building the per-line lexer state for a single hunk of generated Rust took a median of 4.50 ms for 10,000 lines (range 4.27–6.76 ms) and 89.4 ms for 200,000 lines (range 86.3–187.1 ms), over the example's samples on the machine above. Building state no longer allocates tokens; the first version measured 7.91 ms and 162.7 ms. The timings exclude Git reads and text shaping. Diffs over 2,000 lines are indexed on a worker and render plain until the index is accepted. Each visible row then tokenizes one line, which is bounded by the 4 KiB per-line limit.

### Find and filter preparation, December 18, 2026

The same example measures find on a worker and list filtering on the UI thread. These are single-machine medians with the ranges in brackets.

| Input | Median |
| --- | ---: |
| Find, 10,000 Rust lines, no match | 0.68 ms (0.64–0.75) |
| Find, 200,000 Rust lines, no match | 41.8 ms (23.1–62.1) |
| Find, 200,000 lines with a match on every line, stops at 10,000 | 1.53 ms (0.36–1.90) |
| Find, 10,000 short hunks, 10,000 matches | 0.35 ms (0.10–0.63) |
| Path filter over 10,000 paths | 1.04 ms (0.68–1.38) |

A filter keystroke recomputes the shown indices once, well inside one 60 Hz frame for 10,000 files. History filters scan at most the 200 loaded commits. Find never runs on the UI thread. Each visible row looks up its matches by binary search.

### Windows release smoke after the history changes

The release executable measured 14,342,656 bytes. The isolated Windows fixture produced the following single-run samples on December 17, 2026.

| Untracked files | Timer | Workspace callback | Repository callback | Sampled working set | CPU sample |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 500 | 5 s | 403 ms | 445 ms | 77.3 MiB | 0.0 ms over 1,016 ms |
| 10,000 | 10 s | 1,351 ms | 1,439 ms | 78.2 MiB | 0.0 ms over 1,010 ms |

The larger fixture exceeded the 500 ms startup target. These are individual runs with uncontrolled cache warmth. The disposable checkout has no commits, so the launch check does not exercise populated graph painting. Use the separate GPUI History interaction tests for viewport regressions and desktop profiling for sustained scrolling.

## History and Git command overhead

During one history scan, reuse successful object peeling for direct refs sharing an object ID. Resolve symbolic refs separately. Discard the lookup table after each scan so refreshes observe moved refs. Compare repositories with many shared tips and many unique tips separately, since unique tips still require object reads.

Clone, fetch, pull and push share a runner. Pipe completion wakes the waiter when the last worker finishes. Keep the two-second inherited-pipe deadline and cancellation checks. The runner retains the last 64 KiB per stream in a ring buffer and formats stderr only on failure.

An optimized Windows microbenchmark fed 16,384 chunks of 4 KiB into each buffer, using a black box on each input and resulting buffer. After one warm-up, five runs had median insertion times of 71.7 ms for the previous shifting buffer and 3.1 ms for the ring buffer. This synthetic 64 MiB stream isolates buffer maintenance. Typical Git progress output is much smaller. Measure end-to-end operations separately with matched remote, object and checkout states.
