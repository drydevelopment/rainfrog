# Changelog

All notable changes to the **drydevelopment/rainfrog** fork are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

Fork versions are `{upstream}-dry.N` (for example `0.4.7-dry.1`): fork cut `N` on top of upstream `0.4.7`. They are not achristmascarl/rainfrog releases. See [docs/fork-releases.md](docs/fork-releases.md).

## [Unreleased]

### Changed

- Fork CD no longer publishes crate `rainfrog` to crates.io or pushes Docker Hub. `Cargo.toml` sets `publish = false` until this fork has its own crate name.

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
