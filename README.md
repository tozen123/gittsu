<p align="center"><img src=".github/assets/gittsu-icon.png" width="96" alt="gittsu logo"></p>

<h1 align="center">gittsu</h1>

<p align="center"><b>A fast, lightweight alternative to GitHub Desktop.</b><br>
GPU-rendered with GPUI, written in Rust, one small executable.</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.5.0-3bb4db" alt="Version 0.5.0">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-3bb4db" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/Rust-2024-3bb4db" alt="Rust 2024">
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-3bb4db" alt="MIT OR Apache-2.0">
</p>

<table align="center">
  <tr>
    <td align="center" width="33%"><h3>14.69 MiB</h3>Windows release executable</td>
    <td align="center" width="33%"><h3>453 ms</h3>median time to load repository data<br><sub>500 untracked files</sub></td>
    <td align="center" width="33%"><h3>71–74 MiB</h3>sampled working set<br><sub>500 and 10,000 untracked files</sub></td>
  </tr>
</table>

<p align="center">
  <a href="https://github.com/tozen123/gittsu/releases/download/0.1.0/gittsu.exe"><strong>Download gittsu v0.1.0 for Windows (x64)</strong></a>
</p>

## Why gittsu

Fast, Lightweight, alternative for GitHub Desktop

## Screenshots

### gittsu Commit history UI

![gittsu showing the commit graph, changed files and a unified diff for the selected commit](.github/assets/history.png)

### Memory usage

![Windows Task Manager showing 46.3 MB for gittsu and 245.3 MB for GitHub Desktop](.github/assets/task-manager.png)

*With the same repository open in both apps, Windows Task Manager showed 46.3 MB for gittsu and 245.3 MB for GitHub Desktop. In this snapshot, gittsu used **81.1% less memory**. Memory usage varies with activity.*

## Future Release

Linux and macOS releases are coming soon, once the core functionality is working and tested on Windows.

## Known Limitations

- **Platform.** Gittsu currently supports Windows 10 and 11. Without Git 2.30 or newer, you can browse repositories in read-only mode.
- **History.** The app shows up to 200 commits reachable from `HEAD`. Merge previews compare the merge commit with its first parent.
- **Diff previews.** Each commit lists all changed files, but previews cover at most 50 files, 8 MiB and 200,000 lines in total. Each side of a file diff is limited to 1 MiB.
- **Staging.** You can stage individual hunks in modified text files. Stage new, deleted and renamed files as whole files.
- **Sync.** Pull supports fast-forward updates only. If branches diverge, use Git outside the app to merge or rebase and resolve conflicts.
- **Repository management.** Use Git outside the app to manage stashes or delete branches.

## Privacy

gittsu does not collect, store, or transmit telemetry or analytics. Local preferences and recent repository paths stay on your machine under your OS application data directory. Git network access occurs only when you explicitly clone, fetch, pull, or push. gittsu contacts GitHub only after you sign in, and only for repositories whose remote is on github.com.

## Documentation

[Browse the documentation](docs/)

## Acknowledgements

gittsu is built with [GPUI](https://gpui.rs) (from [Zed](https://github.com/zed-industries/zed)), [gitoxide (`gix`)](https://github.com/GitoxideLabs/gitoxide), and icons from [Lucide](https://lucide.dev) (ISC).

## License

Dual-licensed under [MIT OR Apache-2.0](Cargo.toml).
