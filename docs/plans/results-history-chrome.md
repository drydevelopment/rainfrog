# Results, Output, and History chrome

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.8 via #62 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-23 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | No GitHub epic. Shipped as [#62](https://github.com/drydevelopment/rainfrog/pull/62). |
| **Crate** | `rainfrog` 0.4.7-dry.7 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.8](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.8). |

---

## Decisions (locked 2026-12-23)

| Topic | Decision |
| --- | --- |
| Result tab order | **Chronological left-to-right.** Newest stays at the end. Prepending would reverse an F9 script (`SELECT 1; SELECT 2; SELECT 3;` must stay 1 then 2 then 3). Cap 10 still drops index 0. `[` `]` `x` and click-to-select stay. |
| Overflow | **Scroll the strip, do not reverse it.** Visible window always includes `selected`. Expand left first so the newest tab is the rightmost visible tab. `‹` / `›` when tabs are hidden; click selects the first hidden tab on that side. After F5/F9 append, the window follows the new tab. |
| Results \| Output | **Clickable on the first mouse-up**, even when Data is not focused. Same rule for nested result tabs **and** result-grid cells. `o` / `r` stay. Clicking Output log still only focuses Data. |
| History layout | **Horizontal split:** compact list on the left (timestamp + short preview), formatted SQL on the right. Both panes keep full History height (Query pane is 45% by default). Favorites stays a one-line list. |
| History format | **Display-only `sqlformat`** with the user’s `[formatter]` indent/uppercase options (not the async command engine). Stored `query_lines` are unchanged. Keyword paint reuses `classify_sql_line` extracted from the editor (overlay, not `set_search_pattern`). |
| History actions | `y` copy, `I` into the current console (`QueryToEditor` + `FocusEditor`, no new scratch), Enter / F5 / Ctrl+Enter run. Use formatted preview text when format succeeds, else stored SQL. One sqlparser statement → `Action::Query`; more than one → `Action::QueryScript`. ConfirmQuery / ConfirmScript still apply. Parameters skipped (History already stores substituted SQL). Re-run prepends a new History entry. |
| History keys | New bindable `SubmitHistoryQuery` on History only. Do **not** bind `SubmitEditorQuery` on History. List always owns `j`/`k`/`g`/`G`. No extra Focus variant for the SQL pane. |
| Sacred keys | Do not steal `q` / `Alt+q`, Tab / Shift+Tab, editor F5/Ctrl+Enter/F8, Data `P` `y` `Y` `o` `r` `[` `]` `x`. History `j` `k` `g` `G` `y` `I` `D` stay. |
| `--url` → Connections | Match `--url` / `DATABASE_URL` to a unique `[db]` profile (host + port + database + username; unique host + port + database fallback). Set `connection_name` so the row gets `●`, the list index, and `rainfrog(name)` title. Do **not** steal startup focus onto Connections (Schema / Query stay default). Ambiguous matches (admin vs dyoder on the same RDS) stay unmatched. |
| Results click | **Click a cell to select it** (Cell mode), even from Editor. Click the `#` gutter to select the row. `v` / `V` / `y` stay. Do **not** copy on click (clipboard stays `y` / `Y`). |
| Row numbers | **1-based gutter column** `#` on every multi-cell grid. Chrome only: not in `y` row yank (unless the gutter cell is selected), not in `Y`, not in export. |

**Out:** pin/persist tabs, newest-left order, replace-vs-append setting, export-all-tabs, Favorites split, per-row History delete, Output as a result tab, in-place table editor, GitHub epic until asked.

---

## Overview

Four related chrome gaps after [#12](https://github.com/drydevelopment/rainfrog/issues/12):

1. **Clickable Data chrome.** `Results | Output` is a Block title, not a control. Nested result tabs require Data to already be focused, so a click from the editor focuses Data and does not select a tab.
2. **Visible selected result tab.** Labels are 24 columns; ratatui `Tabs` clips the right. After a few F5s the selected (newest) tab is the one most likely off-screen.
3. **History master-detail.** History is a 48-character one-liner. There is no full SQL, no format, no run-from-history.
4. **Named profile not selected on `--url` launch.** `rf wastebits-local` passes `--url`, so `resolve_driver` leaves `connection_name` unset. Connections highlights index 0 (`wastebits-admin-prod`) and the title is `rainfrog(5433/wastebits)` instead of `wastebits-local`.
5. **Results cells are not clickable.** Cell/row highlight is `v` / `V` only. The grid has no row numbers.

Four PRs, independent of the parameters-chrome stack, branched from `origin/main`.

---

## Background

### Result tabs append right and clip

[`push_result_tab`](../../src/components/data.rs) appends and selects the newest. [`draw`](../../src/components/data.rs) renders every label into one `Tabs` widget. There is no window or chevron. `result_tab_at` maps clicks from the left of the full strip.

### Results | Output is paint

[`pane_title_line`](../../src/components/data.rs) is ` 󰆼 Results | Output ALT + 3 (1 rows)` with reversed = active. Query / History / Favorites tabs hit-test on mouse-up in [`App::draw_layout`](../../src/app.rs). Data mouse handling in `Data::handle_mouse_events` returns immediately unless `Focus::Data`. Mouse-up is delivered to components **before** `draw_layout` focuses Data, so the first click from the editor is a no-op for title and tab hits.

### History is a truncated list

[`src/components/history.rs`](../../src/components/history.rs) shows `%H:%M:%S` plus a truncated first line. `I` overwrites the current console, `y` copies raw SQL, `D` clears all 50 entries. Keys are hardcoded in `handle_key_events`, not History TOML (except pane jumps). Footer is shared with Favorites: `I Edit  Y Copy  D Delete`.

### `--url` never names the live profile

[`resolve_driver`](../../src/main.rs) always sets `args.connection_name = None`, then the `--url` / `DATABASE_URL` arm never matches against `[db]`. The stdin picker is the only path that sets the name. [`App::run`](../../src/app.rs) copies that into `AppState.connection_name` (the `●` marker and window title) and never calls `focus_connections` / `select_current_connection`, so `connection_index` stays 0. `rf name` always uses `--url`, so launching a specific profile highlights the first sorted row.

---

## Goals / Non-goals

**Goals**

- Click `Results` or `Output` (including from Editor) switches the Data view and focuses Data.
- Click a result-tab label from Editor selects that tab in one mouse-up.
- The selected result tab is always in the visible strip; chevrons page hidden tabs.
- History is list + formatted SQL; Enter / F5 / Ctrl+Enter runs the selected entry.
- `--url` / `DATABASE_URL` that uniquely matches a `[db]` profile marks that Connections row and titles the window with the profile name.
- Click a Results cell (including from Editor) selects it; click `#` selects the row; `y` copies.
- Multi-cell Results grids show a 1-based row-number gutter.

**Non-goals**

- Newest-left tab order, pin, persist, Favorites split, Output as a result tab.
- Command-engine formatting in the History preview.
- A new Focus for the History SQL pane.

---

## Design

### PR 1 — Clickable Data chrome

Store hit rects while drawing (same idea as `tab_strip`): icon + `Results` → Results; `Output` / `Output 2/5` → Output. Pipe, `ALT + 3`, and `(N rows)` are not targets.

`Data::handle_mouse_events` handles those rects **and** the result-tab strip even when Data is unfocused. Scroll still requires focus. View/tab changes apply in the handler; return `Action::FocusData` when the pane was unfocused.

Do not duplicate Query-tab logic in `App::draw_layout`.

### PR 2 — Visible selected result tab

Compute `tab_window: (start, end)` from inner width + unicode label widths + padding/divider. Render only the visible titles, with `‹ ` prefix if `start > 0` and ` ›` suffix if `end < len`. `result_tab_at` maps against visible titles, offset by `start`. Chevron columns are not tab indices; they select the first hidden tab on that side.

### PR 3 — History split

Split `History::draw` horizontally: list `Constraint::Length(40)`, SQL `Fill(1)`. Empty state: dim `No history yet.` in the detail pane. Preview uses `sqlformat` via [`src/formatter.rs`](../../src/formatter.rs). Keyword overlay from extracted [`src/sql_style.rs`](../../src/sql_style.rs).

`Action::SubmitHistoryQuery` bound on History: `"<Enter>"`, `"<F5>"`, `"<Ctrl-enter>"`. History `update` sends `Query` or `QueryScript`. Footer for History (not Favorites): `ENTER Run  I Edit  Y Copy  D Clear`.

### PR 4 — Select the matching `[db]` profile on `--url`

Parse host / port / database / username from the URL (ignore password and query, treat `postgres` and `postgresql` as the same driver, default omitted ports). Prefer a unique host+port+database+username hit so `wastebits-admin-prod` and `wastebits-dyoder-prod` on the same RDS stay distinct. If that is 0 or many, accept a unique host+port+database hit. Raw `connection_string` rows match on the trimmed URL or the same parsed parts. Ambiguous or unmatched URLs leave `connection_name` unset.

After config is registered, `Menu::select_current_connection` sets `connection_index` without changing `MenuFocus`. Startup must not jump to Connections the way F4 / in-app switch does.

### PR 5 — Clickable Results cells and row numbers

`ScrollTable` keeps an independent cursor (`cursor_row` / `cursor_col`) so a click highlights in place instead of jumping that row to the top. `j`/`k` move the cursor and scroll only to keep it visible. Horizontal `h`/`l` stay pixel scroll; `w`/`e`/`b`/`0`/`$` move the cursor column (`0` lands on the first data column, not `#`).

Mouse-up on a data cell enters Cell mode; mouse-up on the `#` gutter enters Row mode. Same unfocused-first-click rule as Results | Output. `y` copies the selected cell, row, or gutter number. `Y` and export omit the gutter.

Prepend a `#` column (width = digits of row count + 1, min 2) painted with `theme.line_number`. Single-cell paragraph results stay a paragraph (no gutter).

---

## PR slices

1. **Clickable Data chrome** — Results | Output hit-test + first-click result tabs. Files: `src/components/data.rs`, tests, README one-liner.
2. **Visible selected result tab** — window + chevrons + hit-test offset. Same file, CHANGELOG Changed.
3. **History split** — draw/keys/format/run, extract `classify_sql_line`, footer/Help/README/CHANGELOG Added.
4. **`--url` selects the matching profile** — match `[db]`, set `connection_name`, select the Connections row, CHANGELOG Fixed.
5. **Clickable Results cells + row numbers** — cursor, gutter, hit-test, Help/README/CHANGELOG Added.

---

## Testing Plan

TestBackend unit tests. No HTTP/e2e.

- Click `Results` / `Output` glyphs from Editor focus switches view and returns `FocusData`.
- Click a result-tab label from Editor selects that tab in one event.
- Click `(1 rows)` does not toggle view.
- Eleventh append still drops oldest; window after append includes the newest.
- Click column 0 on a shifted window selects the visible tab, not tab 0; chevron column does not select a tab index.
- History split renders formatted SQL; Enter / `SubmitHistoryQuery` emits `Query` or `QueryScript`; `I` still `QueryToEditor`; Favorites footer unchanged.
- `--url` for `wastebits-local` matches that profile; admin vs dyoder on the same host need username; ambiguous host+port+db returns none; `select_current_connection` moves the list index without focusing Connections.
- Click a unique cell from Editor selects it and `y` copies that value; click `#` selects the row; gutter is absent from `Y` / export.

Manual: `make dev`, F5 five short SELECTs on a ~100-col terminal, click Results/Output from the editor, History `j` then Enter / `I` / `y`, `rf wastebits-local` shows `● wastebits-local` (not the first Connections row) and title `rainfrog(wastebits-local)`.

---

## Quality bar

`cargo fmt --all --check`

`cargo clippy --all-targets --all-features --workspace -- -D warnings`

`cargo test --workspace --all-features`

Sacred keys unchanged. Compact footer does not grow Commands / F11. Empty-editor hint stays `F5 Run current · F9 Run buffer · F8 Format`.

---

## Assumptions

- Block titles sit on `area.y` starting at `area.x + 1` (left border). Tests lock this against TestBackend.
- History preview always uses `sqlformat`, even when `[formatter] engine = "command"`.
- `ListState::offset` is public in ratatui 0.30 for click-to-select.

---

## Changelog notes

`[Unreleased]` **Added:** clickable Results | Output; History split with formatted SQL and Run.

`[Unreleased]` **Changed:** result-tab strip keeps the selected tab visible with overflow chevrons.

`[Unreleased]` **Fixed:** Connections marks the `[db]` profile that matches `--url` / `DATABASE_URL` instead of highlighting the first row.

`[Unreleased]` **Added:** click a Results cell to select it; `#` row-number gutter.
