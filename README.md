# tiny-git-graph (tgg)

A lightweight, keyboard-driven desktop Git client written in Rust.
It shows a commit graph similar to the VS Code "Git Graph" extension and focuses on
switching repositories and branches, plus fetch / pull.

Status: design phase (no implementation yet).

- Binary name: `tgg`
- GUI: eframe / egui
- Git operations are delegated to the `git` command, so authentication uses your existing git configuration.
