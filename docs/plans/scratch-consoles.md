# Multiple scratch consoles

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.6 via #41–#43 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-21 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#16](https://github.com/drydevelopment/rainfrog/issues/16) |
| **Crate** | `rainfrog` 0.4.7-dry.5 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.6](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.6). |

---

## Decisions (locked 2026-12-21)

| Topic | Decision |
| --- | --- |
| What a console is | An independent Query **editor buffer**: `TextArea` + Vim state + cursor + pending F8 undo group + last-run SQL. Not a Neovim session, not a `.sql` file on disk, not a second connection ([#18](https://github.com/drydevelopment/rainfrog/issues/18)). |
| Chrome | Nested tab strip **inside** the Query editor (Title Case labels, green reversed selected, click-to-select). `Query \| History \| Favorites` stays the pane tabs. Strip is **hidden while there is one console** so today’s layout is unchanged until the user creates a second. |
| Default names | `Scratch 1`, `Scratch 2`, … Title Case. Rename is unique among open consoles (NameFavorite-style sanitization: letters, digits, `_`, `-`). |
| Create / close / switch | **F2** opens a List popup `Consoles` (same family as ExecuteChooser). `j`/`k` move, Enter selects, `n` new, `x` close, `r` rename. Click the strip to switch when it is visible. Cannot close the last console (stay on that buffer). New console is empty, Normal mode, becomes selected. |
| Keys we do not steal | `Tab` / `Shift+Tab` still cycle **panes** (Editor Tab is hardcoded in `transition_vim_state` for non-Insert). `q` / `Alt+q` abort, Normal `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, F5 / `Ctrl+Enter` execute, F8 format, Insert `Ctrl+u` grouped format undo. In-buffer `/` `n` `N` `*` stays blocked. Do not bind `gt`/`gT`, Editor `[` / `]` / `x`, or Data `[` / `]` / `x`. F2 stays off the 50-column empty-editor hint (`F5` / `F9` / `F8` must remain). |
| History | **Shared.** One History pane. F5 = one entry; F9 = one script entry. History `I` loads into the **current** console (today’s `QueryToEditor` overwrite). Do not spawn a console per replay. |
| Favorites | **Shared.** Disk files under the existing favorites dir. Favorites `I` loads into the **current** console. `Ctrl+f` still names a favorite from the current console’s text. |
| Last-run | Each console stores `last_submitted_sql` (what that buffer last sent: filled SQL after Parameters). Results, Output, and the 10 result-set tabs stay **process-global** this epic (do not rewrite `Data`). |
| Persistence | Consoles **die with the process** (like result tabs). Favorites remain the disk path. No workspace restore. |
| Cap | 10 consoles. **Refuse** New at the cap (error overlay / Output line); do **not** drop the oldest — these are user buffers, not append-on-execute grids. |
| Focus after new/switch | Stay in the Editor. Dismiss completion on switch. F5 / F9 / F7 / F8 / F6 / Parameters apply to the **current** console only. Menu preview still overwrites the current console and runs (today). |

Product owner: Doug Yoder. When DataGrip, Neovim, and upstream disagree, DataGrip-in-the-TUI wins. Sacred keys and Title Case chrome stay locked (do not re-open them).

---

## Overview

Rainfrog has one Query editor (`Editor` owns a single `TextArea` + `Vim` in `src/components/editor.rs`). History `I`, Favorites `I`, menu preview, and F6 all send `Action::QueryToEditor` and **replace** that buffer. DataGrip’s many query consoles are the daily-driver gap: keep a `users` scratch and an `orders` scratch without copy-paste through Favorites.

This epic is DataGrip query consoles in the TUI: several in-memory editor buffers under Query, switched with a nested strip and an F2 chooser, without turning rainfrog into a Neovim session manager or rewriting Results.

Three stacked PRs off `origin/main` (independent of the #13 / #14 / #15 stacks):

1. **Buffers + switch + new + close.** Vec of consoles, F2 chooser, click strip when count > 1.
2. **Rename + last-run + cap.** Unique names, per-console last-run SQL, refuse New at 10.
3. **Chrome.** Help, README, CHANGELOG polish. Empty-editor hint unchanged.

Do not start per-console result tabs, session restore, or a second live connection.

---

## Background

### One buffer is implemented, not accidental

`Editor` (`src/components/editor.rs`) holds:

- `textarea: TextArea`
- `vim_state: Vim`
- `pending_format` / `format_undo_group` / `next_format_generation`
- completion UI state (catalog channels are connection-scoped and stay shared)

`App` (`src/app.rs`) treats Query as `Focus::Editor` in `QUERY_TABS` with History and Favorites. Click hit-test `query_tab_at` switches those **panes**, not buffers.

`Action::QueryToEditor(Vec<String>)` rebuilds the textarea (`TextArea::from(lines)` + `configure_textarea`). Callers:

| Origin | Key | Effect today |
| --- | --- | --- |
| History | `I` | Replace buffer, focus Editor |
| Favorites | `I` | Same |
| Menu preview | Enter on a table action | Replace buffer, run `Action::Query` (skips Parameters) |
| F6 external | `RequestExternalEditor` | Round-trip current lines |

F5 / F9 / F7 / F8 read `self.textarea` only. There is no list of buffers.

### Keys already taken

| Location | Taken | Free for this epic |
| --- | --- | --- |
| Editor config | F5–F9, F1/`?`, F6, Alt+1–5, Backtab, Alt+e, Ctrl+Space, Ctrl+Enter | **F2** (and F3/F4, unused — do not spend them) |
| Editor `transition_vim_state` | Tab (non-Insert) → `CycleFocusForwards`; Ctrl+f / Alt+f favorites | — |
| Editor Vim | `hjkl`, `[]`, `x`, `gt` unused but `g` is vim (`gg`/`gc`); `{`/`}` paragraphs | Do not steal |
| Data | `[` `]` `x` result tabs; `o`/`r` | Leave alone |
| PopUp | Ctrl+c, `?`, F1. No Tab, no `q` | F2 chooser can use `j`/`k`/`n`/`x`/`r` |

Empty-editor hint (`paint_empty_editor_hint`) is `F5 Run current · F9 Run buffer · F8 Format` (44 chars) on a 50-column TestBackend. F2 does **not** fit beside those three.

### DataGrip (what we take)

Database / query consoles: several editor tabs on one data source, independent text and caret, shared query history for that source, results usually attached to the console that ran. Persistence lives in the project; query history is a separate tool window.

Rainfrog match:

- Many consoles, one connection (this process).
- Shared History / Favorites (History is already the session log; Favorites are already disk).
- **Not** matching this epic: per-console result isolation (would rewrite `Data`’s global cap-10 strip from [#12](https://github.com/drydevelopment/rainfrog/issues/12)). Last-run SQL on the console is the association we store; grids stay global.
- **Not** matching: restore consoles after quit (issue non-goal).

Neovim buffers/`gt` are muscle memory, not the product. DataGrip-in-the-TUI wins: named consoles, F2 chooser, click strip, no `gt`.

---

## Goals / Non-goals

**Goals**

- Create, close, rename, and switch scratch consoles without leaving the Query pane.
- Each console keeps its own text, cursor, Vim mode, F8 undo group, and last-run SQL.
- History and Favorites stay shared; `I` loads into the current console.
- Sacred keys and Title Case chrome stay. Tab still cycles panes.

**Non-goals**

- Workspace / session restore across process restarts.
- Per-console result-set tabs or a second Output log.
- A second live database connection ([#18](https://github.com/drydevelopment/rainfrog/issues/18)).
- Neovim buffer/tabpage emulation (`gt`/`gT`, `:bnext`, marks, named registers).
- Binding consoles to `.sql` files on disk (Favorites already exist).
- Changing result-tab cap, Parameters last-values map (stays process-wide), or menu-preview skip-Parameters.
- Stealing Editor `x` / `[` / `]` or Data result-tab keys.

---

## Design

### Model

Inside `Editor` (not a new `Focus` variant):

```text
struct Console {
  id: u64,
  name: String,                 // "Scratch 1"
  textarea: TextArea,
  vim_state: Vim,
  pending_format: Option<…>,
  format_undo_group: Option<…>,
  last_submitted_sql: String,
}

Editor {
  consoles: Vec<Console>,       // len 1..=10
  selected: usize,
  // shared: command_tx, config, completion channels, next_format_generation
}
```

Start with one `Scratch 1`. Methods that today use `self.textarea` go through `self.current_mut()`. Completion catalog stays shared; **dismiss** the dropdown on switch. `next_format_generation` can stay on `Editor` (monotonic) so in-flight F8 for console A cannot apply to B (snapshot still compared to A’s `pending_format`).

`QueryToEditor` replaces **current** console lines and re-applies wrap (`configure_textarea`), same as today.

### Nested strip

When `consoles.len() > 1` and `Focus::Editor`, `Editor::draw` splits a 1-row `Tabs` strip above the textarea (Query-style padding/divider, Title Case names, green reversed selected). Mouse-up hit-test in `Editor` (same idea as `result_tab_at`). Hidden at count 1 so `empty_editor_shows_run_hint` (50×6 TestBackend) is unchanged.

Do not put console names on the `Query | History | Favorites` row.

### F2 chooser

`Action::ShowConsoleChooser` → `src/popups/consoles.rs`, `PopUpKind::List`, title `" Consoles "`.

| Key | Action |
| --- | --- |
| `j`/`k`, Up/Down | Move |
| Enter | Select that console, close popup, Editor focused |
| `n` | New empty `Scratch N` (next free number), select it, close. At cap 10: stay open, no-op or payload that App turns into a short error |
| `x` | Close the highlighted console (not the last). Select right neighbor else left |
| `r` | Rename highlighted (second popup or inline field). Unique among consoles |
| Esc | Cancel, Editor focused |

`q` is **not** abort here (PopUp keymap has no `q`); do not bind it in this list so a future text field is safe. Footer of the popup: `N new  X close  R rename  ENTER select  ESC cancel`.

F2 is `[keybindings.Editor]` only. Insert mode: F-keys still reach App/Editor (not a printable). Help documents F2; compact Editor footer does not.

### Last-run

When App records `last_submitted_sql` / `add_to_history` from F5 / F9 / F7 (filled SQL after Parameters), also set the **current** console’s `last_submitted_sql`. Switching consoles does not change History, Output, or result tabs. Optional later: dim marker on the strip — out of PR 1.

### Cap

`MAX_CONSOLES = 10`. New at cap → do not create; surface a sentence-case error (`Too many consoles (10). Close one first.`) via existing `set_data_state(Err)` or Output — pick Output so we do not clobber grids. Tests lock refuse-not-drop.

---

## PR slices

Stacked off `origin/main`. Merge commits bottom-up. Child `--base` is the parent branch. Do not file `type:slice` issues unless asked. Do not stack on `feat/parameters-*` or EXPLAIN/export branches.

### PR 1 — Buffers + F2 + click

- **Title:** `feat: switch between scratch consoles`
- **Branch:** `feat/scratch-consoles` from `origin/main`
- **Dependencies:** none
- **Files:** `src/components/editor.rs`, `src/action.rs`, `src/app.rs` as needed, `src/popups/consoles.rs` (new), `src/popups/mod.rs`, `.config/rainfrog_config.toml`, `src/config.rs` if defaults merge, `CHANGELOG.md`
- **Behavior:** `Editor` holds `Vec<Console>` (start at one `Scratch 1`). F2 chooser: switch / new / close (not last). Nested strip + click when count > 1. F5/F9/F8/F6/Vim use the current console. `QueryToEditor` still overwrites current. One console: no strip, today’s layout.
- **Tests:** new console increments count and selects it; switch restores text + cursor + Vim mode; close last is a no-op; close current selects neighbor; `QueryToEditor` does not create a console; `empty_editor_shows_run_hint` still sees F5 and not F2; Tab non-Insert still `CycleFocusForwards`.
- **Out of this PR:** rename, last-run field, cap 10, README.

### PR 2 — Rename, last-run, cap

- **Title:** `feat: rename scratch consoles and cap at 10`
- **Branch:** `feat/scratch-rename` stacked on `feat/scratch-consoles`
- **Dependencies:** PR 1
- **Files:** chooser + NameFavorite-style rename, `Editor` last-run write from App execute path, cap, `CHANGELOG.md`
- **Behavior:** `r` in the chooser renames (unique, sanitized). Current console records filled last-run SQL when a query/script actually submits. 11th New is refused (not drop-oldest).
- **Tests:** rename collision rejected; two consoles keep independent last-run strings; New at 10 does not drop Scratch 1; History `I` still overwrites current only.
- **Out of this PR:** README / Help.

### PR 3 — Chrome

- **Title:** `feat: document scratch consoles`
- **Branch:** `feat/scratch-docs` stacked on `feat/scratch-rename`
- **Dependencies:** PR 2
- **Files:** `README.md` (query-editor table: F2), `src/popups/help.rs` (static Editor note, same pattern as Parameters / Data Export), `CHANGELOG.md` as needed
- **Behavior:** Help describes consoles: F2 chooser, click strip when more than one, History/Favorites shared, no session restore. Footer / empty-editor hint unchanged (F5 / F9 / F8 stay).
- **Tests:** Help mentions Consoles / F2 and still mentions F5 / Run current. `empty_editor_shows_run_hint` still has no F2.
- **Out of this PR:** persist-to-disk, per-console Results.

---

## Testing Plan

- Unit tests next to `editor.rs` / `popups/consoles.rs` (construct `Editor`, F2 payload, switch, close, cap). No live DB.
- Cover: start at one console; new → two, strip logic (count > 1); switch restores lines + cursor + `Mode`; close last no-op; `QueryToEditor` current only; Tab still pane-cycle; empty hint F5/F9/F8 without F2; rename unique; New at 10 refused.
- Mouse: hit-test the console strip, not `query_tab_at` (Query/History/Favorites). Same mouse-up-only rule as result tabs.
- After each PR: `make ci` (fmt, clippy `-D warnings`, `cargo test --workspace --all-features`).
- Manual (`make dev`): F2 new, type in Scratch 2, switch back, F5 still runs Scratch 1; History `I` lands in current; F8 / Insert Ctrl+u / Tab / `q` unchanged.

No browser e2e. TestBackend for the strip and the empty-editor hint.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres).

### Backend / API

Does not apply. Consoles are editor state. Execution stays `start_query` / `start_script` on the current connection.

### Frontend / client

- Console bookkeeping is unit-tested (no live DB). TestBackend for strip / hint.
- Existing `cargo test --workspace --all-features` must pass (Query tab click, empty-editor hint, Vim, Parameters).

### End-to-end

Skip automated e2e. Manual smoke: `make dev`, F2 two consoles, F5 each, History `I`, Esc chooser, Vim/F8.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent (`.rustfmt.toml`). Do not silence clippy.
- Match ExecuteChooser / result-tab hit-test / NameFavorite sanitization.

### Regressions

| Behavior | Guard |
| --- | --- |
| One console looks like today | Strip hidden at count 1; `empty_editor_shows_run_hint`. |
| Tab pane cycle | Non-Insert Tab still `CycleFocusForwards`; no Tab in `[keybindings.Editor]` for consoles. |
| Sacred keys / in-buffer search | Untouched. `/` `n` `N` `*` stay blocked. |
| Data `[` `]` `x` | Not rebound. Console close is F2 + `x` **inside the popup**. |
| F5 / F9 / F8 / F6 | Operate on `current()` only. |
| History / Favorites `I` | Still `QueryToEditor` into current; no extra console. |
| Result tabs / cap 10 / Output | Untouched. |
| Parameters | Still current SQL; last-values map stays process-wide. |

Baseline: `make ci` on the branch before calling a PR done. `main` at `0.4.7-dry.5` is expected green.

---

## Implementation order

1. **PR 1 — Buffers + F2.** Model, chooser, strip when count > 1, CHANGELOG `[Unreleased]` **Added**.
2. **PR 2 — Rename + last-run + cap.** Unique names, last-run SQL, refuse New at 10. **Changed** or extra **Added** as needed.
3. **PR 3 — README / Help.** Footer unchanged; F2 lives in Help.

Do not commit, push, or open GitHub PRs until asked. Do not `gh issue create` for slices unless asked.

---

## Assumptions

- F2 is free in Editor config and is reliable on macOS (unlike Option+letter glyphs). Chooser `n`/`x`/`r` only run while `Focus::PopUp`.
- Hiding the strip at one console is better than result-tabs-always-visible: the Query pane is already crowded (`Query \| History \| Favorites`).
- Refusing New at 10 is safer than drop-oldest (user text, not execute-append grids).
- Shared Results this epic is a scope cut, not a DataGrip rejection; per-console grids can be a later child of #16 or #12.
- Menu preview overwrite is pre-existing; fixing it is not this epic.
- Completion catalog is per connection, not per console.

---

## Open questions

Leftovers only. Do not re-open sacred keys, Title Case, F2, or shared History/Favorites.

- Persist consoles across restart (issue non-goal; skip unless someone asks).
- Per-console result-set tabs / Output.
- History `I` / Favorites `I` opening a **new** console instead of overwrite.
- Menu preview in a disposable console so it cannot clobber a scratch.
- Cap other than 10.

---

## Changelog / release notes (when it ships)

Under `[Unreleased]`. Do not invent a cut number.

- PR 1 **Added:** F2 scratch consoles (switch / new / close); nested strip when more than one.
- PR 2 **Added** or **Changed:** rename; last-run remembered per console; cap 10 (refuse New).
- PR 3 folds README / Help; skip an extra Added unless PR 1/2 wording is incomplete.
