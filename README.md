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

## Why gittsu

Fast, Lightweight, alternative for GitHub Desktop

## Future Release

Linux and macOS releases are coming soon, once the core functionality is working and tested on Windows.

## GitHub

gittsu signs in to GitHub with the OAuth device flow, so it needs the client ID of a GitHub OAuth App with device flow enabled. Set `GITTSU_GITHUB_CLIENT_ID` when building, or in the environment when starting gittsu. Without it the GitHub controls stay hidden.

After `Sign in to GitHub…` in the application menu, the toolbar shows the open pull request for your branch and its check state. The clone dialog lists your repositories. The branch menu offers `Open on GitHub` and `Create Pull Request`, which also work while signed out. gittsu requests the `repo` scope, which private pull requests and checks require. GitHub grants that scope write access, but gittsu only reads. The token is stored in Windows Credential Manager.

## Known Limitations

- History shows up to 200 recent commits; inline commit previews cover up to 50 files (capped at 8 MiB / 200,000 lines aggregate, 1 MiB per single file side).
- Hunk staging works on modified files; new, deleted, and renamed files are staged whole.
- Merge/rebase conflict resolution, stash and branch deletion are not implemented yet.
- Pull requests are found in the repository the branch pushes to. A pull request from a fork into another repository is not shown yet.

## Privacy

gittsu does not collect, store, or transmit telemetry or analytics. Local preferences and recent repository paths stay on your machine under your OS application data directory. Git network access occurs only when you explicitly clone, fetch, pull, or push. gittsu contacts GitHub only after you sign in, and only for repositories whose remote is on github.com.

## Documentation

[Browse the documentation](docs/)

## Acknowledgements

gittsu is built with [GPUI](https://gpui.rs) (from [Zed](https://github.com/zed-industries/zed)), [gitoxide (`gix`)](https://github.com/GitoxideLabs/gitoxide), and icons from [Lucide](https://lucide.dev) (ISC).

## License

Dual-licensed under [MIT OR Apache-2.0](Cargo.toml).
