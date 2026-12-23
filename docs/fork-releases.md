# Fork releases

How this fork lands work on `main` and cuts **drydevelopment** releases. This is not the upstream rainfrog release process.

## Why this is separate

Upstream `make release` (in the `Makefile`) is built for `achristmascarl/rainfrog`:

1. Squash-merge a version bump to `main`.
2. Tag `vX.Y.Z`.
3. That tag matches `.github/workflows/cd.yml` (`[v]?[0-9]+.[0-9]+.[0-9]+`).
4. CD then GitHub-releases binaries, **`cargo publish`es crate `rainfrog`**, and pushes Docker `achristmascarl/rainfrog`.

A tag like `v0.4.8` on this origin would look like an upstream release and can fire that workflow if fork secrets exist. Do not use `make release` here. Do not `cargo publish`. This fork’s `cd.yml` has no cargo-publish or Docker Hub jobs, and `Cargo.toml` sets `publish = false`, so even a matching tag cannot publish the upstream crate name. When this fork has its own crates.io package, that will be a separately named crate.

PR CI (`.github/workflows/ci.yml`) is the quality bar only: Rustfmt, Clippy, and Test Suite on ubuntu-24.04 (`make ci`). It is not upstream's Docker / Windows / macOS / musl / android / ish matrix. `make ci-signoff` posts a `local-ci` commit status after a local pass. Merging `upstream/main` will likely conflict on `ci.yml`; keep the fork jobs.

## Version numbers

| Kind | Example | Meaning |
| --- | --- | --- |
| Upstream tag / crate | `0.4.7` | achristmascarl/rainfrog |
| Fork release | `0.4.7-dry.1` | first drydevelopment cut based on upstream 0.4.7 |
| Next fork cut on the same upstream | `0.4.7-dry.2` | |
| After merging upstream `0.4.8` | `0.4.8-dry.1` | |

Rules:

- Cargo.toml `version` and the git tag are `0.4.7-dry.N` and `v0.4.7-dry.N`.
- The `-dry.N` suffix is intentional. It does **not** match the CD tag glob, so crates.io and Docker Hub stay off.
- Do not reuse a bare `vX.Y.Z` tag on origin. Those already exist from the upstream clone (`v0.4.7`, …).

## Branches

| Branch | Role |
| --- | --- |
| `origin/main` | Fork product. Only merged, reviewed work. |
| `upstream/main` | Parent project. Merge in; never reset `origin/main` to it. |
| Feature branches | Stacked PRs on origin. Base is the parent PR’s branch, not `main`, until the parent has landed. |

`origin/main` started as upstream v0.4.7. The first fork cut is assembled on `release/0.4.7-dry.1` (PRs #1–#6 plus this process). After that PR is on `main`, tag with `make fork-release version=0.4.7-dry.1`.

## Landing stacked PRs on `main`

Use **merge commits**, not squash, while a stack is open. Squash-merging a parent rewrites SHAs, so every child PR still shows the parent’s commits.

Bottom-up, one PR at a time:

```sh
gh pr merge 1 --repo drydevelopment/rainfrog --merge
# wait until origin/main has it
gh pr merge 3 --repo drydevelopment/rainfrog --merge
gh pr merge 4 --repo drydevelopment/rainfrog --merge
# …then 5, 6
```

After a parent is on `main`, GitHub only shows the child’s unique commits (same SHAs). If a child was already retargeted, keep `--base` accurate with `gh pr edit --base main --repo drydevelopment/rainfrog`.

Two stacks currently sit on `#1` (`feat/format-query-sqlformat`):

- `#2` formatter command engine
- `#3` → `#6` query-editor Vim

Merge `#1` first. Then merge each stack independently. Leave a PR unmerged if it should miss the next fork cut.

The first cut is a test-bed: `release/0.4.7-dry.1` already combines `#1`–`#6` so they can land in one PR to `main`. After that PR merges, close `#1`–`#6` (same commits are on `main`) instead of squash-merging them. Later cuts should go back to bottom-up merge commits.

## Cutting a fork release

Do this only from a clean `main` that already contains the work you want in the cut.

1. `git fetch origin && git fetch upstream` and `git checkout main && git pull origin main`.
2. Move `CHANGELOG.md` `## [Unreleased]` entries into a new `## [0.4.7-dry.N] - YYYY-MM-DD` section. Leave an empty Unreleased heading.
3. `make fork-release version=0.4.7-dry.N`

`make fork-release` bumps `Cargo.toml`, commits, tags `v0.4.7-dry.N`, pushes `main` and the tag, and opens a **GitHub Release on drydevelopment/rainfrog**. It does not publish to crates.io or Docker Hub. GitHub Release notes should not present the cut as a crates.io package.

Install from that tag with cargo or a local build (`rf` wrapper), not Homebrew’s `rainfrog` (that is upstream).

## Merging upstream later

After each fork cut, before the next epic, run `make upstream-status` (not part of `make ci`; does not merge). It fetches both remotes and prints ahead/behind:

```sh
git fetch origin
git fetch upstream
git rev-list --left-right --count origin/main...upstream/main
# left  = origin ahead
# right = origin behind — merge only if this is > 0
```

If origin is 0 behind, skip. Do not create an empty merge commit.

If behind, and no stacked product PRs are mid-landing, merge through a PR:

```sh
git checkout -b feat/upstream-sync origin/main
git merge upstream/main
# resolve conflicts per keep-ours below
```

`gh pr create --repo drydevelopment/rainfrog --base main`. Land with a **merge commit**. Never `git reset --hard` `origin/main` to upstream. Never rebase `origin/main` onto upstream. Never force-push `main`. Rebase only unmerged stacked feature branches onto the new `main` if they need it.

### Keep-ours (intentional divergences)

On conflict, keep the fork for:

| Path | Keep |
| --- | --- |
| `.github/workflows/ci.yml` | Rustfmt, Clippy, Test Suite on ubuntu-24.04 only. Do not restore Docker / Windows / macOS / musl / android / ish. |
| `Makefile` | `make release` refused on drydevelopment origin; `make fork-release` / `make ci` / `make ci-signoff` |
| `.github/workflows/cd.yml` | GitHub Release binaries only; no cargo-publish / Docker Hub |
| `Cargo.toml` | `publish = false` and `{upstream}-dry.N`. If upstream became `0.4.8`, note that the **next** cut is `0.4.8-dry.1`; do not bump in the merge PR. |
| `CHANGELOG.md`, `AGENTS.md`, this file | Fork changelog, sacred-key pointer, this playbook |
| `.config/rainfrog_config.toml` | Fork defaults (Alt+1–5, F5 / `Ctrl+Enter`, F8). Do not restore upstream `Ctrl+k` / `j` / `h` / `g` / `m` pane jumps. |
| `.grok/`, epic/slice templates, changelog-reminder, `theme:*` labeler | Fork-only |

Take upstream `src/` bugfixes and Cargo dep bumps that do not fight fork keys or the run model. If both sides edited `src/vim.rs` or `Makefile`, keep the fork release guards and re-apply upstream intent.

Sacred keys live in [AGENTS.md](../AGENTS.md). Do not copy them here.

### Record

Every real merge: `CHANGELOG.md` `[Unreleased]` **Changed** (“Merged upstream `vX.Y.Z` / SHA”) plus a short note in this section (conflicts, keep-ours files). Do not tag the merge as a bare `vX.Y.Z`. If upstream’s crate version is still `0.4.7`, keep `0.4.7-dry.N`. If it is `0.4.8`, the next fork cut is `0.4.8-dry.1`.

## Checklist

- [ ] Stacked PRs landed on `origin/main` with merge commits, bottom-up
- [ ] `CHANGELOG.md` has a dated `## [0.4.7-dry.N]` section
- [ ] `make fork-release version=0.4.7-dry.N`
- [ ] GitHub Release exists on **drydevelopment/rainfrog**
- [ ] No `vX.Y.Z` tag pushed to origin
- [ ] No `cargo publish`
- [ ] No `make release`
- [ ] After the cut: `make upstream-status`; merge only if `origin/main` is behind (see Merging upstream later)
