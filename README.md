# tiny-git-graph (tgg)

**A small Git GUI to keep next to your coding agent.**

Let the agent write and commit. Use tgg to see what it did, switch repositories and branches, and sync.
Keyboard-driven, written in Rust, with a commit graph inspired by the VS Code "Git Graph" extension.

![Commit graph with branch and tag labels](docs/images/graph-dark.png)

## Why

I use Claude Code every day, and leaving commits to it is the easiest and most reliable way for me.
The Git work left for my own hands is small, so I wanted a light tool that does just that.

## Highlights

- **See what happened.** Commit graph, diffs (`d`), search (`/`), branch and working tree state (`s`).
- **Move fast.** Fuzzy switchers for repositories (`Ctrl+P`) and branches (`Ctrl+B`).
- **Sync safely.** Fetch, fast-forward-only pull, and push that is never forced.
- **Stay light.** One binary under 10 MB. Few git commands, little directory scanning, no file watching.

No staging, committing, stashing, merging or rebasing: that is left to your agent (or your terminal).

## Screenshots

| Diff (`d`) | Repository switcher (`Ctrl+P`) | Light theme |
|---|---|---|
| ![Diff view](docs/images/diff-dark.png) | ![Repository picker](docs/images/picker-dark.png) | ![Light theme](docs/images/graph-light.png) |

## Install

Needs `git` on PATH. Runs on Linux (verified on Ubuntu) and Windows; macOS is not supported (untested).

Download the archive for your OS from the [latest release](https://github.com/patakuti/tiny-git-graph/releases/latest) and unpack it:

- **Linux** (Ubuntu 22.04 or newer): `tar xzf tgg-*-linux.tar.gz`, then run `tgg`.
- **Windows**: unzip `tgg-*-windows.zip`, then run `tgg.exe`. The executable is not signed, so Windows SmartScreen may warn:
  choose "More info", then "Run anyway".

Or build from source with Rust 1.95 or newer:

```
cargo install --locked --git https://github.com/patakuti/tiny-git-graph
```

## Get started

1. Tell tgg where your repositories are, in [`config.toml`](docs/usage.md#configuration): `roots = ["~/src"]`
2. Run `tgg` (or `tgg path/to/repository`).

## Keys

| Key | Action |
|---|---|
| `Ctrl+P` / `Ctrl+B` | Switch repository / branch |
| `j` / `k`, arrows | Move the selection |
| `Space` / `b` | Page down / up |
| `g` / `G` | First / last loaded commit |
| `d`, then `Tab` | Show the diff, move between graph, files and patch |
| `/`, then `n` / `N` | Search, next / previous match |
| `y` / `Shift+Y` | Copy the commit hash / branch name |
| `f` / `p` / `Shift+P` | Fetch / pull / push |
| `Ctrl+C` | Cancel fetch / pull / push (Linux only) |
| `s` | Branch and working tree state |
| `r` | Reload |
| `?` | Show the key list |
| `Esc` | Close |

## Limitations

- No diff of uncommitted changes.
- No Japanese (IME) input in the search boxes.
- Fetch / pull / push cannot be cancelled on Windows yet.
- Key bindings are not configurable yet.

## More

- [Usage guide](docs/usage.md): behavior of each feature, configuration, troubleshooting
- Development: `cargo test`, `cargo build --release`

## License

[MIT](LICENSE)

Dependencies keep their own licenses. Among them, [nucleo-matcher](https://crates.io/crates/nucleo-matcher) is under
MPL-2.0, and the default fonts embedded through [epaint_default_fonts](https://crates.io/crates/epaint_default_fonts)
include fonts under the SIL Open Font License 1.1 and the Ubuntu Font Licence 1.0.
The release archives include all notices in `THIRD-PARTY-LICENSES.txt`.
