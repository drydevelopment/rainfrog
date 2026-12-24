# Richer database explorer

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.6 via #44–#46 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-21 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#17](https://github.com/drydevelopment/rainfrog/issues/17) |
| **Crate** | `rainfrog` 0.4.7-dry.5 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.6](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.6). |

---

## Decisions (locked 2026-12-21)

| Topic | Decision |
| --- | --- |
| Preview vs editor | Menu preview **does not** write the query editor. Drop `QueryToEditor` / the FocusEditor bounce from `Action::MenuPreview`. Run the existing preview SQL with `Action::Query` (still skips Parameters), append a result tab, **stay on Schema**. History `I`, Favorites `I`, and F6 still replace the current console. |
| Tree | Keep today’s selected-item **action expansion** (`[ENTER] Rows`, `[1] Columns`, …). Do **not** nest column names or DataGrip Columns/Keys/Indexes folders under a table. The left pane is too narrow; 1–4 already preview those catalogs as grids. |
| Table DDL | Tables get `MenuPreview::Definition` (today the Table arm is a stub: “only available for views”). Menu **`d`** fires Definition for the selected table, view, or function. Views keep `[2] Schema Definition`; functions keep Enter. New selected-table row: `[d] DDL`. |
| DDL shape | Driver returns a **one-column** `definition` SELECT when it can, so Results uses `DataState::Explain` (same as view `pg_get_viewdef`). Not a new pane. Not `pg_dump`. Not GRANTs / storage / comments. Indexes stay on `[3]`. |
| Navigate | Editor **F3** (`Action::NavigateToObject`) resolves the identifier under the caret and **focuses Schema** on that object. Does **not** run a query. Does **not** steal `gd`, `Ctrl+b` (vim PageUp), `F12`, or in-buffer `/`. Menu `/` stays table filter. |
| Identifier match | Word under caret, including `schema.name` and quoted identifiers (reuse completion’s char class / quote). No alias/CTE resolution (`u` in `users u` is not `users`). Prefer the Schema pane’s current schema, then first `table_map` order. Functions: exact menu name, else name before `(`. Miss → sentence-case overlay, stay in Editor. If `/` would hide the hit, clear the filter. |
| Keys we do not steal | `q` / `Alt+q` abort, Normal `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, `Tab` / `Shift+Tab` focus, F5 / `Ctrl+Enter` execute, F8 format, Insert `Ctrl+u` grouped format undo. In-buffer `/` `n` `N` `*` stays blocked. Do not bind Editor `gd` / `[` / `]` / `x`, Data `[` / `]` / `x` / `P` / `y` / `Y` / `o` / `r`, F2 consoles, F10 explain. Menu `y` copy, `R` reload, `hjkl`, `g`/`G` stay. |
| Chrome | Title Case action rows (`DDL`, `Columns`, `RLS Policies`). F3 stays off the 50-column empty-editor hint (`F5` / `F9` / `F8` must remain). Compact Schema footer may omit `d` / digits if they do not fit; Help and README list them. |
| Persistence | Menu catalog still dies with the process (reload `R`). No schema compare, no migrations, no in-place table editor ([#17](https://github.com/drydevelopment/rainfrog/issues/17) non-goals). |

Product owner: Doug Yoder. When DataGrip, Neovim, and upstream disagree, DataGrip-in-the-TUI wins. Sacred keys and Title Case chrome stay locked (do not re-open them).

---

## Overview

The Schema pane already lists tables, views, and functions, and the selected table expands into preview actions that **dump SQL into the current scratch and run it**. Views and functions can show definition text; tables cannot. There is no jump from a SQL identifier to that object.

This epic is DataGrip’s **database tree + Go to Declaration** in the TUI, without turning the left pane into a nested column browser:

1. **Inspect without clobbering Query.** Menu 1–4 / Enter / `d` run into Results only.
2. **Table DDL.** `[d] DDL` uses a driver `definition` query (CREATE TABLE / `sqlite_master.sql` / `SHOW CREATE TABLE`).
3. **F3.** Caret identifier → select that object in Schema.

Three stacked PRs off `origin/main` (independent of the #13 / #14 / #15 / #16 stacks):

1. **Preview stays out of the editor + table DDL.**
2. **F3 go to object.**
3. **Chrome.** Help, README, footer if it fits.

Do not start nested columns, schema compare, or an in-place data editor.

---

## Background

### Preview already exists — it hijacks the editor

`Menu` (`src/components/menu.rs`) is not a DataGrip tree. It is a schema list plus a filtered object list (headers **Tables** / **Views** / **Functions**). The **selected** item expands in place:

| Kind | Actions today |
| --- | --- |
| Table | `[ENTER] Rows`, `[1] Columns`, `[2] Constraints`, `[3] Indexes`, `[4] RLS Policies` |
| View | `[ENTER] Rows`, `[1] Columns`, `[2] Schema Definition` |
| Function | `[ENTER] Schema Definition` |

Those keys send `Action::MenuPreview(MenuPreview, MenuTarget)`. `App` (`src/app.rs`) builds driver SQL (`Database::preview_*_query` in `src/database/mod.rs`) then:

1. `QueryToEditor` (replaces the current scratch / buffer)
2. `FocusEditor` then `FocusMenu` (focus ends on Schema)
3. `Action::Query` (skips Parameters, appends a result tab)

So you can already preview constraints/indexes **without leaving rainfrog**, but you **leave your SQL**. [#16](https://github.com/drydevelopment/rainfrog/issues/16) parked that overwrite. This epic fixes it: DataGrip inspects an object without replacing the query console.

`MenuPreview::Definition` for `MenuItemKind::Table` is a hardcoded *only available for views* SELECT. Views use `pg_get_viewdef` / `sqlite_master`; functions use `pg_get_functiondef`. Postgres has **no** `pg_get_tabledef`.

### Search is menu-only

Menu `/` is filter (`search` / `search_focused` in `menu.rs`). Printable keys go to the filter while it is focused (`captures_key`). Esc / empty Backspace clears it. That is **not** editor search. In-buffer `/` `n` `N` `*` stays blocked (`AGENTS.md`, ratatui-textarea 0.9.2 wrap panic).

Menu keys already taken: `hjkl`, arrows, `g`/`G`, `R`, `y` (copy name), `1`–`4`, Enter, `/`, Esc, Backspace. `d` is free when search is not focused.

### No jump from SQL

Completion (`src/completion/mod.rs`) already finds an identifier **prefix before** the caret (plus `schema.` qualifier) for autocomplete. Nothing reads the word **under** the caret and selects `table_map`. Vim `gd` does not exist; `Ctrl+b` is PageUp (`src/vim.rs`). F3 is unbound in `.config/rainfrog_config.toml`. F2 is consoles ([#16](https://github.com/drydevelopment/rainfrog/issues/16)).

### DataGrip (what we take)

| Situation | DataGrip | This epic |
| --- | --- | --- |
| Inspect table data | Double-click / data editor | Enter Rows → Results, editor unchanged |
| Columns / keys / indexes | Nested folders in the tree | Keep `[1]`–`[4]` **queries** (do not nest names) |
| Table DDL | F4 / Jump to Source editor tab | `[d] DDL` → one-column Explain-style Results |
| Go to Declaration | Ctrl+B / Ctrl-click | **F3** focuses Schema on the object |
| Query console | Untouched by inspect | Same: no `QueryToEditor` from preview |

Neovim `gd` is muscle memory, not the product. DataGrip-in-the-TUI wins: F3, not `gd`.

---

## Goals / Non-goals

**Goals**

- Preview rows / columns / constraints / indexes / policies / DDL **without replacing** the Query buffer.
- Table DDL for the daily-driver drivers (Postgres reconstruction, SQLite `sqlite_master`, MySQL `SHOW CREATE TABLE`).
- F3 from the editor to the matching Schema object.
- Document menu `1`–`4`, `d`, `y`, `/`, and F3. Sacred keys and Title Case stay.

**Non-goals**

- Nested column names or Keys/Indexes folders in the Schema list.
- Alias / CTE resolution, Ctrl-click, or a second F-key that also dumps DDL.
- In-place table / data editor.
- Schema compare / migrations / dump / restore.
- Changing result-tab cap, Parameters skip for menu SQL, or console persistence.
- Binding F3 on the empty-editor hint.

---

## Design

### Stop clobbering Query

In the `Action::MenuPreview` arm (`src/app.rs`), **delete** the `QueryToEditor` and `FocusEditor` sends. Keep:

```text
Action::Query(vec![preview_query], false, false)
FocusMenu          // already last; stay explicit
```

`QueryToEditor` remains the History / Favorites / F6 path. Menu preview SQL still never opens Parameters ([#15](https://github.com/drydevelopment/rainfrog/issues/15)).

Focus stays Schema so `j`/`k` / `1`–`4` / `d` continue. Results still append a tab ([#12](https://github.com/drydevelopment/rainfrog/issues/12)); the user Tabs to Data to read the grid. Do not steal focus to Data (same as F5).

### Table DDL

Add `Database::preview_table_definition_query(&self, schema: &str, table: &str) -> String` with the same default stub functions already use. Wire `MenuPreview::Definition` + `MenuItemKind::Table` to it.

| Driver | Query |
| --- | --- |
| Postgres | Reconstruct `CREATE TABLE schema.table (…)` from `pg_catalog` (`pg_attribute`, defaults, identity, `pg_get_constraintdef` for PK / UNIQUE / CHECK / FK). One column `definition`. Not `pg_dump`. |
| SQLite | `select sql as definition from sqlite_master where type = 'table' and name = '…'` (schema unused, matching other SQLite previews). |
| MySQL | `show create table \`schema\`.\`table\`` (two columns → `HasResults`; that is the native DDL). |
| DuckDB | `SHOW CREATE TABLE "schema"."table"` if the driver accepts it; else the stub message. |
| Oracle | `select dbms_metadata.get_ddl('TABLE', …) as definition from dual` (best-effort; stub if grants block it). |

Escape identifiers the same way existing `preview_*_query` helpers already do (quote + `replace('\'', "''")` in interpolated strings). Do not add bind APIs.

Menu `d` (not search-focused) sends `MenuPreview::Definition` for whatever is selected. Selected **table** draw adds a Title Case row `[d] DDL` (keep 1–4 order: Rows, DDL, Columns, Constraints, Indexes, RLS Policies). Views/functions do not need a new row; `d` is an alias for their existing Definition action.

### F3 go to object

Bindable `Action::NavigateToObject` in `[keybindings.Editor]`, default `"<F3>"`. Insert and Normal: F-keys already reach Editor (same as F5 / F2). Help label **Go to Object**.

Helper (prefer `src/completion/mod.rs` next to `analyze`, `pub(crate)` `is_identifier_char` / quote helpers) — **word under caret**, not completion’s prefix-before-cursor:

```text
object_at_cursor(text, cursor, driver) -> Option<ObjectRef>
  ObjectRef { schema: Option<String>, name: String }
```

- Expand both directions with identifier characters; include `schema.` when the token sits after a dot.
- Strip matching identifier quotes.
- Visual selection, one line: use the selected text instead of the word under caret.
- Inside comments / string literals: `None` (same lexical skip as completion).

`Menu::select_object(schema: Option<&str>, name: &str) -> bool`:

1. If `schema` is `Some` and names a schema with no matching object, focus that **schema** list (`MenuFocus::Schema`) and return true.
2. Else find table / view / function: prefer current `schema_index` when `schema` is `None` or matches; else scan `table_map` insertion order. Function names: exact, then prefix before `(`.
3. Case: unquoted match is case-insensitive; quoted (quotes already stripped by the helper) is exact.
4. On hit: `reset_search` if the current filter would hide it; set `schema_index`, `MenuFocus::Tables`, `list_state` on that item; `FocusMenu`.
5. On miss: `false`. App shows a sentence-case overlay (`No schema object named 'foo'.`) via the existing error path that does **not** drop result tabs. Stay `Focus::Editor`.

Do not run preview. Do not create a console. Do not move the caret.

### Chrome

- Schema Help: static notes for `/` filter, `1`–`4`, `d` DDL, `y` copy. Title Case labels, uppercase keys.
- Editor Help: a short **Schema** block — F3 jumps to the object under the caret; menu `/` is not editor search.
- README menu table: document `1`–`4`, `d`, `y` (copy is missing today; Enter-preview wording stays, plus “does not replace the query”).
- README query editor: F3 row.
- Compact Schema footer today is `ENTER Preview  / Search  R Reload`. Add `d DDL` only if it still fits; digits stay Help-only if the row is tight.
- `empty_editor_shows_run_hint` must still forbid F3 on the 50-column hint.

---

## PR slices

Stacked off `origin/main`. Merge commits bottom-up. Child `--base` is the parent branch. Do not file `type:slice` issues unless asked. Do not stack on `feat/explain-*`, `feat/export-*`, `feat/parameters-*`, or `feat/scratch-*`.

### PR 1 — Preview without clobber + table DDL

- **Title:** `feat: preview schema objects without replacing the query`
- **Branch:** `feat/explorer-preview` from `origin/main`
- **Dependencies:** none
- **Files:** `src/app.rs` (`MenuPreview` arm), `src/database/mod.rs` + driver `preview_table_definition_query`, `src/components/menu.rs` (`d` + `[d] DDL` row), `CHANGELOG.md`
- **Behavior:** Menu preview no longer `QueryToEditor`. Tables `d` / `MenuPreview::Definition` run a definition query. 1–4 / Enter unchanged except the editor stays put. Focus remains Schema.
- **Tests:** App or extracted helper: MenuPreview path does not emit `QueryToEditor`. Menu `d` on a table sends `MenuPreview::Definition`. Postgres/SQLite/MySQL query strings contain `CREATE TABLE` / `sqlite_master` / `show create table` (no live DB). `nested_table_actions_use_title_case` sees `DDL`. History `I` still `QueryToEditor`.
- **Out of this PR:** F3, README/Help polish (a one-line CHANGELOG **Changed** + **Added** is enough).

### PR 2 — F3 go to object

- **Title:** `feat: jump from the query editor to a schema object`
- **Branch:** `feat/explorer-navigate` from `feat/explorer-preview`
- **Dependencies:** PR 1
- **Files:** `src/action.rs`, `.config/rainfrog_config.toml`, `src/config.rs` if defaults merge, `src/completion/mod.rs` (or tiny helper), `src/components/menu.rs` (`select_object`), `src/components/editor.rs` (dispatch F3), `src/app.rs`, `CHANGELOG.md`
- **Behavior:** F3 selects the matching Schema item and focuses Menu. Miss overlays and stays in Editor. Search filter clears when it would hide the hit. `schema.table`, quoted names, function `foo` vs `foo(int)`. No query.
- **Tests:** `object_at_cursor` table-driven (plain, `schema.name`, quotes, comment/string → None, visual one-liner). `select_object` selects `public.users`, prefers current schema when unqualified, function prefix before `(`, miss returns false. Editor F3 default binding. `Ctrl+b` still PageUp. In-buffer `/` still blocked.
- **Out of this PR:** README/Help beyond a CHANGELOG **Added**.

### PR 3 — Help / README

- **Title:** `docs: document schema DDL and go-to-object`
- **Branch:** `feat/explorer-docs` from `feat/explorer-navigate`
- **Dependencies:** PR 2
- **Files:** `src/popups/help.rs`, `README.md`, Schema footer in `src/app.rs` only if `d` fits, tests in `help.rs` / footer tests
- **Behavior:** Help Schema lists `/`, `1`–`4`, `d`, `y`. Editor Help mentions F3. README menu + query-editor tables. Skip an extra CHANGELOG bullet if PR 1/2 already described the feature (same pattern as explain-docs / export-docs).
- **Tests:** `help_uses_human_labels_and_uppercase_keys` (or a Schema-focus sibling) contains `Go to Object`, `F3`, `DDL`, and not `NavigateToObject`. Empty-editor hint still has no F3.
- **Out of this PR:** nested columns, alias resolution.

---

## Testing Plan

- Unit tests next to `menu.rs`, `app.rs`, and the identifier helper. **No live DB** for bookkeeping, key routing, or SQL-string shape.
- Cover: MenuPreview does not `QueryToEditor`; `d` → Definition; Title Case `DDL`; `object_at_cursor` cases above; `select_object` hit/miss/filter-clear; F3 default bind; `/` still menu filter (`schema_search_gets_printable_keys_before_shortcuts`); History `I` still replaces the buffer.
- After each PR: `make ci` (fmt, clippy `-D warnings`, `cargo test --workspace --all-features`).
- Manual (`make dev`): type a SELECT on `users`, F3 lands on Schema `users` with the query still in the editor; Enter Rows appends a grid and the editor text is unchanged; `d` shows CREATE TABLE as Explain-style text; `/` filter then F3 to a hidden name clears the filter; miss F3 on `SELECT`.

No browser e2e. TestBackend for the selected-table action rows.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres).

### Backend / API

Does not apply. Preview SQL stays strings on the `Database` trait (`sqlx::raw_sql` as today). No new bind APIs.

### Frontend / client

- MenuPreview / `select_object` / `object_at_cursor` are unit-tested (no live DB). TestBackend for `[d] DDL`.
- Existing `cargo test --workspace --all-features` must pass (Query tab click, empty-editor hint, Vim, Parameters, consoles).

### End-to-end

Skip automated e2e. Manual smoke: `make dev`, F3, Enter Rows, `d`, `/`, editor `q` / Tab / F5 / F8.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent (`.rustfmt.toml`). Do not silence clippy.
- Match existing `preview_*_query` interpolation and menu action-row drawing.

### Regressions

| Behavior | Guard |
| --- | --- |
| Query text on preview | PR 1 removes `QueryToEditor` from MenuPreview only. History / Favorites / F6 tests still replace. |
| Result tabs | Menu `Query` still appends; DML/error overlay unchanged. |
| Menu `/` vs editor `/` | Menu filter tests stay. In-buffer `/` stays blocked. |
| `Ctrl+b` PageUp | F3 is a config F-key, not a vim `g`/`Ctrl+b` bind. |
| Empty-editor hint | Still F5 / F9 / F8; assert no F3 (and no F2). |
| Sacred keys / Data `[` `]` `x` / F2 / F10 | Untouched. |
| Parameters skip for menu SQL | `Action::Query` from MenuPreview still bypasses the dialog. |
| Title Case action rows | `nested_table_actions_use_title_case` plus `DDL`. |

Baseline: `make ci` on the branch before calling a PR done. `main` at `0.4.7-dry.5` is expected green (later `origin/main` if #13–#16 have landed).

---

## Implementation order

1. **PR 1 — Preview without clobber + table DDL.** `MenuPreview` arm, `preview_table_definition_query`, menu `d` / `[d] DDL`, CHANGELOG `[Unreleased]` **Changed** (no longer replaces Query) + **Added** (table DDL).
2. **PR 2 — F3.** Identifier helper, `select_object`, default `<F3>`, CHANGELOG **Added**.
3. **PR 3 — README / Help.** Footer only if `d` fits.

Do not commit, push, or open GitHub PRs until asked. Do not `gh issue create` for slices unless asked.

---

## Assumptions

- F3 is free in Editor config (confirmed: no `<F3>` in `.config/rainfrog_config.toml`). F2 is consoles once [#16](https://github.com/drydevelopment/rainfrog/issues/16) is on the base; do not reuse it.
- One-column `definition` results already paint as `DataState::Explain` (header count &lt; 2). View DDL already depends on that; table DDL should match.
- Reconstructing Postgres CREATE TABLE from `pg_catalog` is enough for daily inspect; round-trip `pg_dump` fidelity is a later child, not this epic.
- Unqualified F3 preferring the Schema pane’s current schema matches how the menu is already a “current schema” UI (`h`/`l`).
- Staying on Schema after preview matches today (FocusMenu last) and keeps digit/`d` chaining.

---

## Open questions

Leftovers only. Do not re-open sacred keys, Title Case, Results-only preview, action-expansion (no nested columns), or F3 vs `gd`.

- Nested column names under a table (rejected for this epic; later child of #17 if the pane feels empty).
- Alias / CTE resolution for F3.
- Opening DDL into a disposable scratch instead of Explain-style Results.
- Postgres DDL comments / storage / GRANT.
- Ctrl-click an identifier (mouse hit-test in the editor).

---

## Changelog / release notes (when it ships)

Under `[Unreleased]`. Do not invent a cut number.

- PR 1 **Changed:** Schema preview no longer replaces the query editor.
- PR 1 **Added:** Table DDL (`d`) for Postgres / SQLite / MySQL (best-effort elsewhere).
- PR 2 **Added:** F3 jumps from the identifier under the caret to that Schema object.
- PR 3 folds README / Help; skip an extra Added unless PR 1/2 wording is incomplete.
