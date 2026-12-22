# Export results (CSV, JSON, clipboard)

| Field | Value |
| --- | --- |
| **Status** | In progress (PR 2) |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-21 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#14](https://github.com/drydevelopment/rainfrog/issues/14) |
| **Crate** | `rainfrog` 0.4.7-dry.5 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Next user-facing cut after this epic lands (expected `0.4.7-dry.6`, or later if [#13](https://github.com/drydevelopment/rainfrog/issues/13) ships first) via `make fork-release`. |

---

## Decisions (locked 2026-12-21)

| Topic | Decision |
| --- | --- |
| Target | **Selected result tab only** (`HasResults` grid). No export-all-tabs, zip, or folder of every tab. Explain text / `NoResults` / overlays: `P` stays a no-op. |
| `P` | Opens a **format chooser** (CSV / JSON) then writes a file. Do not steal `P`. Lowercase `p` stays unbound. |
| Destination | File only, in `RAINFROG_EXPORT` / Downloads (`get_export_dir()`). No in-TUI path picker. No clipboard destination on `P`. |
| Clipboard | **`y` / `Y` stay as they are.** `y` copies the selection (or error overlay text). `Y` copies the whole grid as today’s aligned table (with confirm). Not CSV/JSON. |
| Headers | On by default. Toggle in the chooser (`h`). CSV: skip the header row when off. JSON: objects with column keys when on; array of arrays when off. |
| JSON shape | Array of objects (headers on) or array of arrays (headers off). Values are the **displayed cell strings**. Do not infer JSON `null` / numbers from `type_name`. Duplicate column names: last key wins. |
| Confirm | Write is still **on the UI thread** (can freeze). Confirm only when row count **≥ 10_000**. Below that, Enter on the chooser writes immediately. Existing “Exporting…” popup stays for the write. Background worker is out. |
| Filename | `rainfrog_export_{n}_rows_{unix}.{csv\|json}` in `get_export_dir()`. Create the directory if missing. |
| Sacred keys / Title Case | Unchanged. `q` / `Alt+q` abort, Normal `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, `Tab` / `Shift+Tab` focus, `F5` / `Ctrl+Enter` execute, `F8` format, Insert `Ctrl+u` grouped format undo. In-buffer `/` `n` `N` `*` stays blocked. Title Case chrome is locked. Chooser title: `Export`. |

Product owner: Doug Yoder. When DataGrip, Neovim, and upstream disagree, DataGrip-in-the-TUI wins.

---

## Overview

[#12](https://github.com/drydevelopment/rainfrog/issues/12) shipped result-set tabs. `P` already dumps the **selected** grid as CSV with headers, blocking, after a Y/N confirm that fires even for one row. `y` / `Y` already copy selection / all to the clipboard. What is missing for a daily-driver dump is **JSON** and a **headers off** path, without turning `P` into a file picker or a second Data key.

Three stacked PRs off `main`:

1. **Chooser + JSON.** `P` picks CSV or JSON (headers on). Same confirm-always + blocking write. Extension follows format.
2. **Headers + threshold.** `h` toggles headers (default on). Confirm only at ≥ 10_000 rows.
3. **Chrome.** README / Help / CHANGELOG. Footer still `P Export`.

Do not start Excel, SQL INSERT, Output-as-spreadsheet, export-all-tabs, or async export.

---

## Background

### CSV dump already exists

`P` is hardcoded in `src/components/data.rs` `handle_key_events` (not a TOML binding). On a selected `HasResults` tab it sends `Action::RequestExportData(n)`.

`App` always opens `ConfirmExport` (`src/popups/confirm_export.rs`). `Y` sends `Action::ExportData(ExportFormat::CSV)` and shows `Exporting` (`src/popups/exporting.rs`). `N` / `Esc` returns focus to Data.

`Data::update` on `ExportData(_)` ignores the format enum (only `CSV` exists), writes via the `csv` crate to `get_export_dir()`, always including `header_to_vec`. Filename: `rainfrog_export_{n}_rows_{timestamp}.csv`. Overlay / non-grid tabs send `ExportDataFinished` with no file.

README `## exports` already warns that export is blocking and documents `RAINFROG_EXPORT`.

`ExportFormat` in `src/action.rs` is a one-variant enum ready to grow.

### Clipboard already exists

| Key | Behavior |
| --- | --- |
| `y` | `yank_visible`: cell / row / 1×1 paragraph / error overlay → `Action::CopyData` → arboard |
| `Y` | `RequestYankAll` → `ConfirmYank` (always) → `YankAll` → `TableForYank` (SQL + aligned `\|` table, headers on) |

That **is** “copy selection / all to clipboard.” This epic does not replace it with CSV/JSON on the clipboard.

### DataGrip (what we take)

| Situation | DataGrip | This epic |
| --- | --- | --- |
| Dump Data to File | Dialog: format, path, headers | `P` chooser: CSV / JSON, headers toggle, fixed export dir |
| Copy / Copy with Header | Separate from dump | Keep `y` / `Y` |
| Copy as JSON / INSERT | Extra copy actions | Out (clipboard stays visual) |
| Excel, SQL INSERT file | Dump formats | Out |
| Every result tab | Possible via multiple dumps | Out (selected tab only) |

We do **not** take DataGrip’s path picker or typed JSON (`null` / numbers). The grid stores `Vec<Vec<String>>`; SQL NULL is already the text `NULL`.

### Keys already taken in Data

Hardcoded: `F` fullscreen, `P` export, `hjkl` / `e`/`w`/`b` / `g`/`G` / `0`/`$` / `{}` / `v`/`V` / Enter / Backspace / `y`/`Y` / Esc. Config: `o`/`r`, `[`/`]`, `x`. Compact footer already has `Y Copy  F Full  P Export`. Do not add a JSON key.

---

## Goals / Non-goals

**Goals**

- `P` on a grid opens Title Case `Export` with CSV and JSON. Enter writes the selected tab to `get_export_dir()`.
- JSON is a `.json` file: `[{ "col": "val", ... }, ...]` with headers on.
- Headers default on; `h` in the chooser turns them off.
- Grids under 10_000 rows skip the hang confirm. Larger grids still Y/N then “Exporting…”.
- `y` / `Y` / `o` / `r` / `[` / `]` / `x` / `q` / Tab / F5 / F8 unchanged.
- Sacred keys and Title Case chrome stay.

**Non-goals**

- Excel, SQL INSERT, XML, HTML, TSV-as-a-named-format.
- Exporting the Output log.
- Export every result tab at once (later epic; [#12](https://github.com/drydevelopment/rainfrog/issues/12) deferred that phrase here, but the issue body is focused-grid).
- Clipboard CSV/JSON (`P` destination File only).
- In-TUI filename / directory picker.
- Background / cancellable export (TUI stays frozen during the write).
- Typed JSON (`null`, numbers, nested JSON columns).
- Exporting `DataState::Explain` plan text.
- Binding `P` in TOML / Help-from-keybindings (keep hardcoded `P`; document in README).
- Changing `Y`’s aligned-table clipboard format.

---

## Design

### Serialize helper

New `src/export.rs` (`main.rs` `pub mod export`). Keep formatting out of `data.rs`.

```text
export_rows(rows, format, headers) -> Result<ExportBytes>
  Csv { headers: bool }
  Json { headers: bool }
```

| Format | Headers on | Headers off |
| --- | --- | --- |
| CSV | `csv::Writer` header record then rows | rows only |
| JSON | `[{ "h1": "v", ... }, ...]` (`serde_json`, pretty-print 2-space) | `[["v", ...], ...]` |

Cells are written as stored strings (including `"NULL"`). Empty grid with headers on: CSV header-only file; JSON `[]` (no rows to objectify). Empty grid with headers off: empty CSV / `[]`.

Unit-test this function with fixture `Rows`. No live DB. Cover: comma/quote/newline in a cell (CSV quoting), Unicode, empty grid, headers off, duplicate header names.

`Data::update` `ExportData` calls the helper, writes bytes with `std::fs::create_dir_all` + `write`. Match on `ExportFormat` for the extension.

### Chooser

New `src/popups/export_chooser.rs` (`PopUpKind::List`), same j/k/Enter/Esc pattern as `ExecuteChooser`.

- Title: ` Export `
- Rows: `CSV`, `JSON` (first selected).
- Footer: `H headers on  Enter export  ESC cancel` (sentence-case labels; `H` glyph uppercase). `h`/`H` toggles; default on.
- Enter → `PopUpPayload::Export { format, headers }` (new payload). App then either writes or opens `ConfirmExport` with that format+headers stashed (extend `ConfirmExport` / payload so `Y` does not hardcode `ExportFormat::CSV`).

`P` still only fires when `selected_result_row_count()` is `Some` (`HasResults`, no overlay).

### Confirm threshold

```text
const EXPORT_CONFIRM_ROWS: i64 = 10_000;
```

After chooser Enter: if `n >= EXPORT_CONFIRM_ROWS`, show existing `ConfirmExport` copy (hang warning). Else `ExportData` + `Exporting` immediately.

`Y` yank-all confirm is unchanged (still always).

### Errors

Write failures stay `Result` from `update` (today’s `?` on `Writer::from_path`). Do not invent a toast. Overlay Error path is out of this epic.

---

## PR slices

Stacked off `origin/main`. Merge commits bottom-up. Child `--base` is the parent branch. Do not file `type:slice` issues unless asked.

### PR 1 — Chooser + JSON

- **Title:** `feat: export the result grid as CSV or JSON`
- **Branch:** `feat/export-json` from `origin/main`
- **Dependencies:** none
- **Files:** `src/export.rs` (new), `src/main.rs`, `src/action.rs` (`ExportFormat::Json`), `src/popups/export_chooser.rs` (new), `src/popups/mod.rs`, `src/app.rs`, `src/components/data.rs`, `CHANGELOG.md`
- **Behavior:** `P` opens Export (CSV / JSON). Headers always on. Confirm still always. Write uses `export_rows`; filename extension matches format. `y` / `Y` untouched.
- **Tests:** `export.rs` table (CSV quoting, JSON objects, empty grid, Unicode). Chooser Enter emits CSV vs JSON. `P` on Explain / overlay is still a no-op. Existing yank tests still pass.
- **Out of this PR:** headers toggle, confirm threshold, README.

### PR 2 — Headers toggle + confirm threshold

- **Title:** `feat: toggle export headers and skip small-grid confirm`
- **Branch:** `feat/export-headers` stacked on `feat/export-json`
- **Dependencies:** PR 1
- **Files:** `src/popups/export_chooser.rs`, `src/export.rs`, `src/app.rs`, `src/popups/confirm_export.rs` as needed, `CHANGELOG.md`
- **Behavior:** `h` toggles headers (default on). JSON headers-off is an array of arrays. Confirm only when `n >= 10_000`.
- **Tests:** serialize headers off; chooser toggle; App skips confirm below threshold and still confirms at 10_000.
- **Out of this PR:** async write.

### PR 3 — Chrome polish

- **Title:** `feat: document CSV and JSON export`
- **Branch:** `feat/export-docs` stacked on `feat/export-headers`
- **Dependencies:** PR 2
- **Files:** `README.md` (results row + `## exports`), `src/popups/help.rs` if a static Results note is needed, `CHANGELOG.md`
- **Behavior:** README: `P` opens CSV / JSON; headers `h`; still blocking above 10k; `RAINFROG_EXPORT` unchanged. Footer still `P Export` (no extra keys). F7 / F5 / F8 / F9 / F10 lines unchanged.
- **Tests:** README/Help assertions only as needed; footer still mentions `P` and does not require a JSON key.
- **Out of this PR:** Excel, INSERT, export-all, clipboard JSON.

---

## Testing Plan

- Serialize helper: table-driven unit tests in `src/export.rs` (no live DB). CSV special characters, JSON objects vs arrays, empty grid, duplicate headers, Unicode.
- Chooser: same style as `execute_chooser` tests — j/k, Enter payload, Esc cancel, `h` toggle.
- App: `P` with a small fixture grid does not open `ConfirmExport`; a 10_000-row count does. Format on `ExportData` is JSON when chosen.
- Data: overlay / Explain still no `RequestExportData`. `yank_uses_the_selected_tab` still passes.
- After each PR: `make ci` (fmt, clippy `-D warnings`, `cargo test --workspace --all-features`).
- Manual (`make dev`, Postgres): `P` on `SELECT 1 AS a, 2 AS b` → chooser → CSV in Downloads; JSON file parses as objects; `h` then JSON is `[["1","2"]]`; `y` / `Y` still clipboard; `[` `]` still switch tabs and `P` dumps the selected one; F5 / F8 / `q` / Tab untouched.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres).

### Backend / API

Does not apply. Serialize is a pure function of `Rows` + format + headers. The filesystem write is `get_export_dir()` plus a filename, same as today.

### Frontend / client

- Helper and chooser are unit-tested (no live DB). TestBackend only if a draw assertion is the bug.
- Cover: CSV quoting; JSON objects; headers off; empty grid; chooser payload; confirm threshold; `P` no-op on Explain; yank still selected-tab.
- Existing `cargo test --workspace --all-features` must pass (Data tabs, yank, footer).

### End-to-end

Skip automated e2e. There is none. Manual smoke: `make dev`, `P` CSV, `P` JSON, headers off, large-grid confirm, `y` / `Y`, result tabs `[` `]` `x`.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent (`.rustfmt.toml`). Do not silence clippy.
- Match surrounding popup / Action / `explain.rs` helper patterns.

### Regressions

| Behavior | Guard |
| --- | --- |
| `y` / `Y` clipboard | Existing yank tests. Chooser is `P` only. |
| `o` / `r` / `[` / `]` / `x` | Untouched Data keys. |
| Compact footer | Still `P Export`. No JSON key on the strip. |
| CSV path / `RAINFROG_EXPORT` | Same `get_export_dir()`. Tests write to a temp dir where needed. |
| Sacred keys / in-buffer search | Untouched. `/` `n` `N` `*` stay blocked. |
| F7 / F5 / F8 / F9 / F10 | Editor bindings unchanged. |

Baseline: `make ci` on the branch before calling a PR done. `main` at `0.4.7-dry.5` is expected green.

---

## Implementation order

1. **PR 1 — Chooser + JSON.** `src/export.rs` + tests, `ExportFormat::Json`, `P` list popup, CHANGELOG `[Unreleased]` **Added**.
2. **PR 2 — Headers + threshold.** Toggle + skip confirm under 10k. CHANGELOG **Changed** or **Added** as appropriate.
3. **PR 3 — README / Help / remaining copy.**

Do not commit, push, or open GitHub PRs until asked. Do not `gh issue create` for slices unless asked.

---

## Assumptions

- `Rows.rows` is `Vec<Vec<String>>`; the word `NULL` in a cell is exported as that string, not JSON `null`. Restoring `Value.is_null` through the grid is a later epic.
- Pretty-printed JSON (2-space) is acceptable for daily-driver dumps; compactness is not a goal.
- 10_000 is a RAM/hang guess, same spirit as the 10-tab cap. Not a DataGrip number.
- Confirm copy can keep “may cause the app to hang”; the threshold is what changes.
- Creating `get_export_dir()` with `create_dir_all` is in scope if `Writer::from_path` would otherwise fail on a missing folder.
- `P` from Output view still dumps the selected **Results** grid (today’s fall-through). Do not export the log.
- Cap 10 and SQL tab labels from #12 stay. Export never iterates other tabs.

---

## Changelog / release notes (when it ships)

Under `[Unreleased]`:

- PR 1 **Added:** `P` exports the current result grid as CSV or JSON (chooser).
- PR 2 **Changed:** export headers can be turned off; hang confirm only at 10_000+ rows.
- PR 3 folds README / Help copy; no extra Added unless PR 1 wording is incomplete.
