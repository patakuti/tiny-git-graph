# tiny-git-graph (tgg)

A lightweight, keyboard-driven desktop Git client written in Rust.
It shows a commit graph similar to the VS Code "Git Graph" extension and focuses on
switching repositories and branches, plus fetch / pull / push.

Git operations are delegated to the `git` command, so authentication uses your existing git configuration.

## Status

Commit graph (lanes, merges, ref labels), diff of the selected commit, fuzzy repository and branch switchers,
fetch, fast-forward pull and push, branch / working tree state (`s`), dark / light theme. Verified on Ubuntu and Windows.
Commits are loaded 500 at a time and the next page is fetched while scrolling.

## Build and run

Requires Rust (stable) and `git` on PATH.

```
cargo build --release
./target/release/tgg [path-to-repository]
```

- The path may be anywhere inside a repository; the nearest ancestor containing `.git` is used.
- Without an argument the last opened repository is restored; if there is none, the repository picker opens.
- Keys: `j` / `k` / `Down` / `Up` move the selection, `PageUp` / `PageDown` or `Space` / `b` (`Shift+Space` back) page, `Home` / `End` or `g` / `G` jump to the first / last loaded commit (the same keys work in the picker list),
  `y` copies the selected commit hash, `Shift+Y` the name of the branch on it (local and remote branches, shown as `origin/x` for remote ones; with several a small list asks which, `Enter` copies, `Esc` cancels; tags are not included; "No branch on this commit" when there is none), `r` or `Ctrl+R` reloads the history (e.g. after another tool switched branches). Clicking a row also selects it.
- `d` opens the diff of the selected commit under the graph (`d` or `Esc` closes it). The graph shrinks to about 5 rows (drag the border to change
  the height). The diff shows the commit message, the changed files (status, `+added -deleted`, renames as `old -> new`) and the patch of the
  selected file; for a merge commit the diff is against its first parent. Nothing is loaded while it is closed.
  `Tab` / `Shift+Tab` move the focus graph -> files -> patch (and back); the focused area is outlined and the movement keys act on it:
  in the graph `j` / `k` change the commit (the diff follows), in the file list they choose the file, in the patch they move the cursor line;
  `g` / `G` jump to the first / last row and `Space` / `b` (or `PageDown` / `PageUp`) move by a page in each.
  Binary files show "Binary file", patches are cut at 5000 lines, long lines are cut at the window edge.
- `/` searches the focused area: the commit subject / author / hash / branch and tag names in the graph (only the commits loaded so far, the bar says how many),
  the file paths in the file list, the lines of the patch. Matches are highlighted and the cursor moves to the first match as you type
  (nothing is filtered, so the graph keeps its lines). `Enter` keeps the search and `n` / `N` jump to the next / previous match; `Esc` cancels while typing
  (back to where you started) and clears a kept search. Lower-case words ignore case, a word with a capital letter does not. Each area has its own search.
- `f` fetches (`git fetch --all --prune`), `p` pulls the current branch (`git pull --ff-only`: nothing is merged or rebased;
  if history has diverged git refuses and the message is shown; a branch without an upstream, e.g. not pushed yet, is not pulled and tgg says so). The graph reloads afterwards.
  `Shift+P` pushes the current branch (`git push`). If it has no upstream, tgg asks first ("Push 'x' to 'origin' and set it as upstream?";
  `Enter` pushes with `git push -u`, `Esc` does nothing); the remote is `origin`, or the only remote. Nothing to send, a detached HEAD, or no usable remote
  is only reported in the status bar. tgg never forces: if the remote has moved on, git's rejection is shown (pull, then push again).
  `Ctrl+C` cancels a running fetch / pull / push (e.g. when the network went silent): git and the ssh it started are stopped, the status bar says
  "Fetch cancelled" and the graph reloads. There is no automatic timeout. Not available on Windows yet.
  If credentials are needed, authenticate once in a terminal; tgg never prompts or stores passwords.
  This includes ssh: on Linux git runs without a controlling terminal, so even when tgg is started from a shell,
  a key passphrase or an unknown host key is reported as an error instead of waiting for input there
  (load the key with `ssh-add`, or connect once in a terminal to accept the host key; the error message says so). Your git and ssh settings are
  not overridden. As a consequence `Ctrl+C` in that shell does not stop a git command that is still running.
- `s` shows the state of the current branch and working tree in a small overlay (read-only; `s` or `Esc` closes it, other keys are ignored meanwhile):
  the branch (or `detached HEAD`), its upstream (`none` / `gone: ...` when there is none or it was deleted on the remote),
  how far it is `ahead` / `behind` the upstream (`up to date` when both are 0), and the working tree (`clean`, or the number of changed tracked files,
  untracked files and conflicts, in a warning color). It is read when you press `s`, so it is never older than that, even after commits made in a terminal.
  It does not lock the index (`--no-optional-locks`), so it does not get in the way of git commands you run elsewhere. Nothing is read until you ask.
- `?` (or `F1`) shows the key list.
- `Ctrl+P` opens the repository picker, `Ctrl+B` the branch picker (local and remote branches; a remote branch that is the upstream of a local one is not listed, since both switch to the local branch).
  The cursor starts in the list: `j` / `k` (or `Up` / `Down`) move, `/` or `Tab` go to the search box.
  In the search box type to filter, `Tab` goes back to the list. `Enter` chooses and `Esc` closes from either place.
  `Ctrl+R` in the repository picker rescans. In the branch picker, branches that contain the commit selected in the
  graph are listed first, marked with a bullet.
- Choosing a remote branch without a local counterpart creates a tracking branch. If git refuses the switch
  (e.g. conflicting local changes), its message is shown; `Esc` dismisses it. tgg never stashes.
- Limitation: Japanese (IME) input does not work in the search boxes (`/` and the pickers). On Windows keys arrive before the conversion is
  confirmed; on Linux the input method cannot be switched on.
- The window must have focus to receive keys.
- `TGG_TIMING=1` prints the time until the first frame to stderr.
- If the window cannot be created (for example no usable OpenGL) or the program panics, the message is appended to `error.log` next to `state.toml`; the Windows build has no console to show it. In a VirtualBox guest, `egui_glow requires opengl 2.0+` means 3D acceleration is off: enable it in the VM settings and install the Guest Additions.
- `TGG_DEBUG_FONTS=1` writes `fonts-debug.log` (next to `state.toml`) with the font in use, the measured baseline gap between Latin and Japanese glyphs (corrected automatically at startup) and where egui placed each glyph. For font alignment problems, mainly on Windows where there is no console.
- A system Japanese font is loaded automatically (Ubuntu: Noto Sans CJK, Takao, ...).

## Configuration

`config.toml` (see [Files](#files) for its location) is optional:

```toml
roots = ["~/src", "D:/work"]   # scanned for repositories (default: ["~/CCROOT"])
repos = ["~/dotfiles"]         # registered directly
scan_depth = 3                 # folder levels below each root
page_size = 500                # commits loaded per git log call (50-5000)
font_size = 14.0               # base text size in points (8-40)
theme = "dark"                 # "dark" or "light"
font_path = ""                 # font file for Japanese text; empty = look in the usual system places
max_graph_lanes = 16           # lanes beyond this are drawn on the last lane (1-64)
```

On Windows write paths with forward slashes or in single quotes (`roots = ['C:\work']`); in a double-quoted TOML string `\` starts an escape.

Out-of-range numbers are clamped. Key bindings are not configurable yet.

## Files

| File | Linux | Windows |
|---|---|---|
| `config.toml` (settings, optional) | `~/.config/tgg/` | `%APPDATA%\tgg\config\` |
| `state.toml` (recent repositories) | `~/.local/share/tgg/` | `%LOCALAPPDATA%\tgg\data\` |
| `repos.toml` (repository list cache) | `~/.cache/tgg/` | `%LOCALAPPDATA%\tgg\cache\` |
| `error.log`, `fonts-debug.log` | next to `state.toml` | next to `state.toml` |

The repository list is only rescanned with `Ctrl+R` in the repository picker.
Set `TGG_HOME=<dir>` to keep `config.toml`, `state.toml` and `repos.toml` in one folder (handy for trying tgg without touching real settings).

## Release build

```
cargo build --release     # target/release/tgg (tgg.exe on Windows), a single executable
```

On Ubuntu the release binary is about 9.6 MB and the window appears within about 60 ms of launch
(measured under Xvfb including loading a 19 MB CJK font).

## Tests

```
cargo test
```
