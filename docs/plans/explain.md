# EXPLAIN / query plan view

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.6 via #32–#34 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-20 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#13](https://github.com/drydevelopment/rainfrog/issues/13) |
| **Crate** | `rainfrog` 0.4.7-dry.5 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.6](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.6). |

---

## Decisions (locked 2026-12-20)

| Topic | Decision |
| --- | --- |
| Chrome | Plan is a **result tab** (`DataState::Explain` text), same as today’s typed EXPLAIN. Append like SELECT. Switch `[` `]` / click; close `x`. Do **not** add a third Data title (`Results \| Output \| Plan`) or a `p` key. Output stays `o` / `r` and still logs the EXPLAIN SQL. |
| Keys | Editor `F10` = EXPLAIN (plan only, does not execute the user statement). `Shift+F10` = EXPLAIN ANALYZE (executes; existing confirm popups for writes still apply). DataGrip has two actions and no default shortcut; TUI F-keys are the house pattern. F7 stays bypass-parser. |
| Target | Same F5 resolution: visual selection, else caret statement, else chooser on blanks/unattached comments. Empty buffer no-op. Focus stays in the editor after run. |
| Chooser | Same neighbor list as F5 **without** “entire buffer”. Explain is per-statement. No F9/run-buffer twin this epic. |
| Double-wrap | If the target already parses as `Statement::Explain`, F10 runs as-is; Shift+F10 ensures ANALYZE (do not prefix a second EXPLAIN). |
| History | One History entry of the **wrapped** SQL (the EXPLAIN text), so re-run from History works. |
| Drivers | Postgres / MySQL / DuckDB: `EXPLAIN ` / `EXPLAIN ANALYZE `. SQLite: `EXPLAIN QUERY PLAN ` for F10; Shift+F10 is unsupported (status in Output, no query) — DataGrip hides Analyse when the driver cannot. Oracle: out of this epic (F10/Shift+F10 report unsupported in Output; do not send a fake PLAN_TABLE workflow). |
| Tabular EXPLAIN | MySQL (and any driver whose EXPLAIN is a grid with headers, not a single QUERY PLAN text column) stays a **HasResults grid tab**, not smashed `join(" ")` text. Postgres QUERY PLAN text stays `DataState::Explain`. |
| Graphical | Non-goal this epic. No diagram, JSON tree widget, or FORMAT JSON parser. Text first. |
| Sacred keys / Title Case | Unchanged. `q` / `Alt+q` abort, Normal `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, `Tab` / `Shift+Tab` focus, `F5` / `Ctrl+Enter` execute, `F8` format, Insert `Ctrl+u` grouped format undo. In-buffer `/` `n` `N` `*` stays blocked. Title Case chrome is locked. |

Product owner: Doug Yoder. When DataGrip, Neovim, and upstream disagree, DataGrip-in-the-TUI wins.

---

## Overview

[#12](https://github.com/drydevelopment/rainfrog/issues/12) shipped result-set tabs in `v0.4.7-dry.4`. Typed `EXPLAIN` already appends a result tab. What is missing is the **verb**: inspect the plan for the statement under the caret without leaving the TUI or typing `EXPLAIN` by hand.

Three stacked PRs off `main`:

1. **Keys + wrap.** `F10` / `Shift+F10` resolve the same target as F5, wrap per driver, then reuse `Action::Query` so confirm / Output / History / tab-append already work.
2. **Readable plan.** Keep multi-column EXPLAIN as a grid; keep single-column QUERY PLAN text (preserve indent).
3. **Chrome polish.** Help, README, CHANGELOG copy. Do not put F10 on the compact footer.

Do not start a plan IDE, a third Data title, or graphical EXPLAIN.

---

## Background

### Typed EXPLAIN already has a tab

`src/components/data.rs` `DataState::Explain(Text)` is a result tab (`ResultTab` + `explain_scroll`). `SettableDataTable::set_data_state` appends `HasResults` / `NoResults` / `Explain`; DML / error / cancelled overlay and do not wipe grids.

When `statement_type` is `Statement::Explain` and the result has rows, Data currently does:

```text
Text::from_iter(rows.rows.iter().map(|r| r.join(" ")))
```

Postgres `QUERY PLAN` is one column, so `join(" ")` is a no-op. MySQL EXPLAIN is a grid (`id`, `select_type`, `table`, …); joining cells into one line is why that tab looks smashed.

`src/app.rs` `set_data_state` skips completion for Explain. `set_data_state_from_sql` labels tabs from the SQL preview (cap 10, drop oldest). Finished F5 already `append_log_entry` + `ShowDataResults`. Output stays the session log (`o` / `r`).

[#12](https://github.com/drydevelopment/rainfrog/issues/12) / [result-set-tabs.md](result-set-tabs.md) explicitly left EXPLAIN-as-plan to this epic. This work is that missing verb + readable text, not a new pane.

### F5 already knows the statement

`src/components/editor.rs` `submit_intent` / `dispatch_submit`:

- Visual selection (including a subquery) if non-empty.
- Else the sqlparser statement under the caret.
- Else a chooser on blanks / unattached comments (`sql_script::execute_choices`: neighbors **plus** Entire Buffer).
- Empty buffer: no-op.

`dispatch_submit` then sends `Action::Query` (or `ShowExecuteChooser`). App `Action::Query` writes History (`add_to_history`), `last_submitted_sql`, Output, and confirm/tx via `database::get_execution_type`.

New explain actions reuse that target, wrap, then the same `Action::Query` path. Do not invent a second execute pipeline.

### Confirm already knows EXPLAIN ANALYZE

`src/database/mod.rs` classifies `EXPLAIN ANALYZE` writes as Transaction / Confirm (`Statement::Explain { analyze, options, .. }` plus `has_analyze_option` for `EXPLAIN (ANALYZE)`). `src/popups/confirm_query.rs` / `confirm_tx.rs` already have EXPLAIN ANALYZE copy. Reuse; do not invent a new confirm.

F7 is `SubmitEditorQueryBypassParser` in `.config/rainfrog_config.toml`. `src/config.rs` already maps `"f10"` → `KeyCode::F(10)` and parses a `shift-` prefix. F10 is unbound today. Editor `captures_key` only steals Insert `?`; F-keys go through app-level keybindings.

### Footer is already full

`src/app.rs` `footer_help_parts` Editor: Current, Buffer, Format, External. **Do not put F10 on the compact footer.** Help (`?` / `F1`) lists both. Empty-editor hint (`src/components/editor.rs`): `F5 Run current · F9 Run buffer · F8 Format` — PR 3 may mention F10 if it still fits; do not drop F5/F9/F8.

---

## Goals / Non-goals

**Goals**

- `F10` on `SELECT …` sends `EXPLAIN SELECT …` (driver prefix), appends a plan tab, logs the wrapped SQL in Output, stores that wrapped SQL in History, and leaves focus in the editor.
- `Shift+F10` sends `EXPLAIN ANALYZE …` where the driver supports it; write confirms still appear.
- Caret on a blank still gets a chooser of neighbor statements, without Entire Buffer.
- Typed `EXPLAIN` (or F10 on an already-EXPLAIN target) does not become `EXPLAIN EXPLAIN …`.
- MySQL-style grids stay grids. Postgres-style QUERY PLAN text stays indented text.
- Sacred keys and Title Case chrome stay.

**Non-goals**

- A second theme system or a dedicated “plan IDE”.
- Rewriting a GUI optimizer UI (DataGrip diagrams, PostgreSQL `FORMAT JSON` tree, flame graphs).
- A third Data title (`Results | Output | Plan`) or a `p` key.
- F9 / run-buffer EXPLAIN (wrap every statement in a script).
- Oracle `PLAN_TABLE` / `EXPLAIN PLAN FOR` / `DBMS_XPLAN`.
- Putting F10 on the compact Editor footer.
- Stealing F7, F5, F8, F9, `q`, Tab, `/` `n` `N` `*`.

---

## Design

### Actions and keys

`src/action.rs` (names match nearby `SubmitEditorQuery*`):

| Action | Default | Help label | Help group |
| --- | --- | --- | --- |
| `ExplainEditorQuery` | `<F10>` | Explain plan | Run |
| `ExplainAnalyzeEditorQuery` | `<Shift-F10>` | Explain analyze | Run |

`.config/rainfrog_config.toml` `[keybindings.Editor]`:

```toml
"<F10>" = "ExplainEditorQuery"
"<Shift-F10>" = "ExplainAnalyzeEditorQuery"
```

F7 stays `SubmitEditorQueryBypassParser`. Explain never sets `bypass`. Editor `update` handles the two actions; `dispatch_explain(analyze: bool)` calls `submit_intent`, then wraps.

Help labels / group can land in PR 3; until then Display names are acceptable on the stacked branch.

### Wrap helper

New `src/explain.rs` (unit-tested; `main.rs` `pub mod explain`). Keep wrapping out of `editor.rs`.

```text
wrap_explain(sql, driver, analyze) -> ExplainWrap
  Sql(String)           // send Action::Query
  Unsupported(&'static str)  // Output only, no Query, no History
```

| Driver | F10 | Shift+F10 |
| --- | --- | --- |
| Postgres, MySQL, DuckDB | prefix `EXPLAIN ` | prefix `EXPLAIN ANALYZE ` |
| SQLite | prefix `EXPLAIN QUERY PLAN ` | `Unsupported` |
| Oracle (`cfg`) | `Unsupported` | `Unsupported` |

Parse the target with `database::get_dialect(driver)`:

- Already `Statement::Explain`: F10 returns the original source. Shift+F10, if ANALYZE is already on (`analyze` or `has_analyze_option` in `src/database/mod.rs`), returns the original source; otherwise inject ANALYZE **without** a second `EXPLAIN` (do not stringify `EXPLAIN EXPLAIN …`). Prefer AST/`Display`; if unparse is lossy, replace the first `EXPLAIN` token with `EXPLAIN ANALYZE`.
- Not Explain: prefix as in the table, original statement text unchanged (including whitespace).
- Parse failure: still prefix (same as F5 sending the fragment). Do not bypass the parser flag.

Unsupported: append `ExecutionLogLine::Entry` with `LogStatus::Error(reason)` and the target SQL preview. Do **not** `Action::Query`, do **not** `add_to_history`, do **not** overlay Results. `ShowDataOutput` so the Data pane shows the status; focus stays Editor.

### Dispatch

`dispatch_explain` (editor), always `bypass = false`:

| `submit_intent` | Behavior |
| --- | --- |
| `Empty` | No-op (no Output noise). |
| `Query(lines)` | `wrap_explain`; `Sql` → `Action::Query(wrapped, false, false)`; `Unsupported` → log as above. |
| `Chooser(options)` | Neighbors only. Send `ShowExecuteChooser` with wrap mode Plan / Analyze. |

Chooser: reuse `sql_script::chooser_neighbors` / the neighbor half of `execute_choices` **without** the Entire Buffer row (`buffer: true`). Add `explain_choices` (or an `include_buffer: bool` on `execute_choices`). Tests today assert F5 includes `choice.buffer`; keep that, and assert F10 does not.

`ShowExecuteChooser` needs a wrap field (`None` / `Plan` / `Analyze`) so App `PopUpPayload::SubmitQuery` can wrap then `Action::Query`. Never `QueryScript` from an explain chooser (no entire-buffer path). Chooser CTA title for explain: Title Case `Explain` (`ExecuteChooser::get_cta_text` is `Execute` today; F5 stays that).

After wrap, the existing Query path gives:

- History = wrapped SQL (`I` into the editor, then F5, re-runs the EXPLAIN).
- Output = wrapped SQL (`append_log_entry` on Finished).
- Tab label = wrapped SQL preview (`set_data_state_from_sql`).
- Confirm / tx = existing EXPLAIN ANALYZE classification.

Focus: stay in the editor (today’s F5). Do not `FocusData`.

### Readable plan (PR 2)

In `set_data_state`, when `statement_type` is `Statement::Explain` **and** there are rows:

- **Text plan** if the result is a single plan-text column (Postgres `QUERY PLAN`, any 1-column plan). `DataState::Explain` from that column **as-is** (`rows[i][0]`, not `join(" ")`), so indent survives. Width = that column’s line length.
- **Grid** if there are two or more headers (MySQL EXPLAIN, SQLite `EXPLAIN QUERY PLAN` detail table, anything that is a named grid). Fall through to the existing `HasResults` path. Yank/export/hjkl are the grid.

Detect from **result shape**, not driver enum, so DuckDB follows whatever it actually returns.

Empty Explain still `NoResults` (today’s empty-rows branch). Graphical FORMAT JSON parsing is out.

### Help / footer / README (PR 3)

- `help_label`: “Explain plan” / “Explain analyze”. `help_group`: Run, next to F5/F9/F8.
- Compact Editor footer: **no F10**. `default_config_preserves_editor_footer_hints` must still show F5 / CTRL + ENTER / F9 / F6 and must not require F10.
- README query-editor table: F10 / Shift+F10 rows. F7 line unchanged.
- Empty-editor hint: add F10 only if it still fits beside F5/F9/F8; never drop those three.

---

## PR slices

Stacked off `origin/main`. Merge commits bottom-up. Child `--base` is the parent branch. Do not file `type:slice` issues unless asked.

### PR 1 — Keys + wrap

- **Title:** `feat: explain current statement with F10`
- **Branch:** `feat/explain-f10` from `origin/main`
- **Dependencies:** none
- **Files:** `src/explain.rs` (new), `src/main.rs`, `src/action.rs`, `src/components/editor.rs`, `src/sql_script.rs`, `src/app.rs`, `src/popups/execute_chooser.rs`, `src/popups/mod.rs`, `.config/rainfrog_config.toml`, `CHANGELOG.md`
- **Behavior:** F10 / Shift+F10 resolve the F5 target, wrap per driver, `Action::Query` so confirm / Output / History / tab-append work. Chooser without Entire Buffer. Unsupported drivers log to Output and send no query. Double-wrap rules. Focus stays in the editor.
- **Tests:** wrap table (postgres / mysql / duckdb / sqlite / already-explain / Shift+F10 inject ANALYZE / sqlite+oracle unsupported). Editor: F10 on caret statement emits wrapped `Action::Query`; empty buffer no-op; blank-line chooser has no `buffer: true`; F5 chooser still has Entire Buffer. Config: `<F10>` / `<Shift-F10>` bound; F5 / F7 / F8 / F9 unchanged.
- **Out of this PR:** MySQL grid vs QUERY PLAN text, README, footer/empty-editor hint, Help label polish.

### PR 2 — Readable plan

- **Title:** `feat: keep MySQL EXPLAIN as a grid and preserve plan text`
- **Branch:** `feat/explain-readable-plan` stacked on `feat/explain-f10`
- **Dependencies:** PR 1
- **Files:** `src/components/data.rs`, `CHANGELOG.md`
- **Behavior:** Explain results with 2+ headers stay `HasResults`. Single-column plan text stays `DataState::Explain` without `join(" ")` (indent preserved).
- **Tests:** TestBackend / `set_data_state`: multi-column Explain → grid tab (headers visible, not one smashed line); one-column QUERY PLAN → Explain text with leading spaces intact. Existing Explain scroll tests still pass.
- **Out of this PR:** graphical / JSON tree.

### PR 3 — Chrome polish

- **Title:** `feat: document F10 explain in help and changelog`
- **Branch:** `feat/explain-docs` stacked on `feat/explain-readable-plan`
- **Dependencies:** PR 2
- **Files:** `src/action.rs` (`help_label`), `src/popups/help.rs` (Run group + test), `README.md`, `CHANGELOG.md`, optional `src/components/editor.rs` empty hint, `src/config.rs` / `src/app.rs` tests
- **Behavior:** Help lists both actions under Run. README editor keys. CHANGELOG remaining copy. Optional empty-editor F10 if it fits. Compact footer still has no F10.
- **Tests:** `help_uses_human_labels_and_uppercase_keys` sees “Explain plan” / “Explain analyze”, not `ExplainEditorQuery`. Default keybindings: F10 / Shift+F10 present; F5 / F7 / F8 / F9 unchanged. Footer test still forbids requiring F10 on the compact strip.
- **Out of this PR:** new Data title, `p` key, F9 explain-all.

---

## Testing Plan

- Wrap helper: table-driven unit tests in `src/explain.rs` (no live DB). Cover the driver matrix, already-EXPLAIN, ANALYZE inject, unsupported.
- Editor: same style as `submit_action_runs_the_statement_under_the_caret` / `submit_action_opens_chooser_on_a_blank_line` — register an action channel, `update(ExplainEditorQuery)`, assert `Action::Query` payload or chooser options.
- Data: construct `Rows` + `Statement::Explain` and `set_data_state`; inspect tab `DataState` (TestBackend draw if the smashed-line bug needs a rendered assertion).
- Config: extend `default_pane_jumps_are_alt_digits_and_execute_is_f5_or_ctrl_enter` (or a neighbor) so F10 / Shift+F10 are present and F5 / F7 / F8 / F9 still map to today’s actions.
- After each PR: `make ci` (fmt, clippy `-D warnings`, `cargo test --workspace --all-features`).
- Manual (`make dev`, Postgres): F10 on `SELECT 1` → plan tab + Output logs `EXPLAIN SELECT 1`; Shift+F10 on a SELECT; Shift+F10 on `DELETE` still confirms; F10 on an already-`EXPLAIN` statement does not double-wrap; `[` `]` / `x` on the plan tab; F5 / F7 / F8 / F9 / `q` / Tab untouched. MySQL (or a fixture `Rows` test): EXPLAIN is a grid. SQLite: F10 is `EXPLAIN QUERY PLAN`; Shift+F10 is Output-only.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres).

### Backend / API

Does not apply. Wrapping is a pure function of SQL + `Driver`. Execution is the existing `Action::Query` / `get_execution_type` path.

### Frontend / client

- Wrap helper and Data rendering are unit-tested (TestBackend where a draw assertion is the bug). No live DB required for PR bookkeeping.
- Cover: wrap table; F10 emits wrapped Query; empty editor no-op; explain chooser has no Entire Buffer; multi-column Explain stays a grid; single-column plan keeps indent; default keybindings F10 / Shift+F10 present and F5 / F7 / F8 / F9 unchanged.
- Existing `cargo test --workspace --all-features` must pass (Data tabs, footer hints, Help labels, confirm EXPLAIN ANALYZE tests).

### End-to-end

Skip automated e2e. There is none. Manual smoke: `make dev`, F10 / Shift+F10, confirm popup on a write, Output `o` / `r`, result tabs `[` `]` `x`.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent (`.rustfmt.toml`). Do not silence clippy.
- Match surrounding Editor / Action / config patterns (F-keys in `.config/rainfrog_config.toml`, Help group “Run”).

### Regressions

| Behavior | Guard |
| --- | --- |
| F5 / F9 / F8 / F7 | Bindings unchanged in default-config tests. Explain is two new actions. |
| Compact Editor footer | No F10 row. Existing footer hint test still passes. |
| Result tabs / Output | Explain still appends; DML/error still overlay. `o` / `r` unchanged. No third title, no `p`. |
| Confirm on writes | Shift+F10 goes through `Action::Query` → existing `get_execution_type`. Confirm tests stay. |
| Sacred keys / in-buffer search | Untouched. `/` `n` `N` `*` stay blocked. |
| F7 bypass-parser | Still `<F7>` = `SubmitEditorQueryBypassParser`. Explain never sets bypass. |
| Double EXPLAIN | Wrap-helper tests for already-`Statement::Explain`. |

Baseline: `make ci` on the branch before calling a PR done. `main` at `0.4.7-dry.5` is expected green.

---

## Implementation order

1. **PR 1 — Keys + wrap.** `src/explain.rs` + tests, actions, F10 / Shift+F10, chooser without Entire Buffer, Query path, CHANGELOG `[Unreleased]` **Added**.
2. **PR 2 — Readable plan.** Tabular vs QUERY PLAN text in `data.rs`. CHANGELOG **Changed**.
3. **PR 3 — Help / README / remaining copy.**

Do not commit, push, or open GitHub PRs until asked. Do not `gh issue create` for slices unless asked.

---

## Assumptions

- `<Shift-F10>` is a real crossterm `KeyCode::F(10)` + SHIFT event in the terminals this fork cares about (iTerm with Option-as-meta already proven for other chords). `parse_key_sequence` already accepts `shift-` and `f10`. If a terminal cannot send Shift+F10, the TOML binding is still the default; users can remap.
- History re-run means History `I` (query-to-editor) then F5 on the wrapped EXPLAIN text. History has no separate execute key.
- Tabular vs text is header count (1 column → Explain text; 2+ → grid). Driver-specific column-name lists are unnecessary this epic.
- DuckDB follows the same `EXPLAIN ` / `EXPLAIN ANALYZE ` prefixes as Postgres; PR 2 uses result shape if DuckDB returns a grid.
- Injecting ANALYZE into an existing `EXPLAIN (FORMAT TEXT)` as `EXPLAIN ANALYZE (FORMAT TEXT)` is acceptable; this epic does not rewrite option lists into `EXPLAIN (ANALYZE, FORMAT TEXT)`.
- Cap 10 and SQL tab labels from #12 stay. An EXPLAIN tab counts toward the cap like a SELECT.

---

## Changelog / release notes (when it ships)

Under `[Unreleased]`:

- PR 1 **Added:** F10 explains the current statement; Shift+F10 runs EXPLAIN ANALYZE (with existing write confirms).
- PR 2 **Changed:** MySQL-style EXPLAIN stays a grid; single-column plan text keeps indent.
- PR 3 folds remaining Help / README copy; no extra Added bullet unless PR 1’s wording is incomplete.
