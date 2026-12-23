# AGENTS.md

This is the **drydevelopment** fork of [achristmascarl/rainfrog](https://github.com/achristmascarl/rainfrog). Upstream no longer accepts external PRs. Work stays on this fork and must remain mergeable with `upstream/main`.

## Remotes and PRs

- `origin` is `drydevelopment/rainfrog`. `upstream` is `achristmascarl/rainfrog`.
- `gh` defaults to upstream (`remote.upstream.gh-resolved=base`). Create and view fork PRs with `--repo drydevelopment/rainfrog`.
- Stacked feature PRs use `--base` of the parent branch, not `main`.
- After each fork cut, `git fetch origin && git fetch upstream` and merge `upstream/main` only if `origin/main` is behind. Never reset `main` to upstream. See [docs/fork-releases.md](docs/fork-releases.md).
- Commit, push, and open PRs only when asked.
- Disclose AI/LLM use in PR bodies (see `CONTRIBUTING.md`).

## Commands

```sh
make ci
```

That is fmt, clippy `-D warnings`, and `cargo test --workspace --all-features` (same as GitHub Actions). `make ci-signoff` runs `make ci` then posts a `local-ci` commit status on drydevelopment/rainfrog.

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features --workspace -- -D warnings
cargo test --workspace --all-features
```

This is a binary crate (`src/main.rs`). `cargo test --lib` fails. Filter with `cargo test vim:: --all-features`.

`make dev` runs the TUI against local Postgres. There is no browser e2e.

## Code

- Match surrounding 2-space indent (`.rustfmt.toml`). Do not silence clippy.
- Query-editor Vim lives in `src/vim.rs` (ratatui-textarea 0.9.2). Product tracking is GitHub Issues + [Project](https://github.com/users/drydevelopment/projects/1); `docs/plans/` are linked design docs (epic/slice templates under `.github/ISSUE_TEMPLATE/`). Roadmap loop: `.grok/skills/` (`/roadmap`, `/fork-issue`, `/fork-pr`, `/fork-cut`) and `.grok/agents/` (`roadmap`, `issue-slicer`, `fork-pr-reviewer`). Those files follow this document; they do not replace it.
- Do not steal: `q` / `Alt+q` abort, Normal `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, `Tab` / `Shift+Tab` focus, `F5` / `Ctrl+Enter` execute, `F8` format, Insert `Ctrl+u` grouped format undo.
- In-buffer `/` `n` `N` `*` is wrap-safe overlay search. Keywords and matches are painted in the syntax overlay; do not reuse `TextArea::set_search_pattern` (ratatui-textarea 0.9.2 panics on wrap).
- Do not `cargo publish`. Do not run `make release` (upstream crates.io / Docker Hub flow). Fork cuts are `make fork-release`. See [docs/fork-releases.md](docs/fork-releases.md).
- Leave unrelated dirty work and stash `wip: mac option-digit remap` alone unless asked to pop it.

## Changelog

User-facing changes go under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md) in the same PR. This changelog is for the fork, not upstream GitHub releases.
