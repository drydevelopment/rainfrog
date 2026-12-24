# Result-set tabs (one grid per SELECT)

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.4 via #26–#28 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-20 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#12](https://github.com/drydevelopment/rainfrog/issues/12) |
| **Crate** | `rainfrog` 0.4.7-dry.3 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.4](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.4). |

---

## Decisions (locked 2026-12-20)

| Topic | Decision |
| --- | --- |
| What gets a tab | A statement that produces a **result set** (SELECT / WITH / `RETURNING` / empty grid / `EXPLAIN` as today’s Results view). DML “n rows affected”, `StatementCompleted`, errors, and cancelled stay **Output-only** and must not replace an existing grid. |
| Append, never last-wins | Each new result set **appends** a tab and becomes the selected tab. F5, menu preview, and F9 all append. Previous tabs stay until closed or dropped by the cap. |
| F9 / script | Capture a tab **as each statement finishes**, not only when `progress.done`. Stop-on-first-error keeps tabs from earlier successful SELECTs. Stay on Output while the script runs; switch to Results if this run added at least one grid. |
| Output | Still `o` / `r` inside the data pane. Output is **not** a result tab. `Results \| Output` title row stays. |
| Tab chrome | Nested under Results only: a Query-style tab strip above the grid (Title Case, green reversed selected, click-to-select). Hidden when there are zero grids. Shown for a single grid so the label exists. |
| Switch / close | Data focused + Results view: `[` previous, `]` next, `x` close current. Mouse-up on the label (same hit-test idea as Query tabs). Do **not** use `Tab`, `h`/`j`/`k`/`l`, `q`, or execute keys. |
| Cap | 10 tabs. Drop the **oldest** when appending would exceed. No pin in this epic. |
| Focus after execute | Stay in the editor (today). Do not steal focus to Data. |
| History | Unchanged: F5 = one History entry; F9 = one History entry for the whole script. |
| Persistence | Tabs die with the process. |

---

## Overview

`0.4.7-dry.2` made run-current / run-buffer / Output work like a scratch console, then **threw away every grid except the last**. DataGrip does not do that. This epic is the missing Results chrome: one grid per result-producing statement, still one Output log.

Three PRs:

1. **Keep grids.** Store N result tabs. F5/menu Query that produces a grid appends instead of replacing. Tab strip + click + `[` / `]` / `x`.
2. **F9 fills tabs.** `ScriptProgress` records a tab per finished result set, not only `progress.done`.
3. **Cap and polish.** Max 10, oldest dropped, labels, footer/Help, tests, CHANGELOG.

Do not start EXPLAIN-as-plan (#13), export-all-tabs (#14), or in-place table edit.

---

## Background

### Last-result-wins is implemented, not accidental

`Data` holds one `data_state: DataState` (`src/components/data.rs`). `SettableDataTable::set_data_state` rebuilds `scrollable` and **overwrites** that enum.

In `App` (`src/app.rs`):

- `DbTaskResult::Finished` (F5 / single Query) calls `set_data_state` and `ShowDataResults`.
- `DbTaskResult::ScriptProgress` **appends Output** for every statement, but calls `set_data_state` **only when `progress.done`**. Intermediate SELECT grids are discarded. `has_rows` is `!rows.rows.is_empty()`, so a 0-row last statement never even flips to Results.

That matches the dry.2 lock: “Run buffer results: last result set. No result-set tabs.” This epic reverses that lock for grids only. Output and History stay as dry.2.

### Data pane chrome today

| Piece | Behavior |
| --- | --- |
| Title | `Results \| Output` (reversed = active). Script run shows `Output 2/5`. |
| View | `DataPaneView::{Results, Output}`. Keys `o` / `r` (`ShowDataOutput` / `ShowDataResults`). |
| Grid keys | `h`/`j`/`k`/`l` scroll, `g`/`G`/`0`/`$`, `{`/`}` page, `v`/`V` select, `y`/`Y` copy, `P` export, `F` fullscreen. |
| Output keys | `j`/`k`/`g`/`G` scroll the log. |
| Mouse | Scroll only. No tab hit-testing (Query pane has that; Data does not). |

`h`/`j`/`k`/`l` and `Tab` are taken. `[` / `]` and `x` are free in Data.

### DataGrip (what we take)

| Situation | DataGrip | This epic |
| --- | --- | --- |
| Several SELECTs in one run | Optional new Result tab per query | **Always** a new tab per result set |
| Next F5 / next script | Pin vs new-tab setting | **Always append** (no pin) |
| 0-row SELECT | Empty grid tab | Empty grid tab (`NoResults` as a tab, not a wipe) |
| INSERT/UPDATE | Output / affected rows, no grid tab | Output only; do not clobber grids |
| Error mid-script | Keep earlier result tabs | Same; error line in Output |
| Output vs Results | Separate | Already separate (`o` / `r`) |

We do **not** take DataGrip’s default of reusing one tab. That is last-result-wins.

---

## Goals

- After `SELECT 1; SELECT 2;` via F9, both grids exist and you can flip between them without re-running.
- After F5 of `SELECT 3`, that grid is a third tab; 1 and 2 remain.
- Output still logs every statement. DML and errors do not destroy grids.
- Click and `[` / `]` change the selected result tab. `x` closes it.
- At most 10 grids. Oldest dropped.
- Sacred keys stay: `q` / `Alt+q` abort, `Tab` / `Shift+Tab` focus, `F5` / `Ctrl+Enter` execute, `F8` format.

---

## Non-goals

- Pinning, split grids, compare two result sets side by side.
- Persisting tabs across restart.
- In-place table/data editor.
- EXPLAIN plan viewer (#13). Today’s `DataState::Explain` may live in a tab; no new plan UI.
- Export every tab at once (#14). `P` / yank still operate on the **selected** grid.
- Continuing a script after errors (still stop on first error).
- A fourth top-level pane or promoting Output into the result tab strip.
- Changing editor Vim, Query/History/Favorites tabs, or footer layout beyond Data hints.

---

## Design

### Model

In `src/components/data.rs` (or a small neighbor), replace the single live grid with:

```rust
struct ResultTab {
  label: String,          // truncated first line of SQL, Title Case chrome around it
  state: DataState,       // HasResults | NoResults | Explain
  scrollable: ScrollTable,
  // explain_scroll / widths when state is Explain
}

struct Data {
  tabs: Vec<ResultTab>,
  selected: usize,
  // existing: view, output_offset, transient Loading/Error overlay
}
```

`selected` is the grid `draw` and yank/export see. `data_state` as a standalone field goes away; `SettableDataTable` grows an append path.

**Append** when `set_data_state` would today land in `HasResults`, `NoResults` (0-row SELECT), or `Explain`.

**Do not append** (and do not overwrite tabs) for `RowsAffected`, `StatementCompleted`, `Error`, `Cancelled`, `Blank`, `Loading`. Those are Output + optional transient banner. Loading can be title/script_progress only.

**Label:** first line of the submitted SQL, whitespace collapsed, truncated (~24 columns), no `<>`. Fallback `Result N`.

### Capture points (`src/app.rs`)

| Event | Today | This epic |
| --- | --- | --- |
| `Finished` | `set_data_state` (replace) | `append_result_tab` if it is a grid; else Output only |
| `ScriptProgress` not done | log only | `append_result_tab` if that statement produced a grid |
| `ScriptProgress` done | `set_data_state` last statement | same append rule; already appended if it was a grid |
| Format / parse errors | `set_data_state(Err)` | Results error overlay or Output only; **tabs unchanged** |

Pass a SQL preview into the append helper so the tab has a label (today `last_submitted_sql` / `progress.sql`).

### Chrome

Keep `pane_title_line` (`Results | Output`). When `view == Results` and `tabs` is not empty, split the inner area:

```
┌ Results | Output ──────────────┐
│ Result 1  Result 2  SELECT id… │  <- Tabs, padding/divider matching Query tabs
│ (grid of selected tab)         │
└────────────────────────────────┘
```

Reuse `QUERY_TAB_PADDING_*` / hit-test style (`query_tab_at`) against the result-tab row. Mouse-up only. Rebuild titles in the same frame after a click.

Zero tabs: today’s blank/empty copy (`Run a statement to see rows.`).

### Keys (`src/action.rs`, `src/config.rs`, `.config/rainfrog_config.toml`)

New actions, Data-focus only, Results view:

| Action | Default | Notes |
| --- | --- | --- |
| `PrevResultTab` | `[` | Wrap. No-op if 0–1 tabs. |
| `NextResultTab` | `]` | Wrap. |
| `CloseResultTab` | `x` | Select neighbor (right, else left). Last close → blank Results. |

Do not bind `gt`/`gT` (editor `g` is vim). Do not bind `h`/`l`. Footer when Data + Results + `tabs.len() > 1`: `[` `]` plus `x` Close. Help lists them under Results.

Editor `/` stays blocked. Data `r`/`o` unchanged.

### Cap

On append, if `tabs.len() == 10`, remove index 0 first, then push, then `selected = tabs.len() - 1`. Adjust `selected` if we dropped a tab before it. No toast required; Output already recorded the dropped statement’s run.

### Memory

Each tab owns a full `Rows`. That is the same payload one grid already holds. Ten is a hard cap so a 200-statement script cannot unbounded-grow RAM. If a later cut needs pin, it is a child of #12, not this plan.

---

## PR slices

File as `type:slice` children of [#12](https://github.com/drydevelopment/rainfrog/issues/12). Branch each off `main` (or the parent PR once stacked). Merge commits bottom-up.

### PR 1 — Keep grids + tab chrome

- **Title:** `feat: keep result-set tabs instead of last-wins`
- **Dependencies:** none
- **Files:** `src/components/data.rs`, `src/app.rs`, `src/action.rs`, `src/config.rs`, `.config/rainfrog_config.toml`, `src/popups/help.rs`, tests in `data.rs` / `app.rs`
- **Behavior:** F5 and menu `Action::Query` append a grid tab. Strip + click + `[` `]` `x`. One tab looks like today plus a label. DML/error does not wipe tabs.
- **Tests:** two F5 SELECTs → two tabs, selected is the latest; click/hit-test selects the other; `x` closes; INSERT after SELECT leaves the SELECT grid; yank/export still use the selected grid.
- **Out of this PR:** F9 multi-tab (still last-wins for scripts), cap.

### PR 2 — F9 fills tabs

- **Title:** `feat: one result tab per SELECT in a buffer run`
- **Dependencies:** PR 1
- **Files:** `src/app.rs` (`ScriptProgress` loop), `src/components/data.rs` as needed
- **Behavior:** each finished script statement that produces a grid appends a tab. Stop-on-error keeps earlier tabs. Output + `script_progress` unchanged. Switch to Results at the end if any tab was added this run (including 0-row SELECTs).
- **Tests:** `SELECT 1; SELECT 2;` → two new tabs; `SELECT 1; SELECT bad;` → one tab + error in Output; DML-only script → no new tabs, previous grids remain.
- **Out of this PR:** cap (unbounded until PR 3 except by RAM).

### PR 3 — Cap, labels, changelog

- **Title:** `feat: cap result tabs at 10 and polish labels`
- **Dependencies:** PR 2
- **Files:** `src/components/data.rs`, footer/Help if PR 1 left copy rough, `CHANGELOG.md`, README data-pane keys if documented
- **Behavior:** 11th append drops oldest. Labels from SQL preview. Footer/Help copy settled.
- **Tests:** append 11 grids → 10 remain, oldest gone, selected is the new one; 0-row SELECT still a tab; CHANGELOG `[Unreleased]`.
- **Out of this PR:** pin, persist, EXPLAIN plan UI, export-all.

---

## Testing Plan

- Unit tests next to existing `data.rs` / `app.rs` helpers (construct `Data`, `set_data_state` / append, inspect tab count and selected `Rows`). Do not require a live DB for tab bookkeeping.
- Script-progress tests can feed `DbTaskResult::ScriptProgress` if that is already injectable; otherwise test the append helper with a sequence of `Rows`.
- Mouse: same style as `query_tab_at_*` / `clicking_query_tabs_focuses_the_clicked_tab`, against the **result** tab row, not Query tabs.
- After each PR: `make ci` (fmt, clippy `-D warnings`, `cargo test --workspace --all-features`).
- Manual (`make dev`): F5 two SELECTs; F9 a 3-SELECT buffer; click and `[` `]`; `x`; INSERT after a SELECT; confirm Output still has the log; confirm editor `q` / Tab / F5 / F8 untouched.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres).

### Backend / API

Does not apply. Persistence is process-local; the “model” is `Data` in `src/components/data.rs`.

### Frontend / client

- New tab bookkeeping (append, select, close, hit-test) is unit-tested next to `data.rs` with `TestBackend`. No live DB.
- Cover: two F5 grids → two tabs (selected is latest); DML/error after a SELECT does not drop the grid; 0-row SELECT is a tab; `[` / `]` wrap; `x` closes to the right neighbor else left; click selects; yank/export still read the selected grid.
- Existing `cargo test --workspace --all-features` must pass (includes Data draw/yank/error tests that currently assume a single `data_state`).

### End-to-end

Skip automated e2e. There is none. Manual smoke: `make dev`, F5 two SELECTs, F9 a 3-SELECT buffer, click and `[` `]` `x`, INSERT after SELECT, Output `o` / `r`.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent (`.rustfmt.toml`). Do not silence clippy.
- Match surrounding Data/App/config patterns (Query tab padding/hit-test, Data keybindings in `.config/rainfrog_config.toml`).

### Regressions

Most likely to break, and how this plan guards them:

| Behavior | Guard |
| --- | --- |
| F9 last-wins | PR 2 appends on every `ScriptProgress`, not only `progress.done`. Output logging and stop-on-first-error stay. |
| Data `h`/`j`/`k`/`l` scroll, `o`/`r` views, `y`/`Y` yank, `P` export, `F` fullscreen | New keys are `[` `]` `x` only. Existing Data key tests still pass. |
| Query tab click, Tab/Shift+Tab focus, `q` abort, F5/Ctrl+Enter execute, F8 format | Untouched. `clicking_query_tabs_focuses_the_clicked_tab` and default-keybinding tests still pass. |
| Output log + `Results \| Output` title | Overlay/DML does not replace that chrome. `output_log_colors_*` / `script_progress_appears_*` still pass. |
| Loading/error/cancel copy | Transient overlay; tabs stay. Error-copy test still finds the cause string. |

Baseline: run `make ci` on this branch before calling a PR done. Tell new failures apart from any that already exist on `main` (`c782278`, v0.4.7-dry.3). `main` is expected green.

---

## Implementation order

1. **PR 1 — Keep grids + tab chrome.** Model (`Vec<ResultTab>` + overlay), F5/menu append, strip + click + `[` `]` `x`, Help/footer, tests, CHANGELOG `[Unreleased]`.
2. **PR 2 — F9 fills tabs.** `ScriptProgress` appends a tab per finished grid, not only `progress.done`.
3. **PR 3 — Cap, SQL labels, polish** (this kickoff). Max 10 drop oldest; labels from SQL preview; README keys.

PR 1 internal order: append vs overlay in `data.rs` → draw strip → mouse hit-test → actions/config/footer/Help → tests → CHANGELOG → `make ci`.

Kickoff (2026-12-20): implement PR 1 on `feat/result-set-tabs` off `main`. Commit the plan, then the PR 1 code. Push / open PR only when asked.

---

## Verification

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features --workspace -- -D warnings
cargo test --workspace --all-features
```

Or `make ci` (same three). No browser e2e. Smoke: `make dev`.

Filter: `cargo test data:: --all-features` and `cargo test vim:: --all-features` as needed. `cargo test --lib` fails (binary crate).

---

## Assumptions (was: open questions)

- **Cap 10** stays. If a 50k-row grid × 10 is too fat in practice, change the number in PR 3. Do not add pin.
- **0-row SELECT is a tab** (`NoResults`). Matches DataGrip and the locked “result set” rule. Narrowing the append predicate later is a one-line change, not a new epic.

---

## Changelog / release notes (when it ships)

Under `[Unreleased]` **Added** in PR 1: result-set tabs in the Data pane (F5/menu Query appends a grid; Output stays `o` / `r`; `[` `]` `x` and click). PR 2 **Changed**: F9 no longer last-result-wins for grids. PR 3 **Changed**: cap 10, SQL labels.
