# tiny-git-graph (tgg)

A lightweight, keyboard-driven desktop Git client written in Rust.
It shows a commit graph similar to the VS Code "Git Graph" extension and focuses on
switching repositories and branches, plus fetch / pull.

Git operations are delegated to the `git` command, so authentication uses your existing git configuration.

## Status

M4 (remote operations): commit graph (lanes, merges, ref labels), fuzzy repository and branch switchers, fetch and fast-forward pull.
Commits are loaded 500 at a time and the next page is fetched while scrolling.

## Build and run

Requires Rust (stable) and `git` on PATH.

```
cargo build --release
./target/release/tgg [path-to-repository]
```

- The path may be anywhere inside a repository; the nearest ancestor containing `.git` is used.
- Without an argument the last opened repository is restored; if there is none, the repository picker opens.
- Keys: `j` / `k` / `Down` / `Up` move the selection, `PageUp` / `PageDown` page, `Home` / `End` jump,
  `y` copies the selected commit hash, `r` or `Ctrl+R` reloads the history (e.g. after another tool switched branches). Clicking a row also selects it.
- `f` fetches (`git fetch --all --prune`), `p` pulls the current branch (`git pull --ff-only`: nothing is merged or rebased;
  if history has diverged git refuses and the message is shown; a branch without an upstream, e.g. not pushed yet, is not pulled and tgg says so). The graph reloads afterwards.
  If credentials are needed, authenticate once in a terminal; tgg never prompts or stores passwords.
- `Ctrl+P` opens the repository picker, `Ctrl+B` the branch picker (local and remote branches).
  Type to filter, `Up` / `Down` to move, `Enter` to choose, `Esc` to close. `Ctrl+R` in the repository picker rescans.
- Choosing a remote branch without a local counterpart creates a tracking branch. If git refuses the switch
  (e.g. conflicting local changes), its message is shown; `Esc` dismisses it. tgg never stashes.
- The window must have focus to receive keys.
- `TGG_TIMING=1` prints the time until the first frame to stderr.
- A system Japanese font is loaded automatically (Ubuntu: Noto Sans CJK, Takao, ...).

## Configuration

`config.toml` (Linux: `~/.config/tgg/`) is optional:

```toml
roots = ["~/src", "D:/work"]   # scanned for repositories (default: ["~/CCROOT"])
repos = ["~/dotfiles"]         # registered directly
scan_depth = 3                 # folder levels below each root
```

The repository list is cached (`~/.cache/tgg/repos.toml`) and only rescanned with `Ctrl+R`;
recent repositories are kept in `~/.local/share/tgg/state.toml`.
Set `TGG_HOME=<dir>` to keep all three files in one folder (handy for trying tgg without touching real settings).

## Tests

```
cargo test
```
