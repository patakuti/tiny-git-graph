# tiny-git-graph (tgg)

A lightweight, keyboard-driven desktop Git client written in Rust.
It shows a commit graph similar to the VS Code "Git Graph" extension and focuses on
switching repositories and branches, plus fetch / pull.

Git operations are delegated to the `git` command, so authentication uses your existing git configuration.

## Status

M1 (skeleton): opens one repository and lists its commits (no graph lines yet).
Commits are loaded 500 at a time and the next page is fetched while scrolling.

## Build and run

Requires Rust (stable) and `git` on PATH.

```
cargo build --release
./target/release/tgg [path-to-repository]
```

- The path may be anywhere inside a repository; the nearest ancestor containing `.git` is used.
- `r` reloads the history.
- `TGG_TIMING=1` prints the time until the first frame to stderr.
- A system Japanese font is loaded automatically (Ubuntu: Noto Sans CJK, Takao, ...).

## Tests

```
cargo test
```
