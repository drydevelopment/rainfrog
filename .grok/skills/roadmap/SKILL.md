---
name: roadmap
description: >
  Recommend the next drydevelopment/rainfrog fork epic from GitHub Project 1.
  Use when the user runs /roadmap, asks what to work on next on this fork,
  which epic is next, or how to walk the Rainfrog fork roadmap board.
argument-hint: "[issue-or-theme]"
---

# Rainfrog fork roadmap

Canonical board: GitHub user Project 1 (`--owner drydevelopment`). Issues live on `--repo drydevelopment/rainfrog`. `gh` defaults to upstream; always pass that `--repo`. Rules live in `AGENTS.md` — read it; do not copy it.

North star (locked in `docs/plans/grok-agents.md`): DataGrip-in-the-TUI. Neovim/lazyvim is SQL muscle memory, not the product.

## Steps

1. Read `AGENTS.md`.
2. `gh issue list --repo drydevelopment/rainfrog --limit 100 --state open`
3. `gh project item-list 1 --owner drydevelopment --limit 100 --format json` (JSON already includes Status, Cut, Theme, and Plan path. Do not pass `--field` with `--format json`.)
4. Spawn the project agent `roadmap` (`.grok/agents/roadmap.md`). If spawn is unavailable, rank in this session using that agent's rules.
5. Recommend in this order: **In progress**, then **Next cut**, then **Backlog**. Skip **Done** and **Parked/rewrite**. Prefer an item that already has a Plan path when ranking inside a column.
6. Show 1–3 options: issue number, title, Status, Theme, Cut, Plan path. Do not start `/fork-issue` or implement until the user confirms one.
7. Move Project fields only when asked:

```sh
gh project item-edit 1 --owner drydevelopment --url <issue-or-pr-url> --field Status --value "<Backlog|Next cut|In progress|Review|Done|Parked/rewrite>"
```

8. Never `gh issue create`. Never GitHub MCP; `gh` is enough.

After they pick, offer `/fork-issue` on that epic.
