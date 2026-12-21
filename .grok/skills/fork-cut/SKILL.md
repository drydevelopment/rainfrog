---
name: fork-cut
description: >
  Cut a drydevelopment/rainfrog fork release with make fork-release.
  Use when the user runs /fork-cut, asks to tag a dry.N cut, or wrap up
  a rainfrog fork GitHub Release. Never cargo publish or make release.
argument-hint: "version=0.4.7-dry.N"
---

# Rainfrog fork cut

Follow `docs/fork-releases.md` and its checklist. Do not copy that file here. Never `make release`. Never `cargo publish`. Never push a bare `vX.Y.Z` tag.

## Steps

1. Confirm a version (`0.4.7-dry.N`). If omitted, ask. Fetch and check out a **clean** `main` that already contains the work for the cut.
2. Move `CHANGELOG.md` `## [Unreleased]` into a dated `## [version]` section. Leave an empty Unreleased heading. Commit that dating change separately from the version bump (`make fork-release` bumps `Cargo.toml`).
3. `make fork-release version=<version>` from that clean `main`. It tags `v<version>`, pushes `main` and the tag, and opens a GitHub Release on `drydevelopment/rainfrog`.
4. Rewrite Release notes to match CHANGELOG (do not leave `--generate-notes`): intro citing upstream, links to CHANGELOG and `docs/fork-releases.md`, not-a-crates.io note, `cargo install --git --tag` command, Changed/Fixed with PR links, compare URL. Omit non-user-facing work.
5. Close the cut issue if one exists. Set Project 1 Status to Done:

```sh
gh project item-edit 1 --owner drydevelopment --url <cut-issue-url> --field Status --value Done
```

Stop if origin is not `drydevelopment/rainfrog`, the tree is dirty, or the branch is not `main`.
