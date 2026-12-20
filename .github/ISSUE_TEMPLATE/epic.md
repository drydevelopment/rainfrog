---
name: epic
about: a theme or DataGrip feature; links a design doc
title: ''
labels: 'type:epic'
assignees: ''

---

## Goal

What this epic is for, in one or two sentences. DataGrip-in-the-terminal wins when DataGrip, Neovim, and upstream disagree.

## Plan

Path under `docs/plans/` (create the file in the first slice if it does not exist yet):

- `docs/plans/…`

## Non-goals

-

## Children

PR-sized slices (file as `slice` issues, parent this epic):

- [ ] 

## Quality bar

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- `cargo test --workspace --all-features`
- CHANGELOG `[Unreleased]` in the same PR as the user-facing change
- Do not steal `q` abort, Tab / Shift+Tab focus, F5 / Ctrl+Enter execute, F8 format
- Stay mergeable with `upstream/main`

## AI disclosure

If an LLM drafted this issue, say which tool and that you reviewed the goal and non-goals.
