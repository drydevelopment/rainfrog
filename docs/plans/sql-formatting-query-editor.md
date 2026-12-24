# SQL Formatting in the Query Editor

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.1 via #1–#2 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-04 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Crate** | `rainfrog` 0.4.7 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |

---

## Overview

rainfrog's query editor (`src/components/editor.rs`, `ratatui-textarea` + vim bindings in `src/vim.rs`) has no way to pretty-print SQL in place. The user wants a keybinding that formats the current editor buffer, with **built-in `sqlformat` 0.5.1 as the default engine** (in-process, no Python, no extra binary) and an **optional external CLI** (`stdin` SQL → `stdout` SQL) for sqlfluff or anything else.

This design specifies three incremental slices:

1. **Phase 1 / PR 1:** `FormatQuery` action + Editor keybinding + `[formatter]` config + in-process `sqlformat`. Usable with zero extra tools.
2. **Phase 1 / PR 2:** `engine = "command"` subprocess path (timeout, cwd, error handling).
3. **Phase 2 / PR 3 (later):** named `engine = "sqruff"` on top of the command path. **No `sqruff` / `sqruff-lib` crate dependency in PRs 1–2.**

The editor/action/keybinding path is built once in PR 1 so later engines plug in without rewriting dispatch. Failures never clobber the buffer. PR 1 formats the **whole editor buffer only**. Success replaces the buffer with `select_all` + `cut` + `insert_str` (two public `History` entries in ratatui-textarea 0.9.2) and rainfrog groups them so one Normal-mode `u` restores the pre-format text. Visual-selection formatting is deferred.

---

## Background & Motivation

### Current state

- Query text lives in `Editor.textarea: TextArea` (`src/components/editor.rs`).
- Execute is `Action::SubmitEditorQuery` / hardcoded `Alt+Enter`; visual mode can submit only the selection via `Editor::query_lines_to_submit()`.
- Long-form editing is `Action::RequestExternalEditor` → `Action::EditQueryExternally(Vec<String>)` → `external_editor::edit_query` (tempfile + `VISUAL`/`EDITOR` + `tokio::task::spawn_blocking`) → `Action::QueryToEditor`.
- Errors from that path are shown in the results pane as `DataState::Error(eyre::Report)` via `App::set_data_state` — there is no toast/status-bar channel. `Action::Error(String)` exists but is unused.
- Keybindings are per-`Focus`, deserialized from TOML, and merged with defaults by `KeyBindings::merge_defaults` (`or_insert`: user wins, including `""` → `Action::NoOp`).

There is no formatter crate, no `[formatter]` config, and no `FormatQuery` action.

### Pain points

- Reformatting in `$EDITOR` and pasting back is the only option today; `QueryToEditor` rebuilds a new `TextArea::from(lines)`, which **wipes undo history** and must re-apply `set_search_pattern`.
- sqlfluff is the gold-standard layout engine but is Python, AST + 70+ rules, 25+ dialects, and requires a project `.sqlfluff`. It must not be on the default path.
- `sqlformat` (Rust port of sql-formatter-plus) is a tokenizer pretty-printer: fast, in-process, MSRV 1.84 (compatible with rainfrog 1.89), always returns a `String` (best-effort; does not fail on unparsable SQL). Dialects are only `Generic`, `PostgreSql`, `SQLServer`. It will not read `.sqlfluff` and will not match sqlfluff layout.
- sqruff (https://github.com/quarylabs/sqruff) is the later dialect-aware option (reads `.sqlfluff` / `.sqruff`). It is explicitly **out of PR 1**.

### Fork constraints

- Additive files and additive config/action/keybinding changes only. No drive-by refactors.
- Preserve MIT license and original copyright (`LICENSE`, `Cargo.toml` authors/repository can stay as-is for mergeability).
- Do not rename the crate or binary.
- Stay mergeable with `upstream/main`: new module `src/formatter.rs` modeled on `src/external_editor.rs`.

---

## Goals & Non-Goals

### Goals

- Default-on, in-process SQL formatting via `sqlformat` 0.5.1. No Python, no sqlfluff, no extra binary required.
- New unit action `FormatQuery` bound under `[keybindings.Editor]`, merged like every other action.
- `[formatter]` table in `rainfrog_config.toml` covering engine, sqlformat knobs, and (from day one) fields that PR 2/3 will honor so serde/defaults do not break.
- Map `cli::Driver` → `sqlformat::Dialect` when `dialect` is unset.
- Optional external formatter command in PR 2: user-specified argv, SQL on stdin, formatted SQL on stdout, configurable timeout and working directory (so project `.sqlfluff` can be discovered).
- Keep the TUI responsive (do not `tui.exit()`; do not `.await` a 15s CLI on the event loop).
- On success: replace the **entire editor buffer** and make one Normal-mode `u` restore the pre-format text (rainfrog groups the two ratatui-textarea history entries; there is no public one-step replace API).
- On failure (timeout, non-zero exit, empty stdout, missing binary, buffer changed mid-flight): **leave original SQL**, show a clear error in the results pane (`DataState::Error`).
- Tests for option mapping, dialect-from-driver, empty editor, and (PR 2) fake CLI / timeout / non-zero / missing binary.
- Phase 2 door: `engine = "sqruff"` is a valid config value in PR 1 serde; implementation is PR 3.

### Non-Goals

- Vendoring Python, embedding sqlfluff, or adding a plugin system.
- Taking a `sqruff` / `sqruff-lib` crate dependency in PR 1 or PR 2.
- Format-on-type. Format-on-execute is a config stub defaulting to `false` and ignored until a later PR.
- `sqlformat::QueryParams` interpolation (editor SQL is already concrete).
- Rebinding hardcoded editor keys (`Alt+f` / `Ctrl+f` save-favorite, `Alt+Enter` execute) in this work.
- Renaming the crate/binary, rewriting `QueryToEditor`, or changing external-editor behavior.
- Matching sqlfluff layout with the default engine. Users who need that use `engine = "command"` (or later `sqruff`).
- Visual-selection / visual-line / visual-block formatting in PR 1 (see “Visual selection (deferred)”). Format-on-save of files on disk, or a workspace formatter for files outside the editor buffer.

---

## Proposed Design

### High-level architecture

```mermaid
flowchart LR
  Key["Editor keybinding F8"] --> FQ["Action::FormatQuery"]
  FQ --> Ed["Editor::update"]
  Ed -->|"lines + generation"| RFQ["Action::RequestFormatQuery"]
  RFQ --> App["App action loop"]
  App -->|"tokio::spawn, TUI stays up"| Fmt["formatter::format_query"]
  Fmt -->|"engine = sqlformat"| SF["sqlformat::format in spawn_blocking"]
  Fmt -->|"engine = command (PR 2)"| CLI["tokio::process stdin/stdout + timeout"]
  Fmt -->|"engine = sqruff (PR 3)"| SQ["sqruff fix - (PATH or command override)"]
  SF --> Done
  CLI --> Done
  SQ --> Done
  Done{"Result"} -->|"Ok + generation matches"| Apply["Action::ApplyFormattedQuery"]
  Done -->|"Err + generation"| Fail["Action::FormatQueryFailed"]
  Apply --> Replace["select_all + cut + insert_str; group undos"]
  Fail --> Data["App::set_data_state DataState::Error"]
```

This is the external-editor split (`RequestExternalEditor` / `EditQueryExternally` / `QueryToEditor`) with two deliberate differences:

| External editor (`src/external_editor.rs`) | Formatter (`src/formatter.rs`) |
| --- | --- |
| `tui.exit()` then `edit_query(...).await` then `tui.enter()` | TUI stays in alternate screen |
| Blocks the action loop while `$EDITOR` is open (acceptable: user is in vim) | `tokio::spawn` so Tick/Render/keys keep flowing |
| Result applied with `QueryToEditor` → `TextArea::from(lines)` (wipes undo) | `ApplyFormattedQuery` → `cut`+`insert_str` plus Editor-grouped `u` / Insert `Ctrl+u` (see Undo grouping) |
| Launch errors become `set_data_state(Some(Err(...)), None)` | Same error surface |

### Action vocabulary

Add these variants to `src/action.rs` next to the existing editor actions. Serde is by variant name (`Display` + `Deserialize`); adding variants is non-breaking for config.

```rust
// src/action.rs — additive, grouped with the existing editor actions
RequestExternalEditor,
EditQueryExternally(Vec<String>),
FormatQuery, // keybinding unit action (TOML: "FormatQuery")
RequestFormatQuery { lines: Vec<String>, generation: u64 }, // Editor → App (not bindable)
ApplyFormattedQuery { lines: Vec<String>, generation: u64 }, // App → Editor
FormatQueryFailed { message: String, generation: u64 }, // App + Editor
Query(Vec<String>, bool, bool),
QueryToEditor(Vec<String>),
```

`FormatQuery` is the only new bindable action. Payload variants must not appear in `[keybindings.*]`; unknown action names already fail deserialize (`config.rs` test `test_invalid_non_empty_action_is_an_error`).

Disable with the existing tombstone:

```toml
[keybindings.Editor]
"<F8>" = ""    # serde rename "" → Action::NoOp; merge_defaults will not overwrite
```

### Default keybinding: `<F8>`, not `<Alt-f>`

`<Alt-f>` was the example in the prompt. **It cannot be the default.** `Editor::transition_vim_state` hardcodes save-to-favorites on `Alt+f` (all modes) and `Ctrl+f` (non-Insert):

```343:347:src/components/editor.rs
      Input { key: Key::Char('f'), alt: true, .. } => {
        if let Some(sender) = &self.command_tx {
          sender.send(Action::RequestSaveFavorite(self.textarea.lines().to_vec()))?;
        }
      },
```

`App::keybinding_action` runs **before** component key handling and consumes the event. Binding `FormatQuery` to `<Alt-f>` would silently steal save-favorite, while `footer_help_text` still advertises `[<ctrl + f>|<alt + f>] save query to favorites` (hardcoded, not config-driven). `RequestSaveFavorite` is not a bindable `Action` today.

`<F8>` matches the existing function-key cluster:

| Key | Action |
| --- | --- |
| `F5` | `SubmitEditorQuery` |
| `F6` | `RequestExternalEditor` |
| `F7` | `SubmitEditorQueryBypassParser` |
| **`F8`** | **`FormatQuery`** (new) |

`F8` works in Insert and Normal because configured bindings are consumed in `App::keybinding_action` before `Editor::handle_events`, same as `F5`/`F6`.

Add to `.config/rainfrog_config.toml`:

```toml
[keybindings.Editor]
"<F8>" = "FormatQuery"
```

Footer: extend the Editor branch of `footer_help_text` with `footer_action_hints(..., &Action::FormatQuery)` inserted after the external-editor hint, same pattern as `RequestExternalEditor`. Exact expected string for `default_config_preserves_editor_footer_hints`:

```text
[<alt + enter>|<f5>] execute query [<alt + e>|<f6>] external editor [<f8>] format query [<ctrl + f>|<alt + f>] save query to favorites
```

The `query_task_running == true` Editor footer is unchanged: `"[<alt + q>] abort "`. The save-favorite fragment stays hardcoded.

### Config shape

New top-level table, **not** stuffed into `Settings`. `Settings` fields are `Option<T>` merged field-by-field in `Config::new`; keybindings use `merge_defaults`. A dedicated struct with `#[serde(default)]` on every field matches how we want partial user `[formatter]` tables to behave when the `config` crate only supplies the keys the user wrote.

```toml
[formatter]
engine = "sqlformat"          # "sqlformat" | "command" | "sqruff"
command = ""                  # PR 2: argv when engine = "command"
                              # PR 3: optional override when engine = "sqruff"
timeout_ms = 15000            # PR 2/3; ignored by sqlformat
working_dir = ""              # empty = process cwd (sqlfluff/sqruff config discovery)
indent = "spaces"             # "spaces" | "tabs"  (sqlformat)
indent_width = 2              # sqlformat Indent::Spaces(u8); ignored for tabs
uppercase = true              # true → Some(true), false → Some(false) (lowercase). No keyword_case / preserve in PR 1.
dialect = ""                  # empty = derive from AppState.driver
joins_as_top_level = true     # rainfrog default; sqlformat crate default is false
lines_between_queries = 1
inline = false
max_inline_block = 50
# omitted → None (sqlformat keeps each argument on its own line)
# max_inline_arguments = 80
# max_inline_top_level = 120
format_on_execute = false     # stub; ignored in phase 1

[keybindings.Editor]
"<F8>" = "FormatQuery"
```

Types in `src/config.rs` (or `src/formatter.rs` re-exported through `Config`):

```rust
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FormatterEngine {
  #[default]
  Sqlformat,
  Command,  // implemented in PR 2; PR 1 returns a clear error if selected
  Sqruff,   // implemented in PR 3; PR 1/2 return a clear error if selected
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum IndentStyle {
  Spaces,
  Tabs,
}

impl Default for IndentStyle {
  fn default() -> Self { Self::Spaces }
}

#[derive(Clone, Debug, Deserialize)]
pub struct FormatterConfig {
  #[serde(default)]
  pub engine: FormatterEngine,
  #[serde(default)]
  pub command: String,
  #[serde(default = "default_timeout_ms")]       // 15_000
  pub timeout_ms: u64,
  #[serde(default)]
  pub working_dir: String,
  #[serde(default)]
  pub indent: IndentStyle,
  #[serde(default = "default_indent_width")]     // 2
  pub indent_width: u8,
  #[serde(default = "default_true")]             // true
  pub uppercase: bool,
  #[serde(default)]
  pub dialect: String,
  #[serde(default = "default_true")]             // true
  pub joins_as_top_level: bool,
  #[serde(default = "default_lines_between")]    // 1
  pub lines_between_queries: u8,
  #[serde(default)]                              // false
  pub inline: bool,
  #[serde(default = "default_max_inline_block")] // 50
  pub max_inline_block: usize,
  #[serde(default)]                              // None
  pub max_inline_arguments: Option<usize>,
  #[serde(default)]                              // None
  pub max_inline_top_level: Option<usize>,
  #[serde(default)]                              // false; ignored in phase 1
  pub format_on_execute: bool,
}

impl Default for FormatterConfig { /* same numbers as the TOML above */ }
```

Wire it on `Config`:

```rust
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Config {
  // ...existing fields...
  #[serde(default)]
  pub formatter: FormatterConfig,
}
```

**Merge behavior (must match today's loader):**

`Config::new()` does **not** load the embedded `.config/rainfrog_config.toml` as a `config` crate source. It `toml::from_str(CONFIG)` for defaults, then deserializes **only user files**, then:

- `cfg.keybindings.merge_defaults(&default_config.keybindings)` — user keys win (`or_insert`), so a missing `<F8>` in an existing user file still picks up `FormatQuery`.
- `Settings` options are copied from defaults when the user value is `None`.

**`FormatterConfig::default()` is the source of truth for knobs.** The embedded `[formatter]` table is documentation and the `rainfrog edit` template; it must match `Default` (enforced by a test that `toml::from_str::<Config>(CONFIG).formatter == FormatterConfig::default()`). There is **no** new `Config::new` field-by-field merge for formatter: unlike `Settings`, these fields are concrete types (`bool`, `u64`), so “user omitted” is indistinguishable from “user set the default” without wrapping everything in `Option`. Serde `#[serde(default)]` on each field already fills a *partial* `[formatter]` table.

Required tests:

- User TOML with only `uppercase = false` (and `#[serde(default)]` on `Config.formatter`) yields `timeout_ms == 15000`, `indent_width == 2`, `joins_as_top_level == true`, `engine == Sqlformat`.
- Embedded `CONFIG` `[formatter]` equals `FormatterConfig::default()`.

Do **not** put `#[serde(deny_unknown_fields)]` on `FormatterConfig`; unknown keys must remain forward-compatible.

**Unknown `engine` vs unknown `dialect`:** `engine = "foo"` fails `FormatterEngine` deserialize → `Config::new` / process start fails. `dialect = "mysql"` is a free `String` and errors at **format** time with the buffer intact. That is intentional: engine is a closed set (`sqlformat` / `command` / `sqruff`); dialect is an open override of sqlformat’s three variants. Do not stringly-type `engine` to make the two fail at the same phase.

`ignore_case_convert` (`Option<Vec<&str>>` on `sqlformat::FormatOptions`) is omitted: awkward in TOML and not useful in a TUI. Can be added later without breaking changes.

### `src/formatter.rs` (new, modeled on `src/external_editor.rs`)

Public surface for all three PRs. PR 1 implements `Sqlformat`; other engines return `eyre` errors with the workaround (`engine = "command"` + `command = "sqruff fix -"`).

```rust
use color_eyre::eyre::{Result, WrapErr, bail, eyre};
use crate::{cli::Driver, config::{FormatterConfig, FormatterEngine, IndentStyle}};

pub fn query_lines(text: &str) -> Vec<String> {
  // Same contract as external_editor::query_lines: never return empty vec.
  let lines = text.lines().map(str::to_string).collect::<Vec<_>>();
  if lines.is_empty() { vec![String::new()] } else { lines }
}

pub fn dialect_from_driver(driver: Driver) -> sqlformat::Dialect {
  match driver {
    Driver::Postgres => sqlformat::Dialect::PostgreSql,
    Driver::MySql | Driver::Sqlite => sqlformat::Dialect::Generic,
    #[cfg(feature = "oracle")]
    Driver::Oracle => sqlformat::Dialect::Generic,
    #[cfg(feature = "duckdb")]
    Driver::DuckDb => sqlformat::Dialect::Generic,
  }
}

pub fn parse_dialect(raw: &str, driver: Driver) -> Result<sqlformat::Dialect> {
  match raw.trim().to_ascii_lowercase().as_str() {
    "" => Ok(dialect_from_driver(driver)),
    "generic" => Ok(sqlformat::Dialect::Generic),
    "postgres" | "postgresql" | "redshift" => Ok(sqlformat::Dialect::PostgreSql),
    "sqlserver" | "mssql" | "tsql" => Ok(sqlformat::Dialect::SQLServer),
    other => bail!("Unknown formatter dialect '{other}'; use generic, postgres, sqlserver, or leave empty"),
  }
}

pub fn sqlformat_options(cfg: &FormatterConfig, dialect: sqlformat::Dialect) -> sqlformat::FormatOptions<'_> {
  // Functional update so a new 0.5.x field does not break this crate.
  // Cargo dep is `sqlformat = "0.5.1"` (^0.5.1); do not pin `=0.5.1`.
  sqlformat::FormatOptions {
    indent: match cfg.indent {
      IndentStyle::Tabs => sqlformat::Indent::Tabs,
      IndentStyle::Spaces => sqlformat::Indent::Spaces(cfg.indent_width),
    },
    uppercase: Some(cfg.uppercase),
    lines_between_queries: cfg.lines_between_queries,
    inline: cfg.inline,
    max_inline_block: cfg.max_inline_block,
    max_inline_arguments: cfg.max_inline_arguments,
    max_inline_top_level: cfg.max_inline_top_level,
    joins_as_top_level: cfg.joins_as_top_level,
    dialect,
    ..sqlformat::FormatOptions::default()
  }
}

pub async fn format_query(sql: String, cfg: FormatterConfig, driver: Driver) -> Result<String> {
  match cfg.engine {
    FormatterEngine::Sqlformat => {
      let dialect = parse_dialect(&cfg.dialect, driver)?;
      tokio::task::spawn_blocking(move || {
        // Build FormatOptions inside the closure: it is lifetime-parameterized
        // only because of ignore_case_convert: Option<Vec<&'a str>> (left Default / None).
        let options = sqlformat_options(&cfg, dialect);
        Ok(sqlformat::format(&sql, &sqlformat::QueryParams::None, &options))
      })
      .await
      .wrap_err("sqlformat task failed")?
    }
    FormatterEngine::Command => format_via_command(sql, cfg).await, // PR 2
    FormatterEngine::Sqruff => format_via_sqruff(sql, cfg, driver).await, // PR 3
  }
}
```

PR 1 stubs:

```rust
async fn format_via_command(_sql: String, _cfg: FormatterConfig) -> Result<String> {
  bail!("formatter engine 'command' is not available yet; stay on engine = \"sqlformat\" or wait for the command PR")
}
async fn format_via_sqruff(_sql: String, _cfg: FormatterConfig, _driver: Driver) -> Result<String> {
  bail!("formatter engine 'sqruff' is not available yet; use engine = \"command\" and command = \"sqruff fix -\" after the command PR, or stay on sqlformat")
}
```

`sqlformat::format` always returns `String`. We still wrap `spawn_blocking` so a multi-hundred-KB buffer cannot stall `Action::Render`. Join errors are reported; the SQL itself is not treated as a format failure.

Empty / whitespace-only input: return `Ok(sql)` unchanged (no-op). Never call an external process for empty input. The Editor no-op uses `textarea.lines().join("\n").trim().is_empty()` — **not** `lines().is_empty()`. `TextArea` is never an empty vec; a blank editor is `[""]` (`TextArea::new`).

Always convert SQL ↔ line vecs with `formatter::query_lines`, never raw `str::lines()`. `str::lines()` drops a trailing empty line; `query_lines` matches `external_editor::query_lines` (never returns an empty vec). Request and apply must use the same helper or round-trips with a trailing newline flake.

Duplicate the 5-line helper in `formatter.rs`; do not couple formatter to `external_editor`. Keep `external_editor::query_lines` as-is.

### Dialect mapping

rainfrog has no Redshift driver; README documents redshift as postgres. `sqlparser` dialects in `database::get_dialect` are **not** the same enum as `sqlformat::Dialect`.

| `cli::Driver` | `sqlparser` (`database::get_dialect`) | `sqlformat::Dialect` (when `dialect = ""`) | Rationale |
| --- | --- | --- | --- |
| `Postgres` | `PostgreSqlDialect` | `PostgreSql` | Array syntax `[ ]` and operators |
| `MySql` | `MySqlDialect` | `Generic` | sqlformat has no MySQL dialect |
| `Sqlite` | `SQLiteDialect` | `Generic` | no sqlite dialect in sqlformat |
| `Oracle` | `GenericDialect` | `Generic` | no oracle dialect in sqlformat |
| `DuckDb` | `DuckDbDialect` | `Generic` | no duckdb dialect in sqlformat |

Explicit `dialect = "postgres"` overrides the driver. Unknown strings error **before** formatting (config-time would also be fine; format-time is simpler and matches “leave buffer, show error”).

### Editor integration

New fields on `Editor` (not on `AppState` — editor-local, like `pending_request_snapshot`):

```rust
pending_format: Option<PendingFormat>,
format_undo_group: Option<FormatUndoGroup>,
next_format_generation: u64,
consumed_format_undo_group: bool, // handle_events must not clear the group after our grouped u / Ctrl+r

struct PendingFormat {
  generation: u64,
  snapshot: Vec<String>,
}

struct FormatUndoGroup {
  undo_steps: u8, // textarea.undo() count for the next grouped undo (Normal/Visual/Operator `u`, or Insert Ctrl+u)
  redo_steps: u8, // textarea.redo() count for the next grouped redo (Ctrl+r in those modes plus Insert)
}
```

App also stores `format_generation: Option<u64>` so a stale `FormatQueryFailed` after `QueryToEditor` cannot clobber the results pane. App clears it on Failed (after display), on `QueryToEditor`, and by overwrite on the next `RequestFormatQuery` — not on Apply, so a same-cycle snapshot-mismatch Failed still matches.

`Editor::update`:

```text
Action::FormatQuery
  - dismiss completion (same as RequestExternalEditor)
  - if pending_format.is_some(): ignore (one in flight)
  - let sql = textarea.lines().join("\n")
  - if sql.trim().is_empty(): no-op (covers [""] and ["  "], not lines().is_empty())
  - next_format_generation += 1
  - store PendingFormat { generation: next_format_generation, snapshot: textarea.lines().to_vec() }
  - send RequestFormatQuery { lines: formatter::query_lines(&sql), generation }

Action::ApplyFormattedQuery { lines, generation }
  - apply iff pending.generation == generation
    (mismatch: ignore entirely — do not clear a newer pending)
  - if textarea.lines() != pending.snapshot:
      clear pending; send FormatQueryFailed { message: "query changed while formatting", generation }
  - strip at most one trailing '\n' from lines.join("\n") so repeated F8 is stable
  - if formatted == current text: clear pending, do not touch history
  - n = replace_buffer_for_format(&mut textarea, &formatted)  // see Undo grouping
  - format_undo_group = Some(FormatUndoGroup { undo_steps: n, redo_steps: 0 })
  - if vim_state.mode is Visual or Operator: reset to Normal with the Alt+Enter
    epilogue (Vim::new(Mode::Normal), register_action_handler(command_tx.clone()),
    cursor_style = Mode::Normal.cursor_style()). cut() already cancelled the
    selection; leaving Visual would show VISUAL with nothing selected.
    Not a substitute for the deferred inclusive-range PR.
  - clear pending

Action::FormatQueryFailed { generation, .. }
  - if pending.generation == generation: clear pending
  - mismatch: ignore

Action::QueryToEditor(lines)
  - existing TextArea::from rebuild
  - also: pending_format = None; format_undo_group = None; next_format_generation += 1
    so an in-flight format cannot apply onto the loaded query
```

#### Undo grouping (PR 1 required behavior)

**Fact (ratatui-textarea 0.9.2, `insert_str` at textarea.rs:807–818):** `insert_str` calls `delete_selection(false)` (one `History` entry) then `insert_piece` / `insert_chunk` (a second entry). `History::push` does not coalesce. `vim.rs` `u` calls a single `textarea.undo()`.

So `select_all()` + `insert_str(formatted)` on a non-empty buffer is `[DeleteChunk(original), InsertChunk(formatted)]`. The first `u` undoes only the insert → **empty editor**. That is a query-wiping footgun. There is **no** public “replace as one History entry” API; do not invent one.

**Chosen strategy:** perform two public operations whose `bool` returns are the history-entry count, then intercept every rainfrog undo/redo entry point in `Editor::transition_vim_state` **before** `Vim::transition` / `textarea.input`.

```rust
/// Replace the whole buffer. Returns how many History entries were pushed (0, 1, or 2).
/// Uses cut() + insert_str() rather than insert_str-over-selection so each step's
/// bool is observable. Restores yank_text so we do not clobber vim's unnamed register.
fn replace_buffer_for_format(textarea: &mut TextArea<'_>, formatted: &str) -> u8 {
  let saved_yank = textarea.yank_text();
  let (row, col) = textarea.cursor();
  textarea.select_all();
  let deleted = textarea.cut();       // true → one DeleteChunk
  let inserted = textarea.insert_str(formatted); // true → one InsertChunk / InsertStr
  textarea.set_yank_text(saved_yank);
  textarea.move_cursor(CursorMove::Jump(
    row.min(textarea.lines().len().saturating_sub(1)) as u16,
    col as u16,
  ));
  u8::from(deleted) + u8::from(inserted)
}
```

`F8` is usable in Insert (`keybinding_action` consumes it; mode is unchanged). Insert does **not** use the vim `u` / `Ctrl+r` arms; it calls `textarea.input(input)` (`vim.rs`:384–392), whose default map includes **emacs** `Ctrl+u` → one `undo()` and `Ctrl+r` → one `redo()` (ratatui-textarea `input()`, L587–598). After `cut`+`insert_str`, that single Insert-mode `undo()` removes only the insert → empty editor, then `handle_events` sees `lines != before` with `consumed_format_undo_group == false` and **clears** `format_undo_group`. The intercept must cover Insert emacs undo/redo or the grouping never runs.

In Normal / Visual / Operator, `Ctrl+u` is `HalfPageUp` (`vim.rs`:260), **not** undo. Do not steal it.

Helper, reused from Alt+Enter (`editor.rs`:328–330). `Vim::new` zeros `command_tx` (`vim.rs`:104–106); skipping `register_action_handler` would drop copy-on-yank until the next `_` arm key, and skipping `cursor_style` leaves a Visual cursor after grouped `u`.

```rust
fn reset_vim_to_normal(&mut self) -> Result<()> {
  self.vim_state = Vim::new(Mode::Normal);
  self.vim_state.register_action_handler(self.command_tx.clone())?;
  self.cursor_style = Mode::Normal.cursor_style();
  Ok(())
}
```

Intercept in `Editor::transition_vim_state` **before** the `_ => vim_state.transition` arm (and therefore before Insert `textarea.input`):

```text
When format_undo_group is Some:

  Insert + Ctrl+u (emacs undo) and undo_steps > 0:
    for _ in 0..undo_steps { textarea.undo(); }
    redo_steps = undo_steps; undo_steps = 0
    reset_vim_to_normal()
    consumed_format_undo_group = true
    return

  Insert + Char('u') ctrl:false:
    do NOT intercept — it types the letter via textarea.input

  Normal | Visual | Operator + Char('u') ctrl:false and undo_steps > 0:
    for _ in 0..undo_steps { textarea.undo(); }
    redo_steps = undo_steps; undo_steps = 0
    reset_vim_to_normal()
    consumed_format_undo_group = true
    return

  Insert | Normal | Visual | Operator + Ctrl+r and redo_steps > 0:
    for _ in 0..redo_steps { textarea.redo(); }
    undo_steps = redo_steps; redo_steps = 0
    reset_vim_to_normal()
    consumed_format_undo_group = true
    return

  Normal | Visual | Operator + Ctrl+u:
    do NOT intercept — HalfPageUp
```

`Editor::handle_events` already snapshots `before` lines. After the vim/format-group transition, if `lines != before` and `!consumed_format_undo_group`, clear `format_undo_group` (the user typed, pasted, or accepted a completion). Then set `consumed_format_undo_group = false`.

This means: after format, one Normal `u` **or** one Insert `Ctrl+u` restores the original SQL; one `Ctrl+r` restores the formatted SQL; typing a character then `u` undoes only that character. Grouped undo/redo always lands in Normal with a live `command_tx` and Normal cursor, matching Alt+Enter.

**Mandatory unit tests** (editor.rs, using `transition_vim_state` with `Key::Char('u')` like existing vim tests):

1. **Document the crate behavior:** `select_all` + `insert_str` + one `textarea.undo()` does **not** restore the original lines (empty or otherwise not equal to original). Comment must mention emacs `Ctrl+u` in Insert (`textarea.input`) so nobody “simplifies” the helper back to insert_str-only or drops the Insert intercept.
2. **Grouped undo:** non-empty buffer → `ApplyFormattedQuery` → one `u` through `transition_vim_state` in Normal → original lines. **One** `u`, not two.
3. **Grouped redo:** after (2), one `Ctrl+r` restores formatted lines.
4. **Group is not sticky:** format, then insert `x`, then one `u` undoes only `x`, leaving formatted text.
5. Empty / whitespace buffers `[""]` and `["  "]` do not send `RequestFormatQuery`.
6. Trailing newline: buffer ending with a newline round-trips through `query_lines` on request and apply.
7. `QueryToEditor` while a format is pending: pending cleared; a later `ApplyFormattedQuery` with the old generation is ignored.
8. Snapshot mismatch with matching generation: buffer unchanged, `FormatQueryFailed` sent; App still displays it (`format_generation` was not cleared on Apply).
9. **Insert emacs undo:** Insert mode + apply + one `Ctrl+u` through `transition_vim_state` restores the original in one chord. Plain Insert `'u'` still types `u`.
10. After grouped undo/redo, `vim_state.command_tx` is `Some` and `cursor_style` is `Mode::Normal.cursor_style()`.
11. Visual (or Operator) + successful apply → `vim_state.mode == Mode::Normal` (title is not lying VISUAL with no selection).

Do not use `Action::QueryToEditor` for apply. That path is:

```489:494:src/components/editor.rs
      Action::QueryToEditor(lines) => {
        self.completion.dismiss();
        self.cancel_completion();
        self.textarea = TextArea::from(lines.clone());
        self.textarea.set_search_pattern(keyword_regex()).unwrap();
      },
```

`TextArea::from` builds a new `History::new(50)` and wipes undo. Format must not do that.

### Visual selection (deferred — not PR 1)

PR 1 `F8` always formats the **whole buffer**, including when vim is in Visual / Visual-line. `query_lines_to_submit` stays the execute path only. After a successful replace, if mode is Visual or Operator, reset to Normal with the Alt+Enter epilogue (`reset_vim_to_normal`). `cut()` already cancelled the selection (`take_selection_positions` → `None`); leaving `vim_state.mode` as Visual would show VISUAL with nothing selected, and movement would use `shift = selection_start.is_some()` → false. This is a mode fix, not visual-range formatting.

Why this is not a cheap add-on:

- Vim visual is **inclusive**. `query_lines_to_submit` (editor.rs:197–208) and yank/cut in `vim.rs` (`// Vim's forward text selection is inclusive`) clone or `move_cursor(Forward)` when `cursor() == end` before `copy`/`cut`. Native `delete_selection` / `insert_str` use the unadjusted **exclusive** range. Formatting the yanked snippet and replacing the exclusive selection drops or duplicates the last character.
- Completion-accept is a different shape: it **builds** an exclusive range (`start_selection` + `move_cursor(Back)`) that exactly covers the token, then `insert_str`. Visual mode’s selection is not that range.
- Async: `PendingFormat` cannot assume `is_selecting()` still holds when `ApplyFormattedQuery` arrives. Esc in visual (`vim.rs`) calls `cancel_selection` + Normal without changing lines, so a snapshot-only check would `insert_str` **at the cursor** and corrupt the buffer.
- Combined with two-step history, one naive `u` after a selection replace deletes the insert and leaves a hole.

**If it returns (later PR, after command/sqruff):** persist the **inclusive** `(start, end)` in `PendingFormat` using the same Forward adjustment as submit; on apply, re-apply that range immediately before replace; abort if the live inclusive range no longer matches; wrap `cut`+`insert_str` with the same undo group; tests for forward visual, backward visual, `V` line-visual, and Esc-during-flight. Do not ship that in PR 1.

### App dispatch

`App` field: `format_generation: Option<u64>`.

`App::run` action match, next to `Action::EditQueryExternally`:

```rust
Action::RequestFormatQuery { lines, generation } => {
  self.format_generation = Some(generation);
  let sql = lines.join("\n");
  let cfg = self.config.formatter.clone();
  let driver = self.state.driver;
  let tx = action_tx.clone();
  tokio::spawn(async move {
    match formatter::format_query(sql, cfg, driver).await {
      Ok(formatted) => {
        let _ = tx.send(Action::ApplyFormattedQuery {
          lines: formatter::query_lines(&formatted),
          generation,
        });
      }
      Err(error) => {
        log::error!("format query failed: {error:#}");
        let _ = tx.send(Action::FormatQueryFailed {
          message: format!("{error:#}"),
          generation,
        });
      }
    }
  });
}
Action::ApplyFormattedQuery { .. } => {
  // Do **not** clear format_generation here. The loop is App `match` then
  // broadcast to components (`action_consumed` is always false, app.rs:525, 730).
  // On snapshot mismatch Editor sends FormatQueryFailed { generation } in this
  // same cycle. The Failed arm requires format_generation == Some(generation);
  // clearing on Apply would swallow the error and the user would see a silent
  // no-op after typing during a CLI format.
  // A successful Apply does not emit Failed from the same spawn, so leaving
  // Some(generation) until the next RequestFormatQuery / QueryToEditor /
  // FormatQueryFailed is harmless.
}
Action::FormatQueryFailed { message, generation } => {
  if self.format_generation == Some(*generation) {
    self.set_data_state(
      Some(Err(eyre!("{}", message).wrap_err("Failed to format query"))),
      None,
    );
    self.format_generation = None; // after display
  }
}
Action::QueryToEditor(_) => {
  self.format_generation = None;
  // Rust `match` does not fall through. The App loop still broadcasts this
  // action to components because `action_consumed` is always false
  // (app.rs:525, 730), so Editor::update still rebuilds the widget.
  // Do not set action_consumed = true here; that would skip the rebuild.
}
```

Do **not** call `tui.exit()`. Do **not** set `DataState::Loading`. sqlformat is typically sub-10 ms; the CLI path (PR 2) logs `log::info!("formatting query via command …")`.

`FormatQueryFailed` that **does** match is also seen by `Editor::update`, which clears `pending_format`. `action_consumed` in the current loop is always `false` (dead local); both App and Editor already receive every action. Keep that implicit broadcast; do not “fix” it here. In particular, `QueryToEditor` must stay broadcast so Editor still does `TextArea::from`.

**`DataState::Error` hides the last result set.** That is the same clobber as `EditQueryExternally` failures (`app.rs`:590–593, prefix `Failed to edit query externally`) and as `DataState::Loading` would be. PR 1 accepts this existing Error surface rather than inventing a toast. Document it in README: a formatter error replaces the results grid until the next query; yank `y` copies `Failed to format query: …`.

App does **not** skip stale results unless `generation` matches `format_generation`. Generation rides on `RequestFormatQuery`, `ApplyFormattedQuery`, and `FormatQueryFailed`. App **clears** `format_generation` on `FormatQueryFailed` (after `set_data_state`), on `QueryToEditor`, and by overwrite on the next `RequestFormatQuery`. It does **not** clear on `ApplyFormattedQuery`. Snapshot equality is an extra Editor guard, not a substitute for generation (edits that undo back to the original text would false-positive).

### PR 2: `engine = "command"`

```rust
struct ExternalCommand { program: String, args: Vec<String> }

fn parse_command(raw: &str) -> Result<ExternalCommand> {
  // Same split_whitespace policy as editor_command_with in external_editor.rs.
  // Quoted args are not supported; wrap complex sqlfluff invocations in a script.
  let mut parts = raw.split_whitespace();
  let program = parts.next().ok_or_else(|| eyre!("formatter.command is empty"))?.to_string();
  Ok(ExternalCommand { program, args: parts.map(str::to_string).collect() })
}

async fn format_via_command(sql: String, cfg: FormatterConfig) -> Result<String> {
  if cfg.command.trim().is_empty() {
    bail!("formatter.engine is 'command' but formatter.command is empty");
  }
  let cmd = parse_command(&cfg.command)?;
  let timeout = Duration::from_millis(cfg.timeout_ms.max(1));
  let cwd = if cfg.working_dir.trim().is_empty() {
    std::env::current_dir().wrap_err("Failed to resolve working directory")?
  } else {
    PathBuf::from(&cfg.working_dir)
  };

  let mut child = tokio::process::Command::new(&cmd.program)
    .args(&cmd.args)
    .current_dir(&cwd)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .wrap_err_with(|| format!("Failed to launch formatter '{}'", cmd.program))?;

  let mut stdin = child.stdin.take().ok_or_else(|| eyre!("formatter stdin not piped"))?;
  let mut stdout = child.stdout.take().ok_or_else(|| eyre!("formatter stdout not piped"))?;
  let mut stderr = child.stderr.take().ok_or_else(|| eyre!("formatter stderr not piped"))?;

  // Bound write + read + wait under one timeout. A child that never reads stdin
  // (full pipe) OR a child that prints, closes stdout/stderr, then hangs
  // (sleep 30 after printf) must not leave pending_format stuck on unbounded wait().
  // stdin/stdout/stderr are taken first. Nested select keeps `child` in the
  // timeout/wait arms only (the pipe future does not borrow `child`, so this
  // compiles; a single select with wait() inside `io` dual-borrows Child).
  let write_read = async {
    stdin.write_all(sql.as_bytes()).await.wrap_err("Failed to write SQL to formatter stdin")?;
    drop(stdin); // EOF
    let mut out = Vec::new();
    let mut err = Vec::new();
    tokio::try_join!(
      stdout.read_to_end(&mut out),
      stderr.read_to_end(&mut err),
    ).wrap_err("Failed to read formatter stdout/stderr")?;
    Ok::<_, color_eyre::eyre::Report>((out, err))
  };

  let timeout_f = tokio::time::sleep(timeout);
  tokio::pin!(timeout_f);

  let (out, err) = tokio::select! {
    _ = &mut timeout_f => {
      let _ = child.start_kill();
      let _ = child.wait().await; // reap
      bail!(
        "formatter '{}' timed out after {} ms",
        cmd.program, cfg.timeout_ms
      );
    }
    io_result = write_read => {
      let (out, err) = io_result?;
      let status = tokio::select! {
        _ = &mut timeout_f => {
          let _ = child.start_kill();
          let _ = child.wait().await;
          bail!(
            "formatter '{}' timed out after {} ms",
            cmd.program, cfg.timeout_ms
          );
        }
        status = child.wait() => {
          status.wrap_err_with(|| format!("Failed to wait for formatter '{}'", cmd.program))?
        }
      };
      if !status.success() {
        let stderr = truncate_utf8(&err, 4 * 1024);
        bail!("formatter '{}' exited with {}: {}", cmd.program, status, stderr);
      }
      (out, err)
    }
  };

  let stdout = String::from_utf8(out).wrap_err("formatter wrote invalid UTF-8 to stdout")?;
  if stdout.is_empty() && !sql.trim().is_empty() {
    bail!("formatter '{}' succeeded but wrote empty stdout", cmd.program);
  }
  Ok(stdout)
}
```

`kill_on_drop(true)` is a backstop if the task is cancelled. Each timeout arm **must** `start_kill()` and `wait()` so the child is reaped. The inner `select!` is load-bearing: after pipe EOF, `child.wait()` is still under the same pinned `Sleep`. Tests (unix): success, non-zero, missing binary, empty stdout, cwd-visible file, **timeout when the child never reads stdin** (e.g. `sleep 30` with no stdin consume), **timeout when the child prints then sleeps without exiting** (e.g. `printf '%s\n' 'select 1'; sleep 30`) — assert rainfrog returns within `timeout_ms` and the child is gone.

**sqlfluff example** (user config, not default):

```toml
[formatter]
engine = "command"
command = "sqlfluff format --dialect postgres -"
working_dir = ""    # launch rainfrog from the repo so .sqlfluff is found
timeout_ms = 15000
```

The `-` path is **user-supplied**. Some CLIs (`pg_format`) read stdin with no `-`. rainfrog does not append arguments.

**Working directory:** empty string → `std::env::current_dir()`. rainfrog is commonly launched from a project root; that is how `.sqlfluff` / `.sqruff` discovery works for sqlfluff/sqruff. An explicit `working_dir = "/path/to/repo"` is for people who launch the binary from elsewhere.

### PR 3: named `sqruff` engine (design only)

No crate dependency. Shell out, reusing `format_via_command` internals.

```text
program = if command nonempty { parse_command(command).program } else { "sqruff" }
args    = if command nonempty { parse_command(command).args }
          else { ["fix", "-"] }
          plus, iff [formatter].dialect is nonempty, ["--dialect", dialect]
cwd     = working_dir / process cwd  (so .sqruff / .sqlfluff / pyproject.toml load)
timeout = timeout_ms
```

**`--dialect` policy (decided):** pass `--dialect <name>` **only** when `[formatter].dialect` is nonempty. The value is the config string as written (no Driver mapping, no sqlformat alias rewrite). When dialect is empty, do **not** pass `--dialect` and do **not** auto-pass the connected driver dialect — let sqruff discover project `.sqruff` / `.sqlfluff` / `pyproject.toml`. That is the point of the named engine. `format_via_sqruff` may still take `driver` for signature symmetry with `format_query`; it is unused for argv.

Later (not this phase): embed `sqruff-lib`. The action path does not change; only `format_via_sqruff` does.

PR 1 serde already accepts `engine = "sqruff"` so a user can write the config now; they get a clear error until PR 3.

### Module wiring

- `src/main.rs`: `pub mod formatter;`
- `src/app.rs`: `use crate::formatter;` and match arms for `RequestFormatQuery`, `ApplyFormattedQuery` (generation **not** cleared), `FormatQueryFailed`, plus `QueryToEditor` clearing `format_generation` without consuming the broadcast
- `Cargo.toml`: `sqlformat = "0.5.1"` (PR 1 only; no new features)
- README: `[formatter]` table + query-editor keybinding row for `F8`

### Sequence (success, sqlformat)

```mermaid
sequenceDiagram
  participant User
  participant App
  participant Editor
  participant Formatter
  User->>App: F8 (keybinding_action → FormatQuery)
  App->>Editor: update(FormatQuery)
  Editor->>App: RequestFormatQuery {lines, generation}
  App->>Formatter: tokio::spawn format_query
  Note over App: Tick/Render/keys continue
  Formatter-->>App: ApplyFormattedQuery {lines, generation}
  App->>Editor: update(ApplyFormattedQuery)
  Editor->>Editor: cut + insert_str; record undo_steps; Visual/Operator → Normal
  Note over Editor: one Normal u or Insert Ctrl+u runs undo_steps times
```

### Sequence (command failure)

```mermaid
sequenceDiagram
  participant App
  participant Child as formatter CLI
  participant Data as Data pane
  participant Editor
  App->>Child: stdin SQL, cwd, timeout
  alt non-zero / timeout / missing binary / empty stdout
    Child-->>App: Err
    App->>Data: set_data_state(Error)
    App->>Editor: FormatQueryFailed
    Editor->>Editor: clear pending; buffer unchanged
  end
```

---

## API / Interface Changes

### Bindable action (user-facing)

```toml
[keybindings.Editor]
"<F8>" = "FormatQuery"
# disable:
# "<F8>" = ""
```

### New `Action` variants (internal)

| Variant | Direction | Bindable? |
| --- | --- | --- |
| `FormatQuery` | keybinding → Editor | yes |
| `RequestFormatQuery { lines, generation }` | Editor → App | no |
| `ApplyFormattedQuery { lines, generation }` | App → Editor | no |
| `FormatQueryFailed { message, generation }` | App → Data + Editor | no |

### `formatter::format_query`

```rust
pub async fn format_query(
  sql: String,
  cfg: FormatterConfig,
  driver: Driver,
) -> color_eyre::Result<String>;
```

Callers never pass secrets. `QueryParams::None` is hardcoded.

### Cargo

```toml
# Cargo.toml [dependencies]
sqlformat = "0.5.1"
```

MSRV of sqlformat is 1.84; rainfrog is 1.89. License MIT/Apache-2.0, compatible.

No change to crate name, binary name, or `[[bin]]`.

---

## Data Model Changes

No database, no on-disk query format, no migration.

Config on disk: new optional `[formatter]` table. Existing user configs without it deserialize via `#[serde(default)]` and pick up `F8` via `merge_defaults`.

`rainfrog edit` writes `default_config_contents()` (the embedded TOML) when creating a new file; after PR 1 that file includes `[formatter]` and the `F8` binding. Existing edited configs are not rewritten.

---

## Alternatives Considered

### 1. sqlfluff-only via subprocess (original idea)

**Approach:** `sqlfluff format -` (or `fix`) as the only engine; require Python + sqlfluff on PATH.

**Pros:** Best layout, 25+ dialects, `.sqlfluff` / inline `-- sqlfluff:` comments, rule config.

**Cons:** Default path depends on a Python toolchain. Missing binary is a hard failure for the happy path. Cold start + parse of a 200-line query is often hundreds of ms to several seconds — must timeout and keep the TUI live. sqlfluff can exit non-zero on parse errors, which is correct for a linter but surprising for “just pretty-print what I typed.” Fork users who just want `SELECT` indented would hit friction immediately.

**Decision:** Reject as default. Offer it as `engine = "command"` in PR 2.

### 2. sqlformat-only, no external command

**Approach:** Ship `sqlformat` and stop.

**Pros:** Smallest PR, no process model, no PATH/timeout/security story.

**Cons:** Users who already have `.sqlfluff` cannot get that layout without leaving rainfrog. Adding `command` later still requires the App spawn path, timeout, cwd, and tests — cheaper to design now and implement as PR 2 immediately after. Closing the door would force a rewrite of dispatch when sqruff arrives.

**Decision:** Reject as the end state. PR 1 can ship without implementing `command`, but the action path and config fields are specified now.

### 3. sqruff-only / embed `sqruff-lib` in phase 1

**Approach:** Depend on `sqruff-lib` (or always shell out to `sqruff`) as the only engine.

**Pros:** Dialect-aware, reads `.sqlfluff` / `.sqruff`, Rust, closer to the original sqlfluff goal.

**Cons:** `sqruff-lib` is a large lint engine (templaters, rules, dialect crates). Embedding it in PR 1 blows up compile time, binary size, and review surface, and couples rainfrog to sqruff’s config/dialect story before we have a working FormatQuery path. Shelling out still requires `sqruff` on PATH — same “extra binary” problem as sqlfluff, just in Rust. The user explicitly deferred this.

**Decision:** Reject for phase 1. Named engine in config now; implement in PR 3 by shelling out first. Embed `sqruff-lib` only if a later evaluation says the spawn cost/PATH dependency is worse than the compile cost.

### 4. Built-in sqlformat + optional command now, named sqruff later (**chosen**)

**Approach:** This document.

**Pros:** Zero-dependency happy path; escape hatch for sqlfluff/pg_format/scripts; sqruff plugs into the same `FormatQuery` → `RequestFormatQuery` → `format_query` → `ApplyFormattedQuery` pipeline. Additive, fork-mergeable.

**Cons:** Three engines to document. sqlformat layout will not match sqlfluff; must set expectations in README. `engine = "sqruff"` in PR 1 is a valid TOML value that errors at runtime until PR 3.

**Decision:** Accept. Split implementation across PR 1 (sqlformat), PR 2 (command), PR 3 (sqruff).

### Other rejected micro-options

| Option | Why not |
| --- | --- |
| Reuse `QueryToEditor` for apply | Wipes the entire `History` (`TextArea::from`). Naive `select_all`+`insert_str` is **two** history entries, so first `u` (or Insert `Ctrl+u`) blanks the buffer — not a fair “preserves undo” alternative. PR 1 keeps history via `cut`+`insert_str` **and** groups those entries in Editor so one Normal `u` or Insert `Ctrl+u` restores pre-format text (proven by test). |
| Visual-selection format in PR 1 | Inclusive vim range ≠ `insert_str` exclusive range; Esc-during-flight inserts at cursor. Deferred. Successful apply still resets Visual/Operator to Normal so the title is not VISUAL with no selection. |
| `.await format_query` on the App action loop | Fine for sqlformat; blocks Render for a 15 s sqlfluff run |
| `tui.exit()` around the CLI | Unnecessary flicker; stdin/stdout pipes do not need the terminal |
| Plugin / trait-object engines | Forbidden; a `match FormatterEngine` is enough |
| Default key `<Alt-f>` | Steals hardcoded save-favorite |
| Format-on-execute in PR 1 | Out of scope; stub `format_on_execute = false` only |

---

## Security & Privacy Considerations

### Threat model

| Threat | Severity | Mitigation |
| --- | --- | --- |
| User-configured `command` runs an arbitrary binary from `PATH` | Accepted (same class as `VISUAL`/`EDITOR`) | Document PATH trust. Do not interpolate SQL into argv. SQL goes on stdin only. |
| SQL containing shell metacharacters | Low | stdin pipe, not `sh -c`. `split_whitespace` parsing never passes the SQL as an argument. |
| Command-injection via `formatter.command` | User-owned config | Same as putting a malicious string in `EDITOR`. No rainfrog-side interpolation of query text into the command string. |
| Secrets in formatter config | N/A | Forbidden. Connection passwords stay in keyring / URL; `FormatterConfig` has no credential fields. Never pass `DATABASE_URL` or keyring material to the child env beyond what the process already inherited. |
| Working directory traversal | Low | `working_dir` is a user-configured path, not derived from SQL. |
| Child process hang / fork bomb | Medium | `timeout_ms` (default 15 s) covers write + read + wait, `kill_on_drop(true)`, one format in flight. |
| Overwriting the buffer with attacker-controlled stdout | N/A | The child is chosen by the user; stdout replaces user-owned SQL they just sent. Still reject empty stdout so a crashed CLI cannot blank the editor. |
| TOCTOU while format runs | Medium | Apply iff `pending.generation` matches **and** snapshot still matches; App ignores stale Failed; matching snapshot-mismatch Failed still displays because Apply does not clear `format_generation`. |

sqlformat in-process has no filesystem or network I/O.

Do not log full SQL at `info` (queries can contain literals). `log::debug` of length + engine is enough; full SQL only at `trace`.

---

## Observability

No new metrics backend (none exists). Follow current `log::` / `tracing` usage in `app.rs` / `external_editor.rs`.

| Event | Level | Fields |
| --- | --- | --- |
| Format requested | `debug` | engine, sql_len, generation, driver |
| sqlformat finished | `debug` | elapsed_ms, out_len |
| Command spawned | `info` | program (not full SQL) |
| Command / sqlformat failure | `error` | `{error:#}` (already the `EditQueryExternally` style) |
| Snapshot mismatch | `warn` | generation |

User-visible errors go through `App::set_data_state` → `DataState::Error` → red `Paragraph` with `format!("{error:#}")` (`data.rs` `error_text`). Prefix with `Failed to format query:` so yank-`y` copies a complete sentence, matching `Failed to edit query externally` / `Failed to launch editor`. This **replaces** the last `HasResults` grid (same as an external-editor launch failure). PR 1 accepts that; do not add a side-channel toast.

No alert routing. This is a local TUI.

Latency targets (single-user, editor buffers typically < 100 KB):

| Engine | Target |
| --- | --- |
| sqlformat | < 20 ms p99 for 50 KB SQL on a laptop; `spawn_blocking` so Render is not blocked |
| command / sqruff | bounded by `timeout_ms` (default 15 s); TUI remains interactive |

---

## Rollout Plan

This is a personal fork, not a staged SaaS rollout.

| Stage | What |
| --- | --- |
| Default | `engine = "sqlformat"`, `<F8> = "FormatQuery"`. Existing user configs without `[formatter]` get both via serde default + `merge_defaults`. |
| Opt-in CLI | Set `engine = "command"` and `command = ...` after PR 2. |
| Opt-out | `[keybindings.Editor] "<F8>" = ""` (NoOp tombstone). Optionally `engine` can stay sqlformat unused. |
| Rollback | Revert the PR(s). No data migration. One `u` reverts a successful format (grouped undo). |
| Feature flag | None. An unused `format_on_execute = false` stub is the only reserved switch. |
| Upstream merge | Additive module + additive enum variants + additive TOML keys. Conflict risk is `Action` enum / default TOML / `Editor::update` match — small, textual. |

README updates ship in the same PRs as the behavior (keybinding table + new “SQL formatting” subsection under customization).

---

## Risks

| Risk | Severity | Mitigation |
| --- | --- | --- |
| sqlformat mangles unparsable / vendor SQL (best-effort tokenizer) | Medium | Document it. One grouped `u` restores the buffer. `-- fmt: off` / `-- fmt: on` comments work for sqlformat only. Users who need AST fidelity switch to command/sqruff. |
| sqlformat dialect ≠ sqlparser dialect (MySQL/SQLite/Oracle/DuckDB all `Generic`) | Low | Document the mapping table. Allow explicit `dialect = "postgres"` override. |
| External CLI hangs | Medium | Nested `select!` over **stdin write + stdout/stderr read + wait**, `start_kill` + reap, `kill_on_drop`; tests for never-reads-stdin **and** print-then-sleep; keep original SQL. |
| User edits during a long CLI format | Medium | Generation match + snapshot compare; drop the result; matching `FormatQueryFailed`. App does not clear `format_generation` on Apply, so snapshot-mismatch Failed still displays. |
| Empty stdout blanks the editor | High if unmitigated | Treat empty stdout as failure unless input was empty. |
| `<Alt-f>` rebound by a user who did not read the conflict | Low | Default is `F8`. Document the hardcoded save-favorite collision. |
| `engine = "sqruff"` in PR 1 errors at format time | Low | Error text names the workaround. Serde accepts the value so config is not breaking. |
| `split_whitespace` cannot express `sqlfluff format --config "path with spaces"` | Low | Same limitation as `VISUAL`; document wrapping in a script. |
| Fork drift vs `upstream/main` | Low | Additive-only; no renames; no drive-by refactors. |
| Naive `select_all`+`insert_str` blanks buffer on first `u` | High if unmitigated | Count `cut`/`insert_str` bools; Editor intercepts Normal `u`/`Ctrl+r` **and** Insert emacs `Ctrl+u`/`Ctrl+r`; tests for one `u` and Insert `Ctrl+u`. |
| Format errors hide last result grid | Low | Same as external-editor failures; accepted for PR 1. |
| Windows process tests | Low | Follow `external_editor.rs`: `#[cfg(unix)]` for CLI tests; sqlformat tests are portable. |

---

## Open Questions

1. **Should `RequestSaveFavorite` become a bindable `Action`?** That would free `Alt+f` for `FormatQuery` and make the footer config-driven. **Out of scope** here; worth a later cleanup.
2. **Auto-pass `--dialect` for sqruff (PR 3)?** **Decided:** pass `--dialect` only when `[formatter].dialect` is nonempty. Otherwise let sqruff discover project `.sqruff` / `.sqlfluff`. Do **not** always pass the connected driver dialect.
3. **Keyword-case preserve:** **Decided for PR 1:** keep `uppercase = true/false` mapped to `Some(true)` / `Some(false)`. Do not add `keyword_case = "upper" | "lower" | "preserve"` now. A later PR may add preserve (`None`) if needed.
4. **Sync `TextArea::set_tab_length` / `set_hard_tab_indent` with `[formatter]`?** Today `draw()` hardcodes `set_hard_tab_indent(false)` and `set_tab_length(2)`. **Out of scope** unless we want tabs-as-indent to also type as tabs.
5. **Format-on-execute:** stub field only. **Deferred.** When implemented, should it format before parse, and should a format failure block execute?
6. **`working_dir` relative to what?** Process cwd vs config-file directory vs a future “project root”. **Phase 1: process cwd.** Relative-to-config-file / project root remains deferred.
7. **Trailing newline:** **Decided for PR 1:** strip at most one trailing `\n` from formatter output before replace so repeated `F8` is stable. Fixture test required. Do not trim interior whitespace.

---

## References

- Working copy: `/Users/dougyoder/Sites/rainfrog`
- Fork: https://github.com/drydevelopment/rainfrog
- Upstream: https://github.com/achristmascarl/rainfrog
- sqlformat 0.5.1: https://crates.io/crates/sqlformat/0.5.1 — `format(query, &QueryParams::None, &FormatOptions)`
- sqlformat `FormatOptions` / `Dialect` / `Indent`: https://docs.rs/sqlformat/0.5.1/sqlformat/
- sqruff: https://github.com/quarylabs/sqruff — CLI `sqruff fix -`, config `.sqruff` / `.sqlfluff`
- sqlfluff CLI stdin: `sqlfluff format --dialect postgres -`
- rainfrog patterns:
  - `src/action.rs` — `Action` enum, `#[serde(rename = "")] NoOp`
  - `src/config.rs` — `KeyBindings::merge_defaults`, `Settings` Option merge, embedded `CONFIG`
  - `.config/rainfrog_config.toml` — default bindings (`F5`/`F6`/`F7`, hardcoded-favorite keys in editor)
  - `src/external_editor.rs` — `spawn_blocking`, tempfile, unix tests for missing binary / responsiveness
  - `src/components/editor.rs` — `query_lines_to_submit`, `QueryToEditor`, `RequestExternalEditor`
  - `src/app.rs` — `keybinding_action`, `EditQueryExternally`, `set_data_state`, `footer_help_text`
  - `src/components/data.rs` — `DataState::Error`, `error_text`
  - `src/cli.rs` — `Driver`
  - `src/vim.rs` — `textarea.undo()` on `u`
- ratatui-textarea 0.9.2: `select_all`, `cut` (bool), `insert_str` (bool; internally `delete_selection` then insert — two History entries, no coalesce), `undo`, `redo`, `yank_text` / `set_yank_text`. No public one-step replace.

---

## Key Decisions

1. **Default engine is in-process `sqlformat` 0.5.1.** Zero extra binaries, compatible MSRV, always returns a `String`. sqlfluff/sqruff are opt-in. Rationale: the happy path must work on a stock rainfrog install.

2. **One action/keybinding/editor pipeline for every engine.** `FormatQuery` → `RequestFormatQuery` → `formatter::format_query` → `ApplyFormattedQuery` / `FormatQueryFailed`. Rationale: PR 3 must not rewrite dispatch; `match FormatterEngine` is the only extension point.

3. **Do not reuse `QueryToEditor` for apply, and do not claim `select_all`+`insert_str` is one undo step.** `TextArea::from` wipes `History`. ratatui-textarea 0.9.2 `insert_str` over a selection pushes Delete then Insert; `vim.rs` `u` undoes once, which would blank the buffer. PR 1 uses public `cut()` + `insert_str()`, records `undo_steps` from their `bool` returns, and `Editor::transition_vim_state` intercepts **all** rainfrog undo/redo entry points: Normal/Visual/Operator `u` / `Ctrl+r` **and** Insert emacs `Ctrl+u` / `Ctrl+r`. Plain Insert `'u'` still types. After grouped undo/redo, reuse the Alt+Enter epilogue (`Vim::new(Mode::Normal)`, `register_action_handler`, `cursor_style`). Unit tests must prove one Normal `u` **and** one Insert `Ctrl+u` restore pre-format text. There is no public one-step replace API.

4. **Do not reuse the external-editor TUI suspend.** Formatter spawn is `tokio::spawn` + (PR 2) `tokio::process` with timeout. Rationale: user is not in `$EDITOR`; Render/Tick must continue.

5. **Errors use `App::set_data_state` / `DataState::Error`, never clobber SQL.** Same surface as a failed external editor. Rationale: no second status channel exists; `Action::Error` is unused.

6. **Default keybinding is `<F8>`, not `<Alt-f>`.** `Alt+f` is hardcoded save-favorite and would be stolen by `keybinding_action`. Rationale: match `F5`/`F6`/`F7`; disable with `""`.

7. **`[formatter]` is a top-level table with serde defaults, not `Settings` Option-merge.** Engine values `sqlformat | command | sqruff` and fields `command`, `timeout_ms`, `working_dir`, `format_on_execute` exist in PR 1 serde. Rationale: avoid a breaking config change when PR 2/3 land.

8. **Driver → sqlformat dialect: Postgres/redshift → `PostgreSql`; everything else → `Generic`.** sqlformat has no MySQL/SQLite/Oracle/DuckDB dialect. Explicit `dialect` overrides. Rationale: given by crate capability, not by sqlparser’s richer `get_dialect`.

9. **Visual-selection formatting is deferred.** PR 1 `F8` formats the whole buffer only. Vim visual is inclusive (`query_lines_to_submit` / `vim.rs` Forward adjustment); `insert_str` is exclusive; Esc-during-flight drops the selection without changing lines. A later PR may persist the inclusive range and abort if it no longer matches. On successful apply, if mode is Visual or Operator, reset to Normal with the Alt+Enter epilogue so the title is not VISUAL with no selection (`cut()` cancelled it). That is a mode fix, not visual-range formatting.

10. **Empty editor is a no-op; empty formatter stdout on non-empty input is an error.** Rationale: do not blank the buffer.

11. **External command is user-configured argv, SQL on stdin, cwd configurable, timeout default 15 s.** No `sh -c`, no SQL on argv, `kill_on_drop`. Rationale: PATH trust is explicit; `.sqlfluff` discovery needs cwd.

12. **PR 1 may deserialize `engine = "command" | "sqruff"` but must not implement them.** Runtime error names the workaround. Rationale: config stability without taking a sqruff dependency or shipping an untested process path in the first PR.

13. **No plugin system, no Python, no format-on-type, no crate rename.** Additive fork changes only.

14. **sqlformat knobs exposed in the TUI: indent, indent_width, uppercase, dialect, joins_as_top_level, lines_between_queries, inline, max_inline_block, max_inline_arguments, max_inline_top_level.** Omitted: `QueryParams`, `ignore_case_convert`. PR 1 keeps `uppercase: bool` → `Some(true)` / `Some(false)`. Do not add `keyword_case = "upper" | "lower" | "preserve"` now; a later PR may add preserve (`None`) if needed. Rationale: cover layout that is visible in a 80-col editor; skip interpolation and per-token case exceptions.

15. **Stale-apply protection is generation-based.** `generation` is on `RequestFormatQuery`, `ApplyFormattedQuery`, and `FormatQueryFailed`. Editor applies iff `pending.generation` matches **and** the buffer snapshot still matches. App shows `FormatQueryFailed` iff `format_generation` matches. App does **not** clear `format_generation` on Apply — Editor may emit snapshot-mismatch `FormatQueryFailed` in the same cycle after broadcast (Rust `match` does not fall through; `action_consumed` stays false so Editor still runs). Clear on Failed (after `set_data_state`), on `QueryToEditor`, and by overwrite on the next `RequestFormatQuery`. Snapshot equality alone is not sufficient (undo-back-to-original false-positive).

16. **`FormatterConfig::default()` is the source of truth for knobs; embedded TOML is documentation.** Partial user `[formatter]` tables rely on serde field defaults, not a `Settings`-style `Config::new` merge. Test: `uppercase = false` still yields `timeout_ms = 15000`, `indent_width = 2`, `joins_as_top_level = true`.

17. **Unknown `engine` fails process start; unknown `dialect` fails at format time.** Closed enum vs open string. Documented, not unified.

18. **`FormatOptions { overrides, ..Default::default() }`**, built **inside** `spawn_blocking`. Cargo stays `sqlformat = "0.5.1"` (^0.5.1), not `=0.5.1`.

19. **PR 2 bounds stdin-write + stdout/stderr read + `child.wait()`** under one timeout. Nested `select!` against a pinned `Sleep`; each timeout arm `start_kill()` + `wait()`. A child that never reads stdin, **or** a child that prints then sleeps without exiting, must not hang `pending_format`. Both cases are unix tests.

20. **PR 3 passes `--dialect` only when `[formatter].dialect` is nonempty.** Otherwise let sqruff discover project `.sqruff` / `.sqlfluff`. Do not auto-pass the connected driver dialect.

---

## PR Plan

### PR 1 — Built-in sqlformat, `FormatQuery`, config, tests

- **Title:** `feat: format query in the editor with sqlformat`
- **Dependencies:** none
- **Files / components:**
  - `Cargo.toml` / `Cargo.lock` — add `sqlformat = "0.5.1"`
  - `src/main.rs` — `pub mod formatter;`
  - `src/formatter.rs` — **new**; dialect mapping, `sqlformat_options`, `format_query` (sqlformat path; command/sqruff stub errors), `query_lines`, unit tests
  - `src/action.rs` — `FormatQuery`, `RequestFormatQuery`, `ApplyFormattedQuery`, `FormatQueryFailed`
  - `src/config.rs` — `FormatterEngine`, `IndentStyle`, `FormatterConfig`, `Config.formatter`
  - `.config/rainfrog_config.toml` — `[formatter]` defaults + `"<F8>" = "FormatQuery"`
  - `src/components/editor.rs` — pending snapshot + generation, `FormatQuery` / apply / failed, `replace_buffer_for_format`, grouped `u`/`Ctrl+r`/Insert `Ctrl+u`, Alt+Enter vim epilogue after grouped undo/redo and after Visual/Operator apply, `QueryToEditor` clears pending, tests
  - `src/app.rs` — `format_generation` (cleared on Failed after display, on `QueryToEditor`, on next Request; **not** on Apply), spawn `format_query`, generation-gated `FormatQueryFailed` → `set_data_state`, footer hint, footer tests
  - `README.md` — query-editor `F8` row + `[formatter]` subsection; note that format errors replace the results grid
- **Changes:** Usable **buffer-only** formatting with no extra binary. `engine = "command"` / `"sqruff"` deserialize but error if selected. Tests:
  - sqlformat option mapping; `FormatOptions { ..Default::default() }`
  - dialect-from-driver for every `Driver` including `#[cfg]` Oracle/DuckDb
  - explicit dialect override; unknown dialect at format time (buffer intact)
  - unknown `engine` fails deserialize / process start
  - `engine = "sqruff"` serde round-trip
  - empty editor no-op: `[""]`, `["  "]`
  - trailing newline round-trip via `query_lines`; strip at most one trailing `\n`
  - `select_all`+`insert_str`+one `undo()` does **not** restore original (crate-behavior guard; comment mentions emacs Insert `Ctrl+u`)
  - grouped apply: **one** Normal `u` restores pre-format text; `Ctrl+r` restores formatted; typing then `u` undoes only the type
  - Insert + apply + one `Ctrl+u` restores original; plain Insert `'u'` types
  - after grouped undo/redo: `command_tx` is `Some`, cursor is Normal
  - Visual (or Operator) + successful apply → Normal mode
  - snapshot mismatch with matching generation (App still displays Failed; generation not cleared on Apply)
  - `QueryToEditor` while pending ignores stale Apply
  - footer equals `[<alt + enter>|<f5>] execute query [<alt + e>|<f6>] external editor [<f8>] format query [<ctrl + f>|<alt + f>] save query to favorites`
  - `"<F8>" = ""` disables; partial `[formatter] uppercase = false` keeps timeout 15000 / indent_width 2 / joins_as_top_level true; embedded CONFIG formatter == `Default`
- **Mergeable:** additive; does not implement subprocesses; no visual-selection format.

### PR 2 — Optional external `command` engine

- **Title:** `feat: format query via an external command`
- **Dependencies:** PR 1
- **Files / components:**
  - `src/formatter.rs` — implement `format_via_command` (parse argv, cwd, nested `select!` over write+read **and** `child.wait()`, `start_kill` + reap, UTF-8, empty-stdout); unix tests with fake scripts (success, non-zero, missing binary, timeout, empty stdout, cwd-visible file, **child that never reads stdin**, **child that prints then sleeps without exiting**)
  - `src/config.rs` tests — empty `command` with `engine = "command"` errors at format time, not at load
  - `README.md` — sqlfluff / `pg_format` examples, PATH trust, `.sqlfluff` via `working_dir`
- **Changes:** `engine = "command"` becomes real. sqlformat remains default. No sqruff-specific argv logic.
- **Mergeable:** fills in a stub; no action/keybinding changes.

### PR 3 — Named `sqruff` engine (later)

- **Title:** `feat: add sqruff as a named SQL formatter engine`
- **Dependencies:** PR 2 (reuses the process/timeout/cwd path)
- **Files / components:**
  - `src/formatter.rs` — implement `format_via_sqruff`: default `sqruff fix -`, optional `command` override, `--dialect` **only** when `[formatter].dialect` is nonempty (never the connected driver), same timeout/cwd/error contract; tests with a fake `sqruff` on `PATH` (empty dialect → no `--dialect`; nonempty → flag present)
  - `README.md` — `engine = "sqruff"`, config-file discovery, `--dialect` only when `dialect` is set, note that this is still a shell-out (no `sqruff-lib` yet)
- **Changes:** `engine = "sqruff"` stops erroring. **No `sqruff-lib` dependency** in this PR unless a follow-up explicitly chooses embed. Action/keybinding/editor path unchanged.
- **Mergeable:** engine match arm only.

Each PR is independently reviewable: PR 1 is a complete feature; PR 2 is a self-contained process helper with fake-binary tests; PR 3 is a thin argv specialization on that helper.

---

## PR 1 kickoff (completed)

This section was the implementation quality bar for **PR 1**. PR 1 shipped as `3ef5fe3`. PR 2 implements the command engine only.

### Assumptions (open questions)

- Keyword case: `uppercase = true/false` (user decision).
- sqruff `--dialect`: only when config dialect is set (user decision; PR 3).
- `working_dir` is process cwd in phase 1.
- Trailing newline: strip at most one `\n` before replace.
- `RequestSaveFavorite` bindable, editor tab-width sync, and format-on-execute remain deferred.

### Implementation order

1. `sqlformat = "0.5.1"` + `src/formatter.rs` (sqlformat path, command/sqruff stubs) + unit tests.
2. `FormatterConfig` / `FormatterEngine` / `IndentStyle` in `config.rs` + embedded TOML + serde tests.
3. `Action` variants + Editor `FormatQuery` / apply / grouped undo + tests.
4. App spawn + `format_generation` + footer + footer tests.
5. README query-editor `F8` row + `[formatter]` subsection.
6. Verification commands below.

### Quality bar

**Backend / API (Rust crate)**
- New behavior has unit tests at the level the repo already uses (`#[cfg(test)]` in modules, plus `tests/config_edit.rs` left unchanged).
- Cover happy path, empty/whitespace no-op, unknown dialect (buffer intact), unknown engine (load fail), stub engines, grouped undo/redo including Insert `Ctrl+u`, snapshot mismatch, `QueryToEditor` while pending.
- Existing suite: `cargo test --workspace --all-features` (CONTRIBUTING.md / CI).

**Frontend / client**
- Does not apply. rainfrog is a terminal app, not a web client. Editor/footer coverage is unit tests in `editor.rs` / `app.rs`.

**End-to-end**
- Skip. No e2e harness. Format is in-process and proven by unit tests. Manual TUI check is optional (`make dev`).

**Style**
- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- Match surrounding 2-space indent (`.rustfmt.toml`). Do not silence clippy.

**Regressions**
- Most likely to break: Editor footer string, `<F8>` colliding with nothing today, `Alt+f` save-favorite (must stay hardcoded), `QueryToEditor` undo wipe (format must not use it), `keybindings.Editor` merge for existing user configs (missing `<F8>` still picks up FormatQuery via `merge_defaults`).
- Baseline: run CONTRIBUTING commands before the change; any pre-existing failures are noted and not treated as new.

### Verification

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features --workspace -- -D warnings
cargo test --workspace --all-features
```

---

## PR 2 kickoff (in progress)

This section is the implementation quality bar for **PR 2 only**. Do not implement `engine = "sqruff"` (PR 3). Do not change the FormatQuery / Editor / App dispatch from PR 1.

### Assumptions

- `working_dir` empty → process cwd (open question 6; unchanged).
- `formatter.command` is `split_whitespace` with no quoted args (same as `VISUAL`/`EDITOR`). Complex sqlfluff invocations go in a wrapper script.
- Empty `command` with `engine = "command"` deserializes; it errors at **format** time.
- Unix-only process tests, matching `external_editor.rs`. sqlformat tests stay portable. `engine = "sqruff"` still errors.
- Timeout tests use a short `timeout_ms` (hundreds of ms) so CI does not wait 15 s.

### Implementation order

1. Replace `format_via_command` stub: parse argv, cwd, nested `select!` over write+read **and** `child.wait()`, `start_kill` + reap, UTF-8, empty-stdout, `kill_on_drop`.
2. Unix tests with fake `sh` scripts: success, non-zero, missing binary, empty stdout, cwd-visible file, never-reads-stdin timeout, print-then-close-stdio-then-sleep timeout (inner `wait()` path).
3. Config test: `engine = "command"` with empty `command` deserializes.
4. README: sqlfluff / `pg_format` examples, PATH trust, `.sqlfluff` via `working_dir`; mark command as implemented, sqruff still later.
5. Verification commands below.

### Quality bar

**Backend / API (Rust crate)**
- New behavior has unit tests at the level the repo already uses (`#[cfg(test)]` in `formatter.rs` / `config.rs`).
- Cover happy path, non-zero exit, missing binary, empty stdout, cwd discovery, empty command at format time, timeout when the child never reads stdin, timeout when the child prints then hangs without exiting (stdio closed so `wait()` is the hang), and that empty/whitespace SQL still no-ops without spawning.
- Existing suite: `cargo test --workspace --all-features`.

**Frontend / client**
- Does not apply. rainfrog is a terminal app. No Editor/App dispatch changes in PR 2.

**End-to-end**
- Skip. No e2e harness. Command path is proven by unix unit tests with fake scripts. Manual TUI check is optional (`engine = "command"` against a local script).

**Style**
- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- Match surrounding 2-space indent (`.rustfmt.toml`). Do not silence clippy.

**Regressions**
- Most likely to break: default `engine = "sqlformat"` (must still format in-process), `engine = "sqruff"` (must still error with a workaround that names `engine = "command"`), config load of `engine = "command"` with empty `command` (must not fail process start), Editor undo grouping / F8 dispatch (untouched).
- Baseline: run CONTRIBUTING commands on `3ef5fe3` before the change; any pre-existing failures are noted and not treated as new.

### Verification

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features --workspace -- -D warnings
cargo test --workspace --all-features
```
