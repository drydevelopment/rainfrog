---
name: fork-pr
description: >
  Open or review a drydevelopment/rainfrog pull request using AGENTS.md
  and CONTRIBUTING.md. Use when the user runs /fork-pr, asks to commit,
  push, or open a fork PR, or wants a stacked rainfrog PR reviewed.
argument-hint: "[base-branch]"
---

# Rainfrog fork PR

Read `AGENTS.md` and `CONTRIBUTING.md` and follow them. Do not restate remotes, sacred keys, or the quality-bar commands here.

## Steps

1. `git status`, `git diff`, `git log --oneline -12`, and `git rev-parse --abbrev-ref --symbolic-full-name @{u}` so stacked `--base` is obvious.
2. User-facing TUI/README/config changes go under CHANGELOG `## [Unreleased]` in the same PR. Skip Unreleased for contributor-only work (skills, Actions, templates).
3. Run the quality bar in `AGENTS.md` (`make ci`, or the three cargo commands). This crate is a binary; `cargo test --lib` fails.
4. Commit / push / `gh pr create` **only when asked**.
5. When opening a PR:

```sh
gh pr create --repo drydevelopment/rainfrog --base <parent-branch-or-main>
```

Stacked work uses `--base` of the parent branch, not `main`. Body: `## Summary` (stack/issue links; `part of #N` unless the epic is fully done), `## Test plan` (checkboxes; sacred keys unchanged), `## AI disclosure` (tool, what it drafted, that a human reviewed). See existing fork PRs.

6. Spawn `fork-pr-reviewer` (`.grok/agents/fork-pr-reviewer.md`). If `pr-review-toolkit` is installed, use its aspects (comments, tests, silent failures, types, code, simplify) on top of that agent — do not invent a second rubric.
7. Do not `gh pr merge` unless asked. Merge commits bottom-up while a stack is open; never squash a parent. Always `--repo drydevelopment/rainfrog`.
