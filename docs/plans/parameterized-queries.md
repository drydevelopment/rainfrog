# Parameterized / console-style queries

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.6 via #38–#40 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-21 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#15](https://github.com/drydevelopment/rainfrog/issues/15) |
| **Crate** | `rainfrog` 0.4.7-dry.5 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.6](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.6). |

---

## Decisions (locked 2026-12-21)

| Topic | Decision |
| --- | --- |
| Placeholder syntax | Driver-aware **console** parameters, **substituted** (not sqlx binds). Postgres: `$1` `$2` … only — never treat `?` as a parameter (jsonb `?` operator). MySQL / SQLite / DuckDB: positional `?`. Oracle: `:name`. Named `:name` (word after colon) is also sugar on every driver so repeats share one value (DataGrip named params). Out: `${name}`, `%foo`, `?1` JDBC-style, DataGrip regex kitchen sink, in-string substitution. |
| Detection | Scan tokens from the dialect tokenizer already used in `src/sql_script.rs` (`sqlparser` 0.62 `Tokenizer::new(dialect, sql).with_unescape(false)`). Skip string literals, comments, quoted identifiers. Do not regex the raw SQL. `$n` / `:name` with the same spelling are one field; each `?` is its own positional slot (`?1`, `?2`, …) in statement order. |
| Execution | DataGrip user parameters are straightforward replacement, not JDBC binds. Drivers already send `sqlx::raw_sql(query)` (`start_query(query: String)`). Substitute the typed value into the SQL string, then the existing Query / QueryScript / EXPLAIN wrap path. Do not add bind APIs to the `Database` trait this epic. |
| Value typing | Each field is a SQL fragment as typed. Hint: `'text'`, `42`, `NULL`, `now()`. No type column, no auto-quoting. Empty field stays empty (user can type `NULL`). |
| Prompt UI | New overlay `src/popups/parameters.rs`, Title Case title `Parameters`, `PopUpKind::List`. Editor Vim is not involved (`Focus::PopUp` already captures keys; `[keybindings.PopUp]` has no Tab). Field nav: Tab / Shift+Tab / Up/Down only — `j`/`k` **insert** (this is a text field, not ExecuteChooser). Typing goes to the focused field (paste via existing `handle_paste_events`). Enter submits if every placeholder has a non-empty value (whitespace-only is empty). Esc / `PopUpPayload::Cancel` returns to Editor and does not run. Do not steal `q` / `Alt+q` abort, Normal Ctrl+c quit, Ctrl+f / Alt+f favorites, Tab/Shift+Tab *outside* the popup, F5 / Ctrl+Enter execute, F8 format, Insert Ctrl+u grouped format undo. In-buffer `/` `n` `N` `*` stays blocked. |
| Last values | In-memory map for the process, keyed by placeholder label (`$1`, `:id`, `?1`). Pre-fill the dialog. Not persisted to disk (DataGrip does not persist across sessions). No extra re-run chord this epic: F5 always opens the dialog when the target SQL has parameters; Enter is re-run with last (edited) values. |
| F5 / run-current | After the execute chooser (if any) resolves to one statement or visual selection, if that SQL has parameters, show Parameters *before* ConfirmQuery / start_query. Then send substituted SQL on the existing `Action::Query` path (DML still gets ConfirmQuery). Menu preview queries are never parameterized. |
| F9 / run-buffer | One dialog for the whole script: union of named labels (`$1`, `:id`) plus positional `?` slots in script order. Substitute per statement, then existing `Action::QueryScript` (one History entry, stop-on-first-error, ConfirmScript still first if dangerous DML). If no statement has parameters, F9 is unchanged. Do not prompt per statement mid-script. |
| F10 / F7 | F10 / Shift+F10: same F5 target; if parameters, prompt then wrap the filled SQL. F7 bypass: still tokenize and prompt; substituted SQL then ConfirmBypass. |
| History / Output | Record the *substituted* SQL (what actually ran). The editor buffer keeps the template. |
| Persistence / drivers | Tabs, Output, result-set cap unchanged. No stored-proc debugger. No bind-from-grid. |

Product owner: Doug Yoder. When DataGrip, Neovim, and upstream disagree, DataGrip-in-the-TUI wins. Sacred keys and Title Case chrome stay locked (do not re-open them).

---

## Overview

Rainfrog can run the caret statement (F5), a visual selection, or the whole buffer (F9), and it can wrap that SQL for EXPLAIN (F10 / Shift+F10 once [#13](https://github.com/drydevelopment/rainfrog/issues/13) is on the base). None of those paths prompt for values. A console-style `SELECT * FROM t WHERE id = $1` either fails at the server or, for `?`, collides with Postgres jsonb operators.

This epic is DataGrip’s **User Parameters** dialog in the TUI: detect placeholders in the SQL that is about to run, collect values without touching editor Vim, substitute them as text, then use the execute path that already exists.

Three stacked PRs off `origin/main`:

1. **Detect + Parameters popup + F5.** Helper, unit tests, F5 / chooser / visual selection.
2. **Last values + F9 + F10/F7.** Prefill, one script dialog, wrap/bypass use the same prompt.
3. **Chrome.** README, Help, footer only if it still fits.

Do not start a stored-procedure debugger, bind-from-grid, sqlx bind APIs, or a new F-key for re-run.

---

## Background

### No parameter support exists

`Database::start_query(&mut self, query: String, bypass_parser: bool)` and `start_script(Vec<ScriptStatementExec>)` take SQL strings (`src/database/mod.rs`). Postgres / MySQL / SQLite send `sqlx::raw_sql(query).fetch_many`. DuckDB and Oracle also take a `String`. There is no bind list on the trait and no placeholder scan in the editor.

### Execute path today

`Editor::dispatch_submit` (`src/components/editor.rs`) resolves visual selection, else the sqlparser statement under the caret, else `Action::ShowExecuteChooser`. That becomes `Action::Query(lines, false, bypass)` or the chooser.

`Editor::dispatch_buffer` splits on `;` via `sql_script::split_script` and sends `Action::QueryScript`.

`App` (`src/app.rs`):

1. F7 (`bypass && !confirmed`) → `ConfirmBypass`, then `Action::Query(..., true, true)`.
2. Else `get_execution_type` → `ConfirmQuery` for dangerous DML, `start_tx`, or `database.start_query`.
3. Script: `ConfirmScript` when needed, then `database.start_script`.
4. `MenuPreview` builds a preview string and sends `Action::Query` directly. Those queries are never parameterized.

History (`add_to_history`) and Output (`append_log_entry` / `last_submitted_sql`) record whatever string `Action::Query` / `QueryScript` carried. After substitution they must record the filled SQL; the textarea is not rewritten.

### Tokenizer already skips strings and comments

`src/sql_script.rs` splits on `;` with:

```text
Tokenizer::new(dialect, sql).with_unescape(false).tokenize_with_location()
```

Reuse that tokenizer for placeholder detection so strings, comments, and dollar-quoted bodies are not scanned as SQL. sqlparser 0.62 (`Cargo.toml`) already distinguishes:

| Token | Meaning for this epic |
| --- | --- |
| `Placeholder("$1")` | Postgres `$n` (and similar `$…` that is not a dollar-quote). |
| `Placeholder("?")` | Positional `?` on MySQL / SQLite / DuckDB / Generic. |
| `Placeholder("?1")` | JDBC-style — **out**, ignore. |
| `Question` / `QuestionPipe` / … | Postgres jsonb / geometric `?` family (`supports_geometric_types`). **Never** a parameter. |
| `DollarQuotedString` | `$tag$…$tag$` — skip (in-string). |
| `Colon` then `Word` | `:name`. `DoubleColon` is `::` cast, not a parameter. |
| `SingleQuotedString` / `DoubleQuotedString` / comments / quoted `Word` | Skip. |

Do not regex the raw SQL. `quoted_semicolon_does_not_split` / `line_comment_semicolon_does_not_split` in `sql_script.rs` are the same tokenizer contract.

### Text-input and list popups

`PopUp` lives in `src/popups/mod.rs`. Payloads close the overlay; App then acts. Do not overload `ConfirmQuery`.

| Popup | Pattern |
| --- | --- |
| `name_favorite.rs` | Char / Backspace / Enter / Esc + `handle_paste_events`. Unknown keys ignored. `q` is not AbortQuery here. |
| `execute_chooser.rs` / `export_chooser.rs` | `PopUpKind::List`, j/k / Up/Down, Enter, Esc. |
| Parameters (this epic) | Hybrid: List chrome + one editable field per placeholder. |

App already routes paste to `popup.handle_paste_events` when a popup is open.

`[keybindings.PopUp]` (`.config/rainfrog_config.toml`) only binds Ctrl-c, `?`, F1. Tab is therefore available **inside** the popup without stealing pane-cycle Tab. `q` is **not** bound on PopUp, so typing `q` in a value is fine. Ctrl-c still quits (already true of NameFavorite / Execute). That is OK.

`Focus::PopUp` captures keys before components (`app.rs`: if a popup is set, focus is forced to PopUp; `keybinding_action` returns `None` for unbound PopUp keys so `handle_key_events` sees them). Editor Vim is not involved.

### F-keys already taken in Editor

`.config/rainfrog_config.toml` `[keybindings.Editor]`: F5 current, F6 external, F7 bypass, F8 format, F9 buffer. F10 / Shift+F10 are the [#13](https://github.com/drydevelopment/rainfrog/issues/13) explain wrap on the same F5 target (on `origin/main` once that epic lands). Do not add a new F-key for re-run.

Empty-editor hint (`paint_empty_editor_hint` in `editor.rs`) is `F5 Run current · F9 Run buffer · F8 Format` (44 chars) on a 50-column TestBackend. F5 / F9 / F8 must stay. Parameters is documented in Help, not that strip.

### DataGrip (what we take)

Settings → Database → Query Execution → User Parameters. Execute shows a dialog. Named vs positional. “Review parameters before execution” keeps last values **in memory** and shows them next time; values are **not** persisted across IDE restarts. Replacement is textual (the array example types SQL into the value). Rainfrog matches that: fragments as typed, session map, no disk, no JDBC binds.

---

## Goals / Non-goals

**Goals**

- Detect driver-aware placeholders in the SQL that F5 / F9 / F7 / F10 actually run.
- `Parameters` overlay (Title Case) collects values without touching editor Vim.
- Substitute as text, then existing Query / QueryScript / ConfirmQuery / ConfirmBypass / ConfirmScript / EXPLAIN wrap.
- Last values pre-fill the dialog for this process; F5 with parameters always opens it; Enter runs.
- History and Output show filled SQL; the editor keeps the template.
- Sacred keys and Title Case chrome stay.

**Non-goals**

- Full stored-procedure debugger.
- Binding parameters from a results grid (data editor).
- sqlx / native bind APIs on `Database`.
- Auto-quoting, a type column, or inferring `text` vs `int`.
- `${name}`, `%foo`, JDBC `?1`, DataGrip regex parameter patterns.
- Substituting inside string literals or comments.
- Persisting last values to disk.
- A new re-run F-key or chord.
- Prompting once per statement mid-script.
- Parameterizing menu preview queries.
- Changing result-set tabs, the 10-tab cap, or Output.

---

## Design

### Helper (`src/parameters.rs`)

`main.rs` `pub mod parameters`. Keep scanning and splicing out of `app.rs` / `editor.rs`.

```text
Placeholder { label: String, span: Range<usize> }
  // label: "$1" | ":id" | "?1"
find_placeholders(sql, driver) -> Vec<Placeholder>   // occurrence list
parameter_fields(placeholders) -> Vec<String>        // unique named + positional labels
substitute(sql, placeholders, values_by_label) -> String
```

`find_placeholders` tokenizes with `get_dialect(driver)` and the same `Tokenizer::new(…).with_unescape(false)` as `split_script`. Walk `Token` (with locations → byte spans):

1. Skip trivia, comments, string literals (`SingleQuotedString`, `DoubleQuotedString`, `DollarQuotedString`, national/hex/escaped/unicode strings), and `Word` with `quote_style`.
2. Postgres: `Placeholder` matching `^\$[1-9][0-9]*$` only. Ignore `?`, `Question*`, JDBC `?n`, `$tag` that is not `$n`.
3. MySQL / SQLite / DuckDB: `Placeholder("?")` only, labeled `?1`, `?2`, … in encounter order. Ignore `$n` and JDBC `?n`.
4. Oracle: no `?`, no `$n`.
5. Every driver: `Colon` immediately followed by an unquoted `Word` → label `:name` (the word’s spelling). `DoubleColon` / `:=` are not parameters. Space between `:` and the name is not a parameter.

Same spelling (`$1`, `:id`) → one field; each `?` is its own slot. F9: run `find_placeholders` per `split_script` statement, union named labels in first-seen order, number `?` across the **script** in order.

Substitute by **span**, not `str::replace`, so `$1` does not eat `$10`. Splice from the end. The typed value is inserted verbatim (including quotes the user typed).

If tokenize fails, treat the SQL as having **no** placeholders and run it unchanged (today’s path). Do not regex a fallback.

### Parameters popup

`src/popups/parameters.rs`, `PopUpKind::List`, `get_title` → `" Parameters "` (spaces like `" Execute "`).

- One row per field: label + the current value. Focused row is the edit target.
- Hint in CTA: `'text', 42, NULL, now()`.
- Actions: `TAB next  ENTER run  ESC cancel` (sentence-case labels; glyphs uppercase).
- Nav: Tab / Shift+Tab / Up / Down change the focused field. `j` / `k` insert like any other letter (values are SQL; ExecuteChooser’s j/k list-nav would steal `jack` / `NULL`). `q` inserts. Backspace deletes. Paste goes to the focused field and is **not** NameFavorite-sanitized (quotes, spaces, and punctuation are SQL).
- Enter: if every field is non-empty after trim, emit payload; otherwise stay open. Whitespace-only is empty. Empty last-values on first open means Enter is a no-op until the user types.
- Esc → `PopUpPayload::Cancel`. App `set_focus(Focus::Editor)` (do not run). NamedFavorite’s `last_focused_component()` is fine in practice for F5-from-Editor; still restore Editor explicitly as locked.

New payload (do not reuse `ConfirmQuery`):

```text
PopUpPayload::SubmitParameters {
  statements: Vec<String>, // already substituted
  bypass: bool,
  script: bool,            // QueryScript vs Query
  wrap: Option<…>,         // F10 / Shift+F10; None on F5/F9/F7
}
```

App then sends existing `Action::Query` or `Action::QueryScript { confirmed: false, … }` (and, for wrap, apply the #13 helper to the filled string **before** Query). DML still hits ConfirmQuery / ConfirmScript. F7 still hits ConfirmBypass **after** fill.

### Where to intercept

Do **not** scan inside `Action::Query` itself: `MenuPreview` also sends `Query`. Intercept only editor-originated SQL:

| Origin | After target SQL is known | If placeholders |
| --- | --- | --- |
| F5 / Ctrl+Enter / visual | `dispatch_submit` → `Query` or chooser | `ShowParameters` instead of `Query` |
| Execute chooser, not Entire Buffer | `SubmitQuery { buffer: false }` | same |
| Execute chooser Entire Buffer / F9 | `QueryScript` | one union dialog (PR 2) |
| F7 | same F5 target, `bypass: true` | prompt, then ConfirmBypass (PR 2) |
| F10 / Shift+F10 | same F5 target | prompt, wrap filled SQL, then Query (PR 2) |
| Menu preview | `Action::Query` from `MenuPreview` | never |

PR 1 can introduce `Action::ShowParameters { sql: Vec<String>, bypass, script, wrap }` so Editor and the chooser payload share one App handler. Editor Vim stays on the template.

`confirmed: true` Query (post-ConfirmQuery / ConfirmBypass) must **not** reopen Parameters.

### Last values (PR 2)

`HashMap<String, String>` on `App` (process lifetime). Key = label. On open, pre-fill each field. On successful Enter, write the map. Not in config, not on disk. F5 with parameters always shows the dialog; there is no silent re-run chord.

### F9

`split_script` as today. If **no** statement has placeholders, `QueryScript` unchanged. Else one dialog: named union + `?` slots in script order. Substitute **per statement**, then `QueryScript` (one History entry, stop-on-first-error, ConfirmScript still first if dangerous DML). Do not prompt mid-script.

### F10 / F7

Reuse the F5 target resolver (visual, else caret statement, else chooser without Entire Buffer for explain). Tokenize and prompt on that template. Then:

- F7: filled SQL → existing ConfirmBypass path.
- F10 / Shift+F10: wrap the **filled** SQL with the existing explain helper from #13, then `Action::Query`. Do not wrap the template and then substitute (placeholders inside `EXPLAIN …` still need the same spans; wrapping after fill matches “what actually ran”).

If this stack is implemented before #13 is on `origin/main`, F7 and F9 still ship in PR 2; the F10 hook is the same intercept plus wrap when `wrap_explain` exists on the base. Do not invent a second execute path.

### History / Output / tabs

`add_to_history` and `last_submitted_sql` / `append_log_entry` already see the Query / QueryScript string. After this epic that string is substituted. Result-set tabs, cap 10, and Output `o` / `r` are untouched.

---

## PR slices

Stacked off `origin/main`. Merge commits bottom-up. Child `--base` is the parent branch. Do not file `type:slice` issues unless asked.

### PR 1 — Detect + Parameters popup + F5

- **Title:** `feat: prompt for query parameters on F5`
- **Branch:** `feat/parameters-f5` from `origin/main`
- **Dependencies:** none
- **Files:** `src/parameters.rs` (new), `src/main.rs`, `src/popups/parameters.rs` (new), `src/popups/mod.rs`, `src/app.rs`, `src/components/editor.rs`, `src/action.rs` as needed, `CHANGELOG.md`
- **Behavior:** Pure helper finds placeholders and substitutes. F5 / chooser (single statement) / visual selection opens Title Case `Parameters` when the target SQL has parameters; Enter runs substituted SQL on `Action::Query`. Empty last-values the first time (Enter does nothing until every field has a non-empty value). Esc returns to Editor and does not run. Menu preview still skips the dialog. Editor buffer unchanged.
- **Tests:** Helper table: strings/comments skipped; Postgres ignores `?` (jsonb); named `:id` once; positional `?` counted; `$1` vs `$10` splice; JDBC `?1` ignored; tokenize-fail → no placeholders. Popup: Tab/Up/Down move fields, `j`/`k`/`q` insert, Enter blocked when empty, Enter emits filled SQL, Esc cancels, paste unsanitized. App: F5 with `$1` sets the popup and does **not** call `start_query` until Enter.
- **Out of this PR:** last-values map, F9 union dialog, F10 wrap, F7 ConfirmBypass ordering, README.

### PR 2 — Last values + F9 + F10/F7

- **Title:** `feat: reuse last parameter values on F9, F10, and F7`
- **Branch:** `feat/parameters-script` stacked on `feat/parameters-f5`
- **Dependencies:** PR 1
- **Files:** `src/app.rs`, `src/popups/parameters.rs`, `src/parameters.rs` (script union), `src/components/editor.rs` as needed, explain wrap call site when present, `CHANGELOG.md`
- **Behavior:** Pre-fill the dialog from the in-memory map; Enter updates it. F9: one dialog for the whole script, substitute per statement, then `QueryScript`. F10 / Shift+F10: same F5 target, prompt, wrap filled SQL. F7: tokenize and prompt, then ConfirmBypass with filled SQL. History / Output show filled SQL. Chooser Entire Buffer uses the same union dialog as F9.
- **Tests:** Prefill on second F5; F9 two statements sharing `$1` is one field; F9 two `?` are `?1`/`?2`; no-param F9 unchanged; F7 opens Parameters before ConfirmBypass; F10 wrap (when on base) sees filled SQL. History fixture is substituted, not the template.
- **Out of this PR:** README / Help / footer copy; disk persistence.

### PR 3 — Chrome

- **Title:** `feat: document parameterized queries`
- **Branch:** `feat/parameters-docs` stacked on `feat/parameters-script`
- **Dependencies:** PR 2
- **Files:** `README.md` (query-editor table / a short parameters note), `src/popups/help.rs` (static Editor note, same pattern as Data’s Export block), `CHANGELOG.md` as needed
- **Behavior:** Help describes Parameters: F5/F9/F7/F10 open it when the SQL has placeholders; values are SQL fragments; last values stay in memory this session. Footer / empty-editor hint: do **not** overflow the 50-column empty-editor hint; F5 / F9 / F8 must stay; Parameters lives in Help. F-key lines in README stay; add a sentence that placeholders prompt.
- **Tests:** Help assertion that the Editor overlay mentions Parameters (and still mentions F5 / Run current). `empty_editor_shows_run_hint` still sees F5 and does not require a Parameters key on the strip.
- **Out of this PR:** auto-quote, `${}`, bind APIs, persist-to-disk.

---

## Testing Plan

- Helper: table-driven unit tests in `src/parameters.rs` (no live DB). Strings, comments, quoted identifiers skipped; Postgres `$1::int` prompts, jsonb `?` does not; MySQL `?` counted; `:id` used twice is one field; `?` slots `?1`/`?2`; `$1` vs `$10`; JDBC `?1` ignored; dollar-quoted `$tag$ $1 $tag$` does not yield `$1`; substitute inserts `'text'` / `NULL` / `now()` as typed.
- Popup: same style as `name_favorite` / `execute_chooser` — Tab/arrow nav, `j`/`k` insert, paste, empty Enter, Esc `Cancel`, Enter `SubmitParameters`.
- App intercept: F5 with `$1` does not call `start_query` until Enter; Esc leaves `query_task_running` false; menu preview with a coincidental `$1` in generated SQL is out of scope but MenuPreview must not open Parameters. Optional sqlite in-memory if driver tests already exist; **not** required for the helper.
- After each PR: `make ci` (fmt, clippy `-D warnings`, `cargo test --workspace --all-features`).
- Manual (`make dev`, Postgres): `SELECT $1::int` → dialog → `1` → grid; jsonb `?` does not prompt; F9 two statements sharing `$1`; Esc cancels; editor Vim (motions, F8, Insert Ctrl+u) unchanged; F5 / Tab outside the popup unchanged.

No browser e2e. TestBackend only if a draw assertion is the bug.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres).

### Backend / API

Does not apply. Detection and substitute are pure functions of SQL + driver + typed fragments. Execution stays `start_query(String)` / `start_script`. No new `Database` methods.

### Frontend / client

- Helper and popup are unit-tested (no live DB). TestBackend only if a draw assertion is the bug.
- Cover: detect + substitute table; popup keys; App intercept so F5 with `$1` does not `start_query` until Enter; F9 union; Esc cancel.
- Existing `cargo test --workspace --all-features` must pass (execute chooser, script split, footer, Help).

### End-to-end

Skip automated e2e. There is none. Manual smoke: `make dev`, `$1` dialog, jsonb `?`, F9 shared `$1`, Esc, Vim/F8.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent (`.rustfmt.toml`). Do not silence clippy.
- Match surrounding popup / `sql_script.rs` tokenizer / `export.rs` helper patterns.

### Regressions

| Behavior | Guard |
| --- | --- |
| jsonb `?` on Postgres | Helper test: `?` is not a field. |
| Menu preview | Does not go through `ShowParameters`. |
| ConfirmQuery / ConfirmScript / ConfirmBypass | Still after fill; DML copy shows filled SQL. |
| Empty-editor hint | Still F5 / F9 / F8; 50-column TestBackend. |
| Sacred keys / in-buffer search | Untouched. `/` `n` `N` `*` stay blocked. `q` still abort **outside** PopUp; inside Parameters `q` types. |
| F5 / Ctrl+Enter / F8 / F9 / F6 | Editor bindings unchanged; Parameters is not a new F-key. |
| Result tabs / cap 10 / Output | Untouched. |
| Editor buffer | Template stays; History is filled SQL. |

Baseline: `make ci` on the branch before calling a PR done. `main` at `0.4.7-dry.5` is expected green.

---

## Implementation order

1. **PR 1 — Detect + F5 popup.** `src/parameters.rs` + tests, Parameters overlay, F5/chooser/visual, CHANGELOG `[Unreleased]` **Added**.
2. **PR 2 — Last values + F9 + F10/F7.** Prefill map, script union, wrap/bypass. CHANGELOG **Added** or **Changed** as appropriate.
3. **PR 3 — README / Help.** Footer unchanged unless a phrase still fits beside F5/F9/F8 (it will not; keep Help).

Do not commit, push, or open GitHub PRs until asked. Do not `gh issue create` for slices unless asked.

---

## Assumptions

- sqlparser 0.62 `PostgreSqlDialect` tokenizes jsonb `?` as `Token::Question` (and `?|` / `?&` as related tokens), not `Placeholder`. Unit tests lock that; if a dialect change ever emits `Placeholder("?")` on Postgres, the driver filter still drops it.
- `$n` means `$` plus a positive integer (`$1`, `$2`, …). `$0`, `$body`, and dollar-quote tags are not console parameters.
- `:name` is a `Colon` token immediately followed by an unquoted identifier `Word`. Casts (`::int`) are `DoubleColon`.
- Typed values are untrusted SQL fragments by design (same as typing them into the editor). This is a local TUI, not a bind protocol.
- One process-wide last-values map is enough (not per connection / per file). DataGrip’s session memory is the reference.
- F10 wrap applies to filled SQL when #13’s helper is on the base branch this stack uses. F7 exists on current `main` as `SubmitEditorQueryBypassParser`.
- Tokenizer error → run as today, no dialog.
- Parameters is a text field: Tab / arrows move, `j`/`k` insert. Do not copy ExecuteChooser’s j/k list-nav.

---

## Open questions

Leftovers only. Do not re-open sacred keys, Title Case, or the locked syntax/execution table.

- Persist last values across process restarts (DataGrip does not; skip unless someone asks later).
- Auto-quoting / a type column (`text` vs `int` without typing `'`).
- `${name}`, `%foo`, JDBC `?1`, or DataGrip regex patterns.
- `Database` bind APIs instead of textual substitute.
- Per-connection or per-buffer last-value maps.
- Prompting once per statement mid-script (explicitly out).

---

## Changelog / release notes (when it ships)

Under `[Unreleased]`. Do not invent a cut number.

- PR 1 **Added:** F5 / run-current prompts for `$n` / `?` / `:name` values (Parameters overlay) and runs the substituted SQL.
- PR 2 **Added:** last values pre-fill the dialog; F9 uses one dialog for the script; F7 / F10 use the same prompt. (If PR 1 wording already covers “placeholders,” prefer a **Changed** bullet for last values + F9.)
- PR 3 folds README / Help copy; skip an extra Added unless PR 1/2 wording is incomplete.
