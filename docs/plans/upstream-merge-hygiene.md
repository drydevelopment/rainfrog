# Upstream merge hygiene

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.7 via #59–#60 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-22 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#22](https://github.com/drydevelopment/rainfrog/issues/22) |
| **Crate** | `rainfrog` 0.4.7-dry.6 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.7](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.7) (playbook + `make upstream-status`; no TUI CHANGELOG bullets). |

---

## Decisions (locked 2026-12-22)

| Topic | Decision |
| --- | --- |
| Cadence | After each fork cut, `make upstream-status`. **Merge only if `origin/main` is behind** (`git rev-list --count origin/main..upstream/main` > 0). If 0 behind, skip. Do **not** create an empty merge commit. |
| How | **Merge commit** of `upstream/main` into `origin/main` (via a PR). Never `git reset --hard` `origin/main` to upstream. Never rebase `origin/main` onto upstream. Never force-push `main`. Rebase only **unmerged stacked feature branches** onto the new `main` if they need it. |
| Timing | Do not merge upstream into a mid-stack. Land or park open product PRs first (same reason this epic waited until [#13](https://github.com/drydevelopment/rainfrog/issues/13)–[#20](https://github.com/drydevelopment/rainfrog/issues/20) were on `main`). Independent of [#21](https://github.com/drydevelopment/rainfrog/issues/21); do **not** stack on `feat/connection-profile-docs`. |
| Keep-ours (intentional divergences) | Fork `ci.yml` (Rustfmt / Clippy / Test Suite on `ubuntu-24.04` only). `Makefile` (`make release` refused on drydevelopment origin; `make fork-release` / `make ci` / `make ci-signoff` / `make upstream-status`). `cd.yml` with **no** cargo-publish / Docker Hub jobs ([#9](https://github.com/drydevelopment/rainfrog/pull/9)). `Cargo.toml` `publish = false` and `{upstream}-dry.N` version. Fork `CHANGELOG.md`, `AGENTS.md`, `docs/fork-releases.md`. Default keybindings in `.config/rainfrog_config.toml` (Alt+1–5, F5 / `Ctrl+Enter`, F8, …). `.grok/`, epic/slice templates, changelog-reminder, `theme:*` labeler. |
| Take-theirs | Upstream `src/` bugfixes and Cargo dep bumps that do **not** fight fork keys or the run model. Re-apply upstream **intent** on `src/vim.rs` / `Makefile` when both sides edited; keep fork release guards. |
| Keybindings | No silent overwrite of **this fork’s** defaults. Do not restore upstream `Ctrl+k` / `j` / `h` / `g` / `m` pane jumps ([#10](https://github.com/drydevelopment/rainfrog/pull/10)). Sacred keys stay in [AGENTS.md](../../AGENTS.md). |
| Version after a new upstream | If upstream’s `Cargo.toml` version is still `0.4.7`, keep `0.4.7-dry.N`. If it becomes `0.4.8`, the **next** fork cut is `0.4.8-dry.1`. Do not retag the merge as a bare `vX.Y.Z`. |
| Packaging | Still: no `cargo publish`, no `make release`, no Docker-push as `achristmascarl/rainfrog`, no crates.io name `rainfrog`. `Cargo.toml` `repository` stays `achristmascarl/rainfrog` ([#24](https://github.com/drydevelopment/rainfrog/issues/24) is rebrand). |
| Record | Every real merge: CHANGELOG `[Unreleased]` **Changed** (“Merged upstream `vX.Y.Z` / SHA”) plus a short note under [docs/fork-releases.md](../fork-releases.md) (conflicts, keep-ours files). Docs-only slices skip Unreleased. |
| CI matrix | Do **not** restore upstream Docker / Windows / macOS / musl / android / ish jobs. Merging `upstream/main` will conflict on `ci.yml`; keep the fork jobs. |
| Automation | No Dependabot-to-upstream, no GitHub Action that opens the merge PR. Manual `/fork-pr` when `make upstream-status` says behind. |

Product owner: Doug Yoder. This epic is process, not DataGrip chrome. When a merge would clobber fork run-model / results / explorer / connections, DataGrip-in-the-TUI still wins: keep the fork behavior and re-apply upstream intent.

---

## Overview

[#9](https://github.com/drydevelopment/rainfrog/pull/9) already stopped crates.io / Docker Hub. [docs/fork-releases.md](../fork-releases.md) already says merge `upstream/main` later. The gap is a **followable cadence** so this fork does not drift into something that cannot pull.

Today (`origin/main` `77a9e7c`, `upstream/main` `aea83ec` “no longer accept external PRs” #366): **143 commits ahead, 0 behind**. A merge PR now would be a no-op. This epic ships the playbook and a status helper; the first real merge waits until upstream moves.

Two PRs from `origin/main`:

1. **Playbook.** Expand “Merging upstream later”, list keep-ours files, cadence, conflict policy. Dedup the triplicated CI paragraph. Pointers in `AGENTS.md` / `CONTRIBUTING.md`.
2. **`make upstream-status`.** Fetch, print ahead/behind, print hotspot paths. Does not merge. Not part of `make ci`.

When `origin/main` is behind, open a **new** `feat/upstream-sync` from `origin/main` (not stacked on these docs PRs unless they are still open). That recurring merge is documented here; do not file it until there is something to merge.

Do not start [#24](https://github.com/drydevelopment/rainfrog/issues/24) rebrand, a Homebrew formula, or restoring the upstream CI matrix.

---

## Background

### `origin/main` already contains this `upstream/main`

Remotes: `origin` = `drydevelopment/rainfrog`, `upstream` = `achristmascarl/rainfrog`. Merge-base of `origin/main` and `upstream/main` **is** `upstream/main` (`aea83ec`). The fork is a fast-forward of that SHA plus 143 commits (product stacks #12–#20, fork structure, `-dry.N` cuts through `v0.4.7-dry.6`).

`gh` on this machine still defaults to upstream (`remote.upstream.gh-resolved=base`). Fork PRs always `--repo drydevelopment/rainfrog`.

### Intentional divergences (measured)

| Path | Fork (`origin/main`) | Upstream |
| --- | --- | --- |
| `Cargo.toml` | `0.4.7-dry.6`, `publish = false` | `0.4.7`, publish default |
| `.github/workflows/ci.yml` | Rustfmt, Clippy, Test Suite on `ubuntu-24.04`; `--all-features` | Docker + mac/ubuntu/windows/android/ish/musl matrix; `ubuntu-latest` |
| `.github/workflows/cd.yml` | GitHub Release binaries only; comment instead of cargo-publish / Docker Hub | Tag glob `[v]?[0-9]+.[0-9]+.[0-9]+` then binaries **and** crates.io / Docker `achristmascarl/rainfrog` |
| `Makefile` | `release` exits 1 when origin URL contains `drydevelopment`; `fork-release`, `ci`, `ci-signoff` | Upstream squash-tag-publish flow |
| `CHANGELOG.md` | Keep a Changelog, `{upstream}-dry.N` | Upstream notes |
| `AGENTS.md` | Fork-only | Absent |
| `.config/rainfrog_config.toml` | Alt+1–5, F5 / `Ctrl+Enter`, F8, F2–F11, `:` palette | Older defaults (including Ctrl pane jumps) |
| `src/vim.rs` / `src/app.rs` | Large fork product | Upstream 0.4.7 |

Fork-only trees: `docs/fork-releases.md`, `docs/plans/` (committed subset), `.grok/`, `.github/ISSUE_TEMPLATE/epic.md` + `slice.md`, changelog-reminder + labeler workflows.

`docs/fork-releases.md` “Merging upstream later” is three sentences plus a `git merge upstream/main` snippet. The CI-jobs paragraph is **copy-pasted three times**. There is no ahead/behind check and no keep-ours list.

### Why not merge while eight stacks were open

CHANGELOG `[Unreleased]`, `AGENTS.md`, and `ci.yml` are the conflict hotspots after every parent merge. An upstream sync in the middle of #13–#20 would have fought those files twice. That window is closed (`v0.4.7-dry.6`). [#21](https://github.com/drydevelopment/rainfrog/issues/21) is a separate product stack; this epic branches from `origin/main`.

---

## Goals / Non-goals

**Goals**

- After every fork cut, it is obvious whether `origin/main` is behind `upstream/main`.
- A real merge uses a merge commit, keep-ours on the listed files, and a CHANGELOG / `docs/fork-releases.md` note.
- `make release` / `cargo publish` / Docker-as-upstream stay impossible on this origin.
- Fork default keybindings and slim CI survive the merge.

**Non-goals**

- Merging today (0 behind).
- Restoring upstream’s CI matrix or CD cargo-publish / Docker jobs.
- Rebrand, new crate name, Homebrew tap ([#24](https://github.com/drydevelopment/rainfrog/issues/24), [#21](https://github.com/drydevelopment/rainfrog/issues/21) packaging).
- Auto-opening sync PRs from Actions.
- Changing `Cargo.toml` `repository` / `authors`.
- Rewriting README install (brew / crates.io still describe **upstream**).

---

## Design

### Cadence (after `/fork-cut`)

```text
git fetch origin
git fetch upstream
git rev-list --left-right --count origin/main...upstream/main
# left  = origin ahead (always, until we stop forking)
# right = origin behind (merge only if > 0)
```

If right is 0: done. If right is > 0 and `main` has no open stacked product PRs you care about: open `feat/upstream-sync` from `origin/main`, `git merge upstream/main`, resolve, `make ci`, PR vs `main`.

### Conflict policy

Resolve in this order:

1. **Keep fork** for every keep-ours path in the Decisions table. On `ci.yml`, take the fork three jobs even if git marks the whole file conflicted.
2. **Keep `{upstream}-dry.N`** in `Cargo.toml` `version` until the next `make fork-release`. If upstream bumped to `0.4.8`, leave a CHANGELOG note that the **next** cut is `0.4.8-dry.1`; do not bump in the merge PR.
3. **Keybindings / `src/config.rs` defaults:** keep fork. Re-apply an upstream *new* bindable action only if it does not steal a sacred key or Data `P` `y` `Y` `o` `r` `[` `]` `x`.
4. **`src/` product:** take upstream bugfixes; if the hunk is on a DataGrip run-model / results / explorer / connections surface, keep fork behavior and comment why in the merge PR.
5. **`README.md` / `CONTRIBUTING.md`:** keep fork Help keys, execute keys, and the “this fork’s CI is `make ci`” paragraph. Keep upstream’s “no longer accepts external PRs” for the **parent** project; this origin still takes internal PRs with `--repo drydevelopment/rainfrog`.

### Recurring merge PR (not opened in this epic)

- **Title:** `chore: merge upstream/main`
- **Branch:** `feat/upstream-sync` from `origin/main` (or `feat/upstream-v0.4.8` if the version moved)
- **Files:** whatever git merged, plus CHANGELOG **Changed** and a short `docs/fork-releases.md` “Last upstream merge” note (SHA, version, keep-ours files that conflicted).
- **Out:** retagging, `make fork-release` (that is `/fork-cut` after the merge lands), restoring CI matrix.

### Playbook docs (PR 1)

Replace the triplicated CI paragraph in [docs/fork-releases.md](../fork-releases.md) with one. Expand **Merging upstream later** to the cadence, keep-ours table, version rule, and “0 behind = skip”. Add a checklist item: after a cut, run `make upstream-status` (the target lands in PR 2; until then the `git fetch` / `rev-list` snippet is enough).

`AGENTS.md` Remotes: one bullet — after each fork cut, fetch `upstream` and merge only if behind; never reset `main`.

`CONTRIBUTING.md` Pull requests: keep the inherited “no longer accepts external pull requests” as **upstream**. Add two sentences: this **fork** takes internal PRs (`gh pr create --repo drydevelopment/rainfrog`); do not send them to `achristmascarl/rainfrog`.

### `make upstream-status` (PR 2)

Not part of `make ci`. `.PHONY` alongside `fork-release`.

```text
git fetch origin
git fetch upstream
print origin/main SHA, upstream/main SHA, merge-base
print ahead / behind counts
if behind: print keep-ours hotspot paths (ci.yml, cd.yml, Makefile, Cargo.toml, CHANGELOG.md, AGENTS.md, .config/rainfrog_config.toml)
if 0 behind: print "origin/main already contains upstream/main"
exit 0 unless fetch failed
```

Does not merge, checkout, or push.

---

## PR slices

### PR 1 — Playbook

- **Title:** `docs: upstream merge cadence and keep-ours list`
- **Branch:** `docs/upstream-sync` from `origin/main` (not from `feat/connection-profile-docs`)
- **Files:** `docs/fork-releases.md`, `AGENTS.md`, `CONTRIBUTING.md`
- **Behavior:** cadence, keep-ours, 0-behind skip, one CI paragraph. Fork-vs-upstream PR sentence in CONTRIBUTING.
- **Out of this PR:** Makefile target, an actual `git merge`.

### PR 2 — Status helper

- **Title:** `chore: add make upstream-status`
- **Branch:** `chore/upstream-status` stacked on `docs/upstream-sync`
- **Files:** `Makefile`, `docs/fork-releases.md` (point the checklist at the target)
- **Behavior:** fetch + ahead/behind + hotspot list. Exit 0. Not in `make ci`.
- **Out of this PR:** merging `upstream/main`.

When origin is behind, a later unstacked PR from `origin/main` does the merge (see Design). Do not `gh issue create` for that unless asked.

---

## Testing Plan

- No new Rust tests required (`src/` untouched in PR 1–2).
- After each PR: `make ci` (fmt, clippy `-D warnings`, `cargo test --workspace --all-features`).
- Manual PR 1: `docs/fork-releases.md` has one CI paragraph; Merging upstream later names keep-ours files and the 0-behind skip.
- Manual PR 2: `make upstream-status` prints `143` / `0` (or current counts) and does not change `HEAD`.
- Recurring merge (later): `make ci` green; `git merge-base origin/main upstream/main` equals `upstream/main`; `Cargo.toml` still `publish = false` and a `-dry.N` version; `.config/rainfrog_config.toml` still has F5 / `Ctrl+Enter` / Alt+1–5; `ci.yml` still three ubuntu-24.04 jobs.

Sacred-key regression (even on docs/CI-only stacks): `q` / `Alt+q` abort, Normal `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, `Tab` / `Shift+Tab` focus, F5 / `Ctrl+Enter` execute, F8 format, Insert `Ctrl+u` grouped format undo. Do not steal Data `P` `y` `Y` `o` `r` `[` `]` `x`.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres). PR 1–2 do not change runtime behavior.

### Backend / API

Does not apply.

### Frontend / client

Does not apply.

### End-to-end

Skip automated e2e. There is none. Manual: `make upstream-status`; later, one real merge when upstream moves.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent. Do not silence clippy.
- Do not copy sacred keys into `docs/fork-releases.md`; point at `AGENTS.md`.

### Regressions

| Behavior | Guard |
| --- | --- |
| crates.io / Docker as upstream | `publish = false`; `make release` exits 1 on drydevelopment origin; `cd.yml` has no those jobs; `-dry.N` tags miss the CD glob |
| Slim CI | Keep fork `ci.yml` on conflict; Test Suite still `--all-features` on ubuntu-24.04 |
| Fork keybindings | Keep `.config/rainfrog_config.toml` on conflict; reviewer checklist |
| `origin/main` reset | Playbook forbids reset / rebase of `main`; merge-commit only |
| Empty merge | 0 behind → skip |
| `make ci` slower / red from status | `upstream-status` is not a `ci` dependency |

Baseline: `make ci` on `docs/upstream-sync` before calling PR 1 done. `origin/main` at `0.4.7-dry.6` is expected green.

---

## Implementation order

1. **PR 1 — Playbook.** `docs/fork-releases.md` + `AGENTS.md` + `CONTRIBUTING.md`. Comment on #22; set Project Plan path. No child slice issues unless asked.
2. **PR 2 — `make upstream-status`.** Stacked `--base` of PR 1.
3. **Later — real merge.** Only when behind. New branch from `origin/main`.

Do not commit, push, or open GitHub PRs until asked. Do not `gh issue create` for slices unless asked.

---

## Assumptions

- Upstream will move again (bugfixes on 0.4.7 or a 0.4.8). Until then, 0-behind is the steady state, not a failure.
- `git fetch upstream` stays a reachable HTTPS remote on this machine.
- Keeping `repository = "https://github.com/achristmascarl/rainfrog"` in `Cargo.toml` is correct until [#24](https://github.com/drydevelopment/rainfrog/issues/24).
- A status Makefile target is enough; a shell script under `dev/` is not needed.

---

## Open questions

Leftovers only. Do not re-open sacred keys, Title Case chrome, crates.io-as-`rainfrog`, or the slim CI matrix.

- After a 0.4.8 merge, whether dry.7 (if still uncut) stays `0.4.7-dry.7` or the cut waits and becomes `0.4.8-dry.1` (playbook says the **next** cut is `0.4.8-dry.1`; an already-dated 0.4.7-dry.7 section would be a one-off).
- Whether README install should grow a “this origin” stanza. Out of this epic unless a merge clobbers fork Help.

---

## Changelog / release notes (when it ships)

PR 1 and PR 2: **none**. Contributor-facing. Discoverability is `AGENTS.md` + `docs/fork-releases.md`.

A later real merge: `[Unreleased]` **Changed** — Merged `upstream/main` (`vX.Y.Z` / SHA). Note keep-ours conflicts in `docs/fork-releases.md`.
