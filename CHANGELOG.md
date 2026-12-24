# Changelog

All notable changes to the **drydevelopment/rainfrog** fork are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

Fork versions are `{upstream}-dry.N` (for example `0.4.7-dry.1`): fork cut `N` on top of upstream `0.4.7`. They are not achristmascarl/rainfrog releases. See [docs/fork-releases.md](docs/fork-releases.md).

## [Unreleased]

## [0.4.7-dry.8] - 2026-12-23

Eighth drydevelopment cut, based on upstream 0.4.7. Clickable Results chrome, History preview and run, and `--url` profile matching.

### Added

- Results and Output titles are clickable (including from the query editor); the first click on a result tab also selects it ([#62](https://github.com/drydevelopment/rainfrog/pull/62)).
- History is a list plus formatted SQL preview. Enter / F5 / Ctrl+Enter runs the selected query; `y` copies and `I` loads the preview into the editor ([#62](https://github.com/drydevelopment/rainfrog/pull/62)).
- Click a Results cell to select it (click `#` to select the row); `y` copies. Grids show a 1-based row-number column ([#62](https://github.com/drydevelopment/rainfrog/pull/62)).

### Changed

- Result-tab strip keeps the selected (usually newest) tab visible and shows overflow chevrons when labels do not fit ([#62](https://github.com/drydevelopment/rainfrog/pull/62)).

### Fixed

- Connections marks the `[db]` profile that matches `--url` / `DATABASE_URL` instead of highlighting the first row ([#62](https://github.com/drydevelopment/rainfrog/pull/62)).

## [0.4.7-dry.7] - 2026-12-23

Seventh drydevelopment cut, based on upstream 0.4.7. Config directory preference, `--version` binary path, and in-app add/edit/test of named connections.

### Added

- Prefer existing `~/.config/rainfrog` when `RAINFROG_CONFIG` is unset; `--version` prints the binary path ([#56](https://github.com/drydevelopment/rainfrog/pull/56)).
- Add, edit, and test named `[db]` connections from Schema (`n` / `e` / `t`) ([#57](https://github.com/drydevelopment/rainfrog/pull/57)).

## [0.4.7-dry.6] - 2026-12-22

Sixth drydevelopment cut, based on upstream 0.4.7. DataGrip-gap TUI: EXPLAIN, export, parameterized queries, scratch consoles, richer explorer, in-app connection switching, wrap-safe query-editor search, command palette, hide Schema, and `[theme]` tokens.

### Added

- F10 explains the current statement; Shift+F10 runs EXPLAIN ANALYZE (existing write confirms still apply) ([#13](https://github.com/drydevelopment/rainfrog/issues/13)).
- `P` exports the current result grid as CSV or JSON (format chooser) ([#14](https://github.com/drydevelopment/rainfrog/issues/14)).
- F5 / run-current prompts for `$n` / `?` / `:name` values in a Parameters overlay and runs the substituted SQL ([#15](https://github.com/drydevelopment/rainfrog/issues/15)).
- F9 / run-buffer (and the execute chooser’s Entire Buffer) opens one Parameters dialog for the script, substitutes per statement, then runs the filled SQL ([#15](https://github.com/drydevelopment/rainfrog/issues/15)).
- Scratch consoles in the Query editor: F2 opens a list to switch, create, or close buffers. A nested tab strip appears when more than one console is open.
- Rename a console with `r` in the F2 list (unique names). Each console remembers the last SQL it submitted. New is refused at 10 consoles.
- Schema table DDL (`d`) shows `CREATE TABLE` for Postgres, SQLite, and MySQL (best-effort on DuckDB and Oracle).
- F3 jumps from the identifier under the caret to that Schema object.
- Switch named `[db]` connections from Schema without restarting (Results and Output reset; Query stays).
- TUI password prompt when the keychain misses; F4 focuses Connections.
- Incremental `/` `n` `N` search in the query editor (literal substring, smartcase).
- Query-editor search highlights matches (current green reversed; others underlined) and `*` jumps to the next whole ident.
- Command palette on `:` (Normal / every pane). Type to filter, Enter runs the action. Insert `:` still types a colon.
- Hide Schema with F11; Alt+1 restores.
- Optional `[theme]` color tokens in `rainfrog_config.toml` (defaults match today’s colors).

### Changed

- Schema preview (rows, columns, constraints, indexes, policies, DDL) no longer replaces the query editor. Results still append a tab.
- Parameters overlay pre-fills last values for this session. F7 bypass still tokenizes and prompts before ConfirmBypass ([#15](https://github.com/drydevelopment/rainfrog/issues/15)).
- Export headers can be turned off with `h` in the chooser; hang confirm only at 10,000+ rows ([#14](https://github.com/drydevelopment/rainfrog/issues/14)).
- MySQL-style EXPLAIN stays a result grid; single-column plan text keeps indent ([#13](https://github.com/drydevelopment/rainfrog/issues/13)).

## [0.4.7-dry.5] - 2026-12-20

Fifth drydevelopment cut, based on upstream 0.4.7. In-repo Grok skills and agents for the Project 1 loop, plus CHANGELOG reminder comments and `theme:*` path labels. No TUI changes.

### Changed

- `/roadmap`, `/fork-issue`, `/fork-pr`, and `/fork-cut` skills plus spawnable `roadmap`, `issue-slicer`, and `fork-pr-reviewer` agents encode the Project 1 loop in-repo ([#30](https://github.com/drydevelopment/rainfrog/pull/30)).
- PRs that touch `src/`, `README.md`, or `.config/` get a CHANGELOG `[Unreleased]` reminder comment when that section is empty. Path labeler applies `theme:*` only ([#31](https://github.com/drydevelopment/rainfrog/pull/31)).

## [0.4.7-dry.4] - 2026-12-20

Fourth drydevelopment cut, based on upstream 0.4.7. Result-set tabs (one grid per SELECT) and a command-formatter Broken-pipe fix.

### Added

- Result-set tabs in the Data pane: each F5 / menu Query that produces a grid appends a tab instead of replacing the last one. Switch with `[` / `]` or click; close with `x`. Output stays `o` / `r` ([#26](https://github.com/drydevelopment/rainfrog/pull/26)).

### Changed

- F9 / run buffer appends a result tab per SELECT (including 0-row) instead of keeping only the last grid. Stop-on-error keeps earlier tabs; DML-only scripts leave existing grids ([#27](https://github.com/drydevelopment/rainfrog/pull/27)).
- Result-set tabs cap at 10 (oldest dropped) and use a truncated SQL preview as the label ([#28](https://github.com/drydevelopment/rainfrog/pull/28)).

### Fixed

- Command formatter that exits without reading stdin now reports the child's exit and stderr instead of `Broken pipe` ([#29](https://github.com/drydevelopment/rainfrog/pull/29)).

## [0.4.7-dry.3] - 2026-12-20

Third drydevelopment cut, based on upstream 0.4.7. Query tab clicks, macOS Alt chords, canonical execute keys, and no crates.io publish.

### Changed

- Default pane jumps are `Alt+1`–`5` only; `Ctrl+k` / `j` / `h` / `g` / `m` are no longer defaults ([#10](https://github.com/drydevelopment/rainfrog/pull/10)).
- Run current is `F5` or `Ctrl+Enter`. The footer advertises those two; `Alt+Enter` still works as a silent alias ([#10](https://github.com/drydevelopment/rainfrog/pull/10)).
- Footer shows `F9` for run buffer and `F6` for external editor; `Alt+Shift+Enter` and `Alt+e` remain bound ([#10](https://github.com/drydevelopment/rainfrog/pull/10)).
- Fork CD no longer publishes crate `rainfrog` to crates.io or pushes Docker Hub. `Cargo.toml` sets `publish = false` until this fork has its own crate name ([#9](https://github.com/drydevelopment/rainfrog/pull/9)).

### Fixed

- Clicking Query, History, or Favorites now focuses that tab instead of cycling left-to-right ([#10](https://github.com/drydevelopment/rainfrog/pull/10)).
- macOS Option+digit and Option+Enter focus/execute chords: request kitty CSI-u, remap US Option glyphs (`¡™£¢∞`) to Alt+1–5, and coalesce EventStream Esc+key. iTerm Option+number split-pane switching steals `Alt+1`–`5`; README notes setting that shortcut to No shortcut ([#10](https://github.com/drydevelopment/rainfrog/pull/10)).

## [0.4.7-dry.2] - 2026-12-18

Second drydevelopment cut, based on upstream 0.4.7. Query run model, TUI chrome, and wrap-safe keyword highlighting.

### Added

- Empty query editor hint for `F5` / `F9` / `F8`.
- SQL comments, strings, and numbers use distinct colors.
- Query editor soft-wraps long lines (`WordOrGlyph`).
- `Alt+Enter` / `F5` run the statement under the caret; a chooser appears on blank lines.
- `F9` / `Alt+Shift+Enter` run the whole query-editor buffer and stop on the first error.
- Data pane Output log (`o` / `r`) with per-statement status, rows, and duration.
- Compact footer plus `?` / `F1` help overlay.

### Changed

- TUI chrome uses Title Case (`Query`, `Results`) and uppercase key glyphs (`F5`, `ALT + ENTER`).
- Footer styles keys and labels separately; last-run time is `131ms` in the footer.
- Current-statement highlight uses a gutter bar and `DarkGray` background.
- Output log colors ok/error lines; Results/Output tabs match the Query tab language.
- Help overlay uses human labels; DROP/script confirms use a red frame.
- History and Favorites are one line per entry.

### Fixed

- Visual-line (`V`) parks the cursor at column 0 of the current row so long SQL stays on the left of the query editor.
- Opening table Constraints (and other long preview SQL) no longer panics in the query editor when soft-wrap and keyword highlighting both apply.

## [0.4.7-dry.1] - 2026-12-18

First drydevelopment cut, based on upstream 0.4.7. Test-bed for the fork release process.

### Added

- Query editor SQL format (`F8`) via in-process `sqlformat`, with `[formatter]` config and grouped undo ([#1](https://github.com/drydevelopment/rainfrog/pull/1)).
- Optional formatter `engine = "command"` for an external CLI ([#2](https://github.com/drydevelopment/rainfrog/pull/2)).
- Query-editor Vim visual-line (`V`) with linewise yank/paste, counts, `iw`/`aw`, `Y`, `s`, `^`, and EOL `a`/`x` ([#3](https://github.com/drydevelopment/rainfrog/pull/3)).
- SQL Vim motions: `%`, `{`/`}`, `J`, `>>`/`<<`, `gcc` / visual `gc`, `f`/`F`/`t`/`T`/`;`/`,` ([#4](https://github.com/drydevelopment/rainfrog/pull/4)).
- `.` repeat for Normal-mode changes, whitespace `W`/`B`/`E`, visual `o`, `gv`, Insert `Ctrl+w` ([#5](https://github.com/drydevelopment/rainfrog/pull/5)).
- Insert-session `.` repeat for `i`/`a`/`I`/`A`/`o`/`O`/`s`/`cc`/`C`/`S` ([#6](https://github.com/drydevelopment/rainfrog/pull/6)).

### Changed

- `cc` changes line contents in place so the next line stays ([#6](https://github.com/drydevelopment/rainfrog/pull/6)).

## [0.4.7] - 2026-11-11

Upstream `achristmascarl/rainfrog` v0.4.7, the parent of this fork. Upstream notes: https://github.com/achristmascarl/rainfrog/releases/tag/v0.4.7
