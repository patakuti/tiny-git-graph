# tgg usage guide

[Back to the README](../README.md)

The window must have focus to receive keys. Clicking a row also selects it. Press `?` (or `F1`) for the key list.

## Starting

```
tgg [path-to-repository]
```

- The path may be anywhere inside a repository; the nearest ancestor containing `.git` is used.
- Without an argument the last opened repository is restored; if there is none, the repository picker opens.
- To build from a clone: `cargo build --release`, which produces `target/release/tgg` (`tgg.exe` on Windows).

## Switching repositories and branches

`Ctrl+P` opens the repository picker, `Ctrl+B` the branch picker.

- The cursor starts in the list: `j` / `k` (or `Up` / `Down`) move, `/` or `Tab` go to the search box.
- In the search box, type to filter; `Tab` goes back to the list.
- `Enter` chooses and `Esc` closes from either place.

Branches:

- Local and remote branches are listed. A remote branch that is the upstream of a local one is left out, since both switch to the local branch.
- Branches containing the commit selected in the graph come first, marked with a bullet.
- Choosing a remote branch without a local counterpart creates a tracking branch.
- If git refuses the switch (e.g. conflicting local changes), its message is shown; `Esc` dismisses it. tgg never stashes.

Repositories:

- Only the folders in `roots` and the entries in `repos` are listed (see [Configuration](#configuration)). Nothing is listed until you set them.
- The list is cached. It is rescanned with `Ctrl+R` in the picker, and at startup while it is empty.

## Diff

`d` opens the diff of the selected commit under the graph; `d` or `Esc` closes it. Nothing is loaded while it is closed.

- It shows the commit message, the changed files (status, `+added -deleted`, renames as `old -> new`) and the patch of the selected file.
- A merge commit is compared with its first parent.
- `Tab` / `Shift+Tab` move the focus between graph, files and patch. The focused area is outlined and the movement keys act on it:
  in the graph they change the commit, in the file list the file, in the patch the cursor line.
- The graph shrinks to about 5 rows; drag the border to change the height.
- Binary files show "Binary file", patches are cut at 5000 lines, and long lines are cut at the window edge.

## Search

`/` searches the focused area:

- graph: subject, author, hash, branch and tag names (only the commits loaded so far; the bar says how many)
- file list: paths
- patch: lines

While searching:

- Nothing is filtered: matches are highlighted and the cursor jumps to the first one as you type.
- `Enter` keeps the search, then `n` / `N` jump to the next / previous match.
- `Esc` cancels while typing (back to where you started) and clears a kept search.
- Lower-case words ignore case; a word with a capital letter does not.
- Each area has its own search.

## Copying

- `y` copies the selected commit hash.
- `Shift+Y` copies the name of a local or remote (`origin/x`) branch on the commit. With several, a list asks which one.
  Tags are not included.

## Fetch, pull and push

| Key | Runs | Notes |
|---|---|---|
| `f` | `git fetch --all --prune` | |
| `p` | `git pull --ff-only` | Nothing is merged or rebased. If history has diverged, git's message is shown. A branch without an upstream is not pulled. |
| `Shift+P` | `git push` | Never forced. If the remote has moved on, pull, then push again. |

- The graph reloads afterwards.
- A branch without an upstream is pushed with `git push -u` after you confirm with `Enter`. The remote is `origin`, or the only remote.
- Nothing to send, a detached HEAD or no usable remote is only reported in the status bar.
- `Ctrl+C` cancels a running operation and stops git and the ssh it started. There is no automatic timeout. Not available on Windows yet.

Authentication uses your existing git and ssh settings, which are not overridden. tgg never prompts for or stores passwords:

- If credentials are needed, authenticate once in a terminal.
- For ssh, load a protected key with `ssh-add`, or connect once in a terminal to accept an unknown host key.
- On Linux git runs without a controlling terminal, even when tgg is started from a shell. So `Ctrl+C` in that shell does not stop a running git command.

## Branch and working tree state

`s` shows a read-only overlay; `s` or `Esc` closes it.

- Branch (or `detached HEAD`) and its upstream (`none`, or `gone: ...` if deleted on the remote)
- Commits `ahead` / `behind` the upstream, or `up to date`
- Working tree: `clean`, or the number of changed, untracked and conflicting files

It is read when you press `s`, without locking the index, so it does not get in the way of git commands run elsewhere.

## Reloading

tgg does not watch files or refresh periodically. Press `r` or `Ctrl+R` after changes made elsewhere.

## Configuration

`config.toml` is optional (see [Files](#files) for its location).

```toml
roots = ["~/src", "D:/work"]   # scanned for repositories (default: none)
repos = ["~/dotfiles"]         # registered directly
scan_depth = 3                 # folder levels below each root
page_size = 500                # commits loaded per git log call (50-5000)
font_size = 14.0               # base text size in points (8-40)
theme = "dark"                 # "dark" or "light"
font_path = ""                 # font file for Japanese text; empty = look in the usual system places
max_graph_lanes = 16           # lanes beyond this are drawn on the last lane (1-64)
```

- On Windows write paths with forward slashes or in single quotes (`roots = ['C:\work']`); in a double-quoted TOML string `\` starts an escape.
- Out-of-range numbers are clamped.

## Files

| File | Linux | Windows |
|---|---|---|
| `config.toml` (settings, optional) | `~/.config/tgg/` | `%APPDATA%\tgg\config\` |
| `state.toml` (recent repositories) | `~/.local/share/tgg/` | `%LOCALAPPDATA%\tgg\data\` |
| `repos.toml` (repository list cache) | `~/.cache/tgg/` | `%LOCALAPPDATA%\tgg\cache\` |
| `error.log`, `fonts-debug.log` | next to `state.toml` | next to `state.toml` |

Set `TGG_HOME=<dir>` to keep `config.toml`, `state.toml` and `repos.toml` in one folder (handy for trying tgg without touching real settings).

## Troubleshooting

- If the window cannot be created (for example no usable OpenGL) or the program panics, the message is appended to `error.log`;
  the Windows build has no console to show it.
- In a VirtualBox guest, `egui_glow requires opengl 2.0+` means 3D acceleration is off: enable it in the VM settings and install the Guest Additions.
- A system Japanese font is loaded automatically (Ubuntu: Noto Sans CJK, Takao, ...).
- `TGG_DEBUG_FONTS=1` writes `fonts-debug.log` with the font in use and glyph positions, for font alignment problems.
- `TGG_TIMING=1` prints the time until the first frame to stderr.
