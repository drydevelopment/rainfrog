---
name: slice
about: one PR-sized child of an epic
title: ''
labels: 'type:slice'
assignees: ''

---

## Parent

Epic issue: #

## Goal

What this PR will change. One slice, same grain as the 0.4.7-dry.2 PRs.

## Plan

Locked decisions this slice must follow (link the plan heading):

- `docs/plans/…`

## Out of this PR

-

## Quality bar

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- `cargo test --workspace --all-features` (filter with `cargo test vim:: --all-features` only when the slice is Vim-only)
- CHANGELOG `[Unreleased]` if the change is user-facing
- Do not steal `q` abort, Tab / Shift+Tab focus, F5 / Ctrl+Enter execute, F8 format
- PR against `drydevelopment/rainfrog`; stacked work uses `--base` of the parent branch, not `main`
- Disclose AI/LLM use in the PR body

## AI disclosure

If an LLM drafted this issue, say which tool and that you reviewed the slice boundaries.
