# Remaining query-editor Vim (in-buffer search)

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.6 via #50–#52 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-22 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#19](https://github.com/drydevelopment/rainfrog/issues/19) |
| **Crate** | `rainfrog` 0.4.7-dry.5 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.6](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.6). |

---

## Decisions (locked 2026-12-22)

| Topic | Decision |
| --- | --- |
| Scope | **Search only.** `/` `n` `N` `*` plus Help/README. Quote/paren objects (`ci"` / `ci'` / `ci(`), `gc`+motion, `.` recording `cw`/`ciw`, and vim-surround wait for a later epic. |
| Never `set_search_pattern` | Keywords stay the wrap-safe overlay in `highlight_sql_syntax`. Search **must not** call `TextArea::set_search_pattern` (ratatui-textarea 0.9.2 panics on wrap). Matches are a second overlay, same cell walk as keywords. |
| `/` | Incremental literal search from Normal. Type after `/`; jump as the pattern grows. Enter keeps the cursor. Esc restores the origin. Insert `/` still inserts a slash. |
| `?` | **Stays Help** (F1 always Help; Insert `?` types `?`). Backward search is `N`, not `?`. While the search prompt is open, `?` is a **pattern character** (`captures_key`, same idea as Insert). |
| `n` / `N` | Next / previous match of the last pattern. Wrap the buffer. No previous pattern: no-op (do not insert `n`). Count: `3n` is the 3rd match. |
| `*` | Whole **ident** under the cursor (`[A-Za-z0-9_]+`, same idea as `is_sql_ident_char`). Jump to the **next** occurrence, not the current one. Sets the last pattern so `n`/`N` continue. `#` stays unbound. |
| Pattern | Literal substring this epic, not regex. Empty `/` + Enter repeats the last pattern (Vim). |
| Case | **Smartcase:** ignore case when the pattern has no uppercase; case-sensitive once it does (lazyvim). `*` uses the ident as typed, then smartcase. |
| Highlight | Other matches: dim/underline overlay. Current match: green reversed (accent). Visual-line LightBlue wins; statement gutter stays under search. Off when there is no last pattern or the prompt was cancelled with Esc **before** a successful jump? Esc restores origin and **clears the live prompt**; last pattern (and later `n`) stay if one existed. |
| Prompt chrome | Not a new `Mode` variant (footer still `NORMAL` until we show `/pattern` on the left). Compact Editor footer **replaces** Current/Buffer/Format with `/pattern` plus `N next  ESC cancel` while the prompt is open. Empty-editor 50-column hint unchanged (no `/`). |
| Keys we do not steal | `q` / `Alt+q` abort, Normal `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, `Tab` / `Shift+Tab` focus, F5 / `Ctrl+Enter` execute, F8 format, Insert `Ctrl+u` grouped format undo. Menu `/` stays table filter. Favorites `/` stays favorite filter. |
| Out | Macros (`q` is abort), visual-block, marks, named registers, which-key, `?` as backward search, `#`, regex `/`, `set_search_pattern`. |

Product owner: Doug Yoder. This epic is query-editor Vim: Neovim/lazyvim muscle memory wins here (DataGrip Cmd+F is not the prompt). Sacred keys and Title Case chrome stay locked.

---

## Overview

[docs/plans/query-editor-vim-ux.md](query-editor-vim-ux.md) PRs 1–4 shipped (counts, objects, SQL motions, `.`). The leftover a lazyvim user hits every minute is **in-buffer search**. It stayed blocked while keywords owned `TextArea::set_search_pattern`. Keywords are now painted in `highlight_sql_syntax`; that blocker is gone **if we never reuse that API**.

Three stacked PRs off `origin/main` (independent of [#13](https://github.com/drydevelopment/rainfrog/issues/13)–[#18](https://github.com/drydevelopment/rainfrog/issues/18)):

1. **`/` `n` `N` jump.** Incremental literal prompt, wrap, smartcase, counts. Cursor is the only mark. CHANGELOG **Added**.
2. **Overlay + `*`.** Paint matches without `set_search_pattern`. `*` is whole-ident search.
3. **Help / README.** Query-editor table + Editor Help Vim block.

Do not start quote objects, surround, `gcj`, or which-key.

---

## Background

### Keywords no longer own the search slot

`Editor::configure_textarea` (`src/components/editor.rs`) sets `WrapMode::WordOrGlyph` and **does not** call `set_search_pattern`. Draw paints comments/strings/numbers/keywords by walking wrapped cells after `render_widget`. The old `query-editor-vim-ux.md` blocker (“one search pattern”) is stale. The remaining hard rule is AGENTS.md: do not call `set_search_pattern` (debug panic when a wrap segment misses a match).

### `/` `n` `N` `*` today

Unbound in `Vim::transition`. Unknown Normal keys become `Pending`. Buffer unchanged. There is no `normal_slash_*` test on `main`.

`n` is not a motion. Insert `Ctrl+n` is completion (editor, not vim). Normal `n` is free.

`*` is free. `#` is free and stays unused.

### `?` is Help

`.config/rainfrog_config.toml` `[keybindings.Editor]` maps `"?"` to `Help`. `Editor::captures_key` swallows `?` **only in Insert** so App does not open Help. Search prompt must do the same: SQL has `?` placeholders (#15). F1 remains Help.

### Pane `/` is already taken elsewhere

Menu `/` filters tables. Favorites `/` filters files. Those must not change. Editor `/` is pane-local.

### Neovim (what we take)

| Situation | Neovim / lazyvim | This epic |
| --- | --- | --- |
| `/` | Incremental, command-line | Incremental, Editor footer `/pattern` |
| `?` | Backward search | **Help** (do not take) |
| `n` / `N` | Next / prev, wrap | Same |
| `*` | `\<word\>` next | Whole ident next |
| `#` | Word backward | Out |
| Pattern | Regex + `'magic'` | **Literal** substring |
| Case | lazyvim `ignorecase` + `smartcase` | Smartcase |
| Highlight | `hlsearch` | Overlay, never textarea search |

We do **not** take DataGrip’s Cmd+F dialog.

### Leftovers that are **not** this epic

Still missing vs muscle memory, tracked only so we do not sneak them in:

- Operator `c`+motion / visual `c` as `LastChange` (`. ` after `cw` / `ciw`).
- `gc`+motion (`gc` after pending `g` currently behaves like `gcc`, so `gcj` cannot comment two lines).
- Quote/paren objects `i"` / `a"` / `i'` / `i(`.
- vim-surround.

---

## Goals / Non-goals

**Goals**

- `/foo` then Enter lands on the next `foo`; `n`/`N` walk matches and wrap.
- Esc during the prompt restores the origin cursor.
- `*` on `user_id` jumps to the next whole `user_id`, not `user`.
- Wrapped long lines: matches still highlight; no panic.
- Keywords, statement gutter, and visual-line still paint.
- Help / README document `/` `n` `N` `*` and that `?` is Help.

**Non-goals**

- Regex, `\c` / `\C`, `gn`, visual-mode `/`.
- `#`, `?` as search, which-key, command-line `:` .
- Quote objects, surround, `gcj`, `.` for `cw`.
- Changing Menu or Favorites `/`.
- `TextArea::set_search_pattern` for any reason, including tests.

---

## Design

### State (`src/vim.rs`)

Keep `Mode` as today. Add search session fields on `Vim`:

```rust
struct SearchPrompt {
  pattern: String,
  origin: (usize, usize),
}

struct SearchPattern {
  raw: String, // as typed; smartcase derived
}

search_prompt: Option<SearchPrompt>,
last_search: Option<SearchPattern>,
```

Public accessors for Editor draw / `captures_key` / footer: `search_prompt_text()`, `search_matches()`, `current_match()`.

**Start:** Normal `/` → `SearchPrompt { pattern: "", origin: cursor }`. Do not move yet.

**Type:** printable (including `?` `/` `*`), Backspace, Insert-style `Ctrl+w` (delete word in the pattern). After each edit, find the first match **at or after** origin (then wrap). Empty pattern: sit on origin (no jump).

**Enter:** store `last_search` if pattern non-empty, or repeat `last_search` if empty. Clear prompt. Stay Normal. No last pattern + empty Enter: no-op.

**Esc:** jump to `origin`, clear prompt, do **not** overwrite `last_search`.

**`n` / `N`:** only when `search_prompt` is `None`. From the current cursor, skip the current match, wrap. Count applies.

**`*`:** ident under cursor (CharKind Other / alphanumeric+`_`, not punctuation). Empty/whitespace: no-op. Set `last_search`, jump to next whole-ident match (left and right bounded by non-ident). Count `3*` is the 3rd next hit.

Find is a scan over `textarea.lines()` char indices, not bytes. Smartcase: if `raw.chars().any(|c| c.is_uppercase())` then eq, else `eq_ignore_ascii_case`. Whole-ident for `*` only; `/user` still matches inside `user_id`.

Do not record search as `LastChange`. `.` still repeats edits.

### Intercept (`Editor::transition_vim_state` + `captures_key`)

While `search_prompt` is `Some`:

- `captures_key` is true for unmodded `Char(_)`, Backspace, Enter, Esc, and Insert `Ctrl+w` (so App does not fire Help / execute / abort on those chars).
- F5 / F8 / F9 / Tab / `q` are **not** captured: they cancel the prompt **keeping the current cursor** (like Enter without requiring a new pattern store if empty), then the existing App action runs. Abort `q` still aborts a running query.
- `transition_vim_state` must run vim **before** the hardcoded `q` / Tab / Ctrl+f arms while a prompt is open only if we captured those keys — we do not, so App handles them. Vim should see Esc/Enter via the usual `_ => vim.transition` arm.

Normal `/` is handled inside `Vim::transition` (not an `Action`). No new TOML key.

### Overlay (`editor.rs` draw)

After `highlight_sql_syntax`, if `last_search` or live prompt has a non-empty pattern, paint match spans with the same wrap-cell walk (`gutter_width`, `char_index`). Skip cells already LightBlue (visual-line). Current match uses green reversed; others `DarkGray` bg or underline (pick one in PR 2 and test it is visible on the statement `DarkGray` bg — if not, use underline for others).

Do **not** call `set_search_pattern`. Do **not** use `TextArea` search style.

### Footer (`app.rs`)

When Editor focused and `search_prompt` is `Some`, replace the Editor `FooterAction`s with:

- keys `/` or the live `/{pattern}`, label empty or `Search`
- `N` `Next`
- `ESC` `Cancel`

Keep F1 Help on the right if the `?` Help footer action would steal `?` — prefer showing `F1 Help` while searching. Compact strip may drop Buffer/Format (same as other epics).

`footer_status` can show `/{pattern}` instead of `NORMAL` while the prompt is open.

### Tests (`vim::tests` + one Editor TestBackend)

- `/foo` on `select foo from foo` from col 0 lands on the first `foo`; `n` the second; `N` back; another `n` wraps.
- Esc restores origin; `n` after Esc still uses `foo` if Enter had committed earlier; Esc-before-Enter does not create a pattern.
- Empty `/` Enter with a last pattern repeats it; with none, cursor stays.
- Smartcase: `/FOO` does not match `foo`; `/foo` matches `FOO`.
- `*` on `user_id` in `user_id, user, user_id` skips `user`, hits the second `user_id`.
- `/` then `?` does not leave Normal for Help (`captures_key`).
- `3n` skips two matches.
- Wrapped line: TestBackend `WordOrGlyph`, a match that wraps, `draw` does not panic; overlay paints at least one cell of the match.
- Existing `ciw`, `.`, `gcc`, Insert `?` / F1, Menu `/`, Favorites `/` unchanged.

---

## PR slices

Three stacked PRs off `origin/main`:

### PR 1 — Incremental `/` `n` `N`

- **Title:** `feat: wrap-safe query-editor search with / n N`
- **Branch:** `feat/vim-search` from `origin/main`
- **Dependencies:** none
- **Files:** `src/vim.rs`, `src/components/editor.rs` (`captures_key`, footer_status), `src/app.rs` (search footer), `CHANGELOG.md`
- **Behavior:** `/` prompt, incremental jump, Enter/Esc, `n`/`N` wrap, smartcase, counts. No match overlay yet (cursor is the mark). Never `set_search_pattern`.
- **Tests:** jump/wrap/Esc/empty-repeat/smartcase/`3n`/`captures_key` for `?` during prompt. `cargo test vim:: --all-features`.
- **Out of this PR:** `*`, match overlay, Help/README beyond CHANGELOG **Added**.

### PR 2 — Overlay + `*`

- **Title:** `feat: highlight search matches and star current ident`
- **Branch:** `feat/vim-search-star` from `feat/vim-search`
- **Dependencies:** PR 1
- **Files:** `src/components/editor.rs` (overlay), `src/vim.rs` (`*`), `CHANGELOG.md` if user-facing `*` needs its own **Added** (else keep PR 1’s bullet and extend it)
- **Behavior:** Paint matches; current vs others; visual-line wins. `*` whole-ident. Wrapped-line TestBackend does not panic.
- **Tests:** `*` bounds; overlay test with wrap; keyword magenta still present on a non-match keyword.
- **Out of this PR:** Help/README polish.

### PR 3 — Help / README

- **Title:** `docs: document query-editor / n N * search`
- **Branch:** `feat/vim-search-docs` from `feat/vim-search-star`
- **Dependencies:** PR 2
- **Files:** `README.md` (query-editor table), `src/popups/help.rs` (Vim block), tests in `help.rs`
- **Behavior:** Rows for `/`, `n`/`N`, `*`. Note literal + smartcase + `?` is Help. Editor Help Vim lines mention search. Compact footer / empty hint do not need `/`.
- **Tests:** Help contains `/` search copy and still `F1` / Insert `?`; not `set_search_pattern`; not `NavigateToObject`.
- **Out of this PR:** regex, `#`.

---

## Testing Plan

- Unit tests in `vim::tests` with existing `apply` / `apply_keys`. Do not drive search through arboard.
- Editor TestBackend only for wrap overlay (PR 2) and `captures_key` (PR 1).
- After each PR: `make ci`.
- Manual (`make dev`): `/select` on a wrapped CTE, `n`/`N`, Esc, `*`, F1 still Help, Insert `?` types `?`, F5 still runs.

No browser e2e.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres).

### Backend / API

Does not apply. Search is editor-local.

### Frontend / client

- Jump and `*` are unit-tested in `src/vim.rs`.
- Overlay wrap is TestBackend. Existing `cargo test --workspace --all-features` must pass (keywords, visual-line, completion `Ctrl+n`).

### End-to-end

Skip automated e2e. Manual smoke: `/` `n` `N` `*` `q` Tab F5 F8.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent. Do not silence clippy.

### Regressions

| Behavior | Guard |
| --- | --- |
| Keyword overlay | Still magenta; never `set_search_pattern`. |
| Insert `?` / F1 | Insert types `?`; F1 Help; Normal `?` Help except during prompt. |
| Insert `Ctrl+n` | Completion, not search. |
| Menu / Favorites `/` | Unchanged. |
| Sacred keys | `q` abort, Tab focus, F5 execute, F8 format. |
| `.` / `ciw` / `gcc` | Unchanged. |

Baseline: `make ci` on the branch before calling a PR done. `main` at `0.4.7-dry.5` is expected green (later `origin/main` if #13–#18 have landed).

---

## Implementation order

1. **PR 1 — `/` `n` `N`.** Prompt + jump + footer + CHANGELOG **Added**.
2. **PR 2 — Overlay + `*`.**
3. **PR 3 — Help / README.**

Do not commit, push, or open GitHub PRs until asked. Do not `gh issue create` for slices unless asked.

---

## Assumptions

- Literal + smartcase is enough for SQL identifiers and snippets; regex can reuse the same overlay later.
- Search is not a `Mode` so execute/focus chords stay App-owned; the prompt just cancels.
- Whole-ident `*` matches Vim `\<\>` well enough without a regex engine.

---

## Open questions

Leftovers only. Do not re-open sacred keys, Title Case chrome, `?` as Help, or “search only.”

- Regex `/` (same overlay).
- `#` backward `*`.
- Quote objects / `gcj` / `.` for `cw` (later Vim epic).
- `hlsearch` persist after `n` until a new edit (this plan keeps last-pattern highlight until Esc-from-empty or a new `/`).

---

## Changelog / release notes (when it ships)

Under `[Unreleased]` **Added**: in-buffer `/` `n` `N` `*` search in the query editor (literal, smartcase, wrap-safe highlight). Do not invent a cut number.
