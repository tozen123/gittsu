<p align="center"><img src=".github/assets/gittsu-icon.png" width="96" alt="gittsu logo"></p>

<h1 align="center">gittsu</h1>

<p align="center"><b>A fast, lightweight alternative to GitHub Desktop.</b><br>
GPU-rendered with GPUI, written in Rust, one small executable.</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.4.2-3bb4db" alt="Version 0.4.2">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-3bb4db" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/Rust-2024-3bb4db" alt="Rust 2024">
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-3bb4db" alt="MIT OR Apache-2.0">
</p>

<table align="center">
  <tr>
    <td align="center" width="33%"><h3>13.5 MiB</h3>single native Windows exe</td>
    <td align="center" width="33%"><h3>248 ms</h3>first workspace frame<br><sub>measured on 500-file repo</sub></td>
    <td align="center" width="33%"><h3>~76 MiB</h3>working set at idle<br><sub>500–10,000 untracked files</sub></td>
  </tr>
</table>

## Why gittsu

Fast, Lightweight, alternative for GitHub Desktop

## Live local changes

Open a repository and keep editing in your usual tools. The active checkout updates automatically after saves, file moves, external staging, commits and branch changes. Rapid saves share a refresh. Commit drafts and existing selections are preserved where possible. The first edit in a clean checkout opens its diff.

The watcher runs locally, including in read-only mode. Remote changes appear after a fetch. On a network share or a mount that drops notifications, switch back to the window or use `Ctrl+R` to reconcile. See [how live refresh works](docs/GIT_BACKEND.md#live-local-changes).

## Known Limitations

- History shows up to 200 recent commits; inline commit previews cover up to 50 files (capped at 8 MiB / 200,000 lines aggregate, 1 MiB per single file side).
- Hunk staging works on modified files; new, deleted, and renamed files are staged whole.
- Merge/rebase conflict resolution, stash, branch deletion, and GitHub API integration are not implemented yet.
- No syntax highlighting engine is included in the unified diff viewer yet.

## Privacy

gittsu does not collect, store, or transmit telemetry or analytics. Local preferences and recent repository paths stay on your machine under your OS application data directory, and network access occurs only when you explicitly clone, fetch, pull, or push.

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Coding Standards](docs/CODING_STANDARDS.md)
- [Testing Strategy](docs/TESTING_STRATEGY.md)
- [UX Principles](docs/UX_PRINCIPLES.md)
- [Design System](docs/DESIGN_SYSTEM.md)
- [Performance](docs/PERFORMANCE.md)
- [Git Backend](docs/GIT_BACKEND.md)
- [Contributing](CONTRIBUTING.md)
- [AI Engineering Rules](AGENTS.md)

## Acknowledgements

gittsu is built with [GPUI](https://gpui.rs) (from [Zed](https://github.com/zed-industries/zed)), [gitoxide (`gix`)](https://github.com/GitoxideLabs/gitoxide), and icons from [Lucide](https://lucide.dev) (ISC).

## License

Dual-licensed under [MIT OR Apache-2.0](Cargo.toml).
