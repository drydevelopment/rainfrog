# Grok agents, skills, and GitHub Actions

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.5 via #30–#31 (templates from #25) |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-20 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#23](https://github.com/drydevelopment/rainfrog/issues/23) |
| **Crate** | `rainfrog` 0.4.7-dry.4 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.5](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.5) (contributor tooling; no TUI CHANGELOG bullets). |

---

## Decisions (locked 2026-12-20)

| Topic | Decision |
| --- | --- |
| Loop | `/roadmap` → `/fork-issue` → `/fork-pr` → `/fork-cut`. That is how this fork walks Project 1. |
| Skills vs agents | Skills are the user-facing procedures. Agents are spawnable specialists. Skills spawn agents; agents do not replace [AGENTS.md](../../AGENTS.md). |
| Source of truth | Remotes, sacred keys, quality bar: [AGENTS.md](../../AGENTS.md). AI disclosure and pre-PR commands: [CONTRIBUTING.md](../../CONTRIBUTING.md). Cuts: [docs/fork-releases.md](../fork-releases.md). Plan shape: this directory (match this file / [result-set-tabs.md](result-set-tabs.md)). Skills point; they do not copy. |
| `gh`, not MCP | Always `--repo drydevelopment/rainfrog`. Project 1 is `--owner drydevelopment` number `1`. GitHub MCP is not required. |
| Product owner | Never auto-create Issues from CI or from a skill. Draft slice issues in the plan; `gh issue create` only when asked. Do not start work until the user confirms the epic. |
| Project cards | Skills move Status / Plan path with `gh project item-edit`. GitHub Actions must not write Project 1 (no PAT secret). |
| Actions | CHANGELOG reminder comment + path → `theme:*` labels only. Never fail the job. Never auto-apply `type:epic`, `type:slice`, or `cut:*`. Pin `ubuntu-24.04`. Do not touch `ci.yml` or `cd.yml`. |
| Plugins | Reuse `feature-dev`, `pr-review-toolkit`, and `design-doc-writer` as patterns. Do not vendor them into this repo. No xAI GitHub App. |
| Commit / push / PR | Only when asked ([AGENTS.md](../../AGENTS.md)). |
| CHANGELOG | This epic is not user-facing TUI. Skip `[Unreleased]`. |

---

## Overview

[#25](https://github.com/drydevelopment/rainfrog/pull/25) added epic/slice issue templates. Project 1 and issues #13–#24 already exist. The daily loop is still tribal knowledge.

This epic encodes that loop in-repo so a new Grok session can pick an epic, write a plan, open a stacked PR, and cut a fork release without re-deriving `gh --repo`, stacked `--base`, or `make fork-release`.

Two PRs:

1. **The loop.** `docs/plans/grok-agents.md`, `.grok/skills/`, `.grok/agents/`, a pointer in `AGENTS.md`.
2. **Hygiene.** CHANGELOG reminder workflow + `actions/labeler` for `theme:*`.

[#25](https://github.com/drydevelopment/rainfrog/pull/25) stays the first slice (templates). Do not start product epics (#13–#22, #24) from this plan.

---

## Background

Grok loads project skills from `.grok/skills/*/SKILL.md` and project agents from `.grok/agents/*.md`. Slash names are the directory names (`/roadmap`). Agents are extra context windows with their own `permission_mode`.

`gh` on this machine defaults to upstream (`remote.upstream.gh-resolved=base`). Bare `gh pr list` is the wrong repo. Project 1 is a **user** project (`drydevelopment`), private, node `PVT_kwHOAAIqXs4Bwjrc`. Custom fields: Cut, Theme, Plan path. Status options: Backlog, Next cut, In progress, Review, Done, Parked/rewrite.

Writing Project v2 from GitHub Actions needs a PAT with `project` scope. This epic will not add that secret. Local `gh` already has it.

---

## Goals / Non-goals

**Goals**

- Invocable `/roadmap` → `/fork-issue` → `/fork-pr` → `/fork-cut`.
- Spawnable `roadmap`, `issue-slicer`, `fork-pr-reviewer`.
- PR hygiene: remind missing CHANGELOG `[Unreleased]` on user-facing diffs; label `theme:*` from paths.

**Non-goals**

- Auto-creating Issues from CI.
- GitHub MCP, a separate xAI GitHub App, or vendoring Claude plugins.
- Actions that move Project cards.
- Product work on #13–#22 or #24.

---

## Design

### Skills (user-facing)

| Skill | Does |
| --- | --- |
| `/roadmap` | Read Project 1 + issues. Recommend In progress, then Next cut, then Backlog. Skip Done and Parked/rewrite. Spawn `roadmap`. Do not start work or move cards until asked. |
| `/fork-issue` | GitHub analog of a ticket-to-plan skill. Fetch the issue, ground in this crate, ask only leftover ambiguities, write `docs/plans/<slug>.md`. Comment + set Plan path. Spawn `issue-slicer`. No slice issues or commits unless asked. DataGrip-in-the-TUI wins when DataGrip / Neovim / upstream disagree. |
| `/fork-pr` | Follow AGENTS.md + CONTRIBUTING.md. `--repo drydevelopment/rainfrog`, stacked `--base` of the parent branch, AI disclosure, CHANGELOG only if user-facing, `make ci`. Commit / push / `gh pr create` only when asked. Then spawn `fork-pr-reviewer`. |
| `/fork-cut` | Follow [docs/fork-releases.md](../fork-releases.md). Date CHANGELOG, empty Unreleased, `make fork-release` from clean `main`. Never `make release` / `cargo publish`. Rewrite GitHub Release notes. Close the cut issue; Status Done. |

North star (once, here, not recopied into every skill): this fork is a personal DataGrip replacement in the terminal. Neovim/lazyvim is SQL muscle memory, not the product.

### Agents (spawnable)

| Agent | `permission_mode` | Does |
| --- | --- | --- |
| `roadmap` | `plan` (read-only) | Rank next work. Return a recommendation, not edits. |
| `issue-slicer` | `default` | Write the plan file. Must not `gh issue create` unless the parent skill was told to. |
| `fork-pr-reviewer` | `plan` (read-only) | Review against AGENTS.md, stacked base, CHANGELOG, AI disclosure. Use `pr-review-toolkit` aspects (comments, tests, silent failures, types, code, simplify) instead of a new rubric. |

Frontmatter matches bundled Grok agents: `name`, `description`, `prompt_mode: full`, `agents_md: true`.

### Actions (PR 2)

- `changelog-reminder.yml`: if the PR touches `src/`, `README.md`, or `.config/` and `CHANGELOG.md` `## [Unreleased]` has no list bullets, comment with an idempotent HTML marker. Exit 0 either way.
- `labeler.yml` + `.github/labeler.yml`: `actions/labeler@v5` schema, `theme:*` only.

---

## PR slices

### PR 1 — The loop

- **Title:** `feat: add /roadmap /fork-* skills and agents`
- **Branch:** `feat/grok-agents` from `origin/main`
- **Files:** `docs/plans/grok-agents.md`, `.grok/skills/{roadmap,fork-issue,fork-pr,fork-cut}/SKILL.md`, `.grok/agents/{roadmap,issue-slicer,fork-pr-reviewer}.md`, `AGENTS.md`
- **Behavior:** slash commands and spawnable agents exist in-repo. `AGENTS.md` points at them in a few lines.
- **Out of this PR:** GitHub Actions.

### PR 2 — Hygiene Actions

- **Title:** `ci: CHANGELOG reminder and path labeler`
- **Branch:** `chore/fork-pr-hygiene` stacked on `feat/grok-agents`
- **Files:** `.github/workflows/changelog-reminder.yml`, `.github/workflows/labeler.yml`, `.github/labeler.yml`
- **Behavior:** reminder comment + `theme:*` labels. `ubuntu-24.04`. No Project writes. Does not fail the job. Does not touch `ci.yml` / `cd.yml`.
- **Out of this PR:** Project auto-move, PAT secret.

---

## Testing Plan

- No new Rust tests (`src/` untouched).
- After each PR: `make ci` still passes (fmt, clippy `-D warnings`, `cargo test --workspace --all-features`).
- Manual: `/roadmap` in a Grok session on this repo lists Project 1 items and does not create issues. `/fork-issue 23` would be circular; use a Backlog epic when dogfooding.
- Actions: open a docs-only PR (no reminder); a `src/` PR with empty Unreleased (reminder once); a `src/vim.rs` PR (`theme:vim`).

---

## Quality bar

This is a TUI binary crate. Skills and workflows are not runtime behavior.

### Backend / API

Does not apply.

### Frontend / client

Does not apply.

### End-to-end

Skip automated e2e. There is none. Manual: slash commands in a Grok session; Actions on a stacked PR.

### Style

- Skills stay short and point at AGENTS.md / CONTRIBUTING.md / docs/fork-releases.md / `docs/plans/`.
- Workflows pin `ubuntu-24.04`. Labeler uses the v5 `changed-files` / `any-glob-to-any-file` schema.
- 2-space indent in files that already use it.

### Regressions

| Behavior | Guard |
| --- | --- |
| `gh` talks to upstream | Skills always pass `--repo drydevelopment/rainfrog`. |
| Sacred query-editor keys | Untouched. `/fork-pr` tells the reviewer to read AGENTS.md, not a copied list. |
| crates.io / Docker | `/fork-cut` follows `docs/fork-releases.md`; never `make release`. |
| Project 1 silently rewritten | Actions have no `project` permission and no PAT. |
| Required checks Pending | Reminder/labeler are not `ci.yml` jobs and must not fail. |

Baseline: `make ci` on `feat/grok-agents` before calling PR 1 done. `main` at `0.4.7-dry.4` is expected green.

---

## Implementation order

1. **PR 1 — The loop.** Plan file, skills, agents, AGENTS.md pointer. Comment on #23; set Project Plan path. No child slice issues unless asked.
2. **PR 2 — Hygiene Actions.** CHANGELOG reminder + `theme:*` labeler.

---

## Assumptions

- `/roadmap` as a skill name is fine: project skills only load in this repo.
- `actions/labeler@v5` is the current major; config uses the v5 schema so a later v6 patch tag still parses.
- A leftover reminder comment after CHANGELOG is added is acceptable; do not delete comments.

---

## Changelog / release notes (when it ships)

None. Contributor-facing only. `AGENTS.md` is the discoverability surface.
