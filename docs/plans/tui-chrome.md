# TUI chrome (command palette, hide Schema, theme)

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.6 via #53–#55 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-22 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#20](https://github.com/drydevelopment/rainfrog/issues/20) |
| **Crate** | `rainfrog` 0.4.7-dry.5 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.6](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.6). |

---

## Decisions (locked 2026-12-22)

| Topic | Decision |
| --- | --- |
| Palette | **Normal `:`** opens a Title Case `Commands` list popup (k9s leftover from [0.4.7-dry.2](0.4.7-dry.2.md)). Type filters; `j`/`k` move; Enter runs; Esc cancels. **Insert `:` still types `:`** (`captures_key`, same idea as Insert `?` vs Help). |
| Palette catalog | **Global unique bindable user-facing actions**, one row per `Action` (human `help_label` + one preferred hint). Not the current pane’s keymap dump. Exclude internals (`Tick`, `Query(…)`, `Request*`, `ShowExecuteChooser`, `NoOp`) and `ShowCommandPalette` itself. |
| Extra panes | **Hide/show Schema only.** Default layout stays Schema \| Query \| Results. No fourth product pane. Hide Results / editor-only layout is out. |
| Hide Schema | Bindable `Action::ToggleSchema`, default **F11**. Hidden: left column is gone (`Constraint::Length(0)` / skip the split), not `MIN_SECTION_PERCENT` (that is Data fullscreen). **Alt+1 / `FocusMenu` unhides and focuses Schema.** Toggle while hidden shows and focuses Schema. Toggle while Schema is focused hides it and returns to the last Query tab. |
| Tab cycle | Skip Schema while it is hidden. Favorites `Tab` → Editor; Editor `Shift+Tab` → Favorites. |
| Fullscreen | `ToggleDataFullscreen` stays independent. Restoring fullscreen does **not** unhide Schema. Hiding Schema does not change stored `menu_width_percent`. |
| Theme | Semantic **`[theme]`** tokens in `rainfrog_config.toml`. Default values **are today’s hardcoded colors** (green = you are here, magenta keywords, LightBlue selection, …). No in-app theme picker. No second accent system. |
| Unused `Config.styles` | Per-Focus `Styles` is a ratatui-template leftover and is **not** applied to chrome. Leave the deserializer so old files still parse. Do not document it. Product is `[theme]`. |
| which-key | **Out of this epic.** Palette is the discoverability surface. |
| Keys we do not steal | `q` / `Alt+q` abort, Normal `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, `Tab` / `Shift+Tab` focus, F5 / `Ctrl+Enter` execute, F8 format, Insert `Ctrl+u` grouped format undo. In-buffer `/` `n` `N` `*` stays wrap-safe overlay search. Do not steal Data `P` `y` `Y` `o` `r` `[` `]` `x`, Menu `y` `R` `hjkl` `g`/`G` `/`, F2 consoles, F3 go-to-object, F4 connections, F6 external, F7 bypass, F9 buffer, F10 explain. |
| Footer / empty hint | Compact footer and the 50-column empty-editor hint **do not** grow `:` or F11. `F5` / `F9` / `F8` stay. Help and README list them. |
| Persistence | Palette, Schema-hidden, and theme-from-config: hidden flag dies with the process. Theme lives in TOML. |

Product owner: Doug Yoder. Command palette is TUI chrome (k9s `:`), not DataGrip Cmd+Shift+A and not Neovim Ex. Hide Schema is DataGrip’s hide-tool-window. Sacred keys and Title Case chrome stay locked (do not re-open them).

---

## Overview

[docs/plans/tui-developer-ux.md](tui-developer-ux.md) shipped Title Case, the one-row footer, `?`/`F1` Help, Output colors, and green = you are here. It explicitly left **command palette, extra panes, and a theme system** out of dry.2.

This epic is those leftovers, without exploding the three-pane layout:

1. **`:` Commands.** Fuzzy-ish filter over real actions, then dispatch.
2. **Hide Schema.** Query + Results can use the full width; Alt+1 brings Schema back.
3. **`[theme]` tokens.** One table, today’s colors as the default so existing TestBackend assertions stay green.

Do not start which-key, a fourth pane, hide-Results, or a theme picker UI.

---

## Background

### Layout is three panes and cannot go to zero width

`App::draw_layout` (`src/app.rs`) splits horizontally by `menu_width_percent` (default 25, clamp 10–90) then vertically by `tabs_height_percent`. Schema always occupies that left column. `ToggleDataFullscreen` sets both percents to `MIN_SECTION_PERCENT` (10), so Schema is a sliver, not gone. There is no `schema_hidden` flag.

`CycleFocusForwards` is Menu → Editor → Data → History → Favorites → Menu. `FocusMenu` is Alt+1 in every pane keymap.

### `:` is free; Insert `?` is the capture pattern to copy

No `Char(':')` handling in `src/vim.rs`. Unknown Normal keys become `Pending`. `.config/rainfrog_config.toml` does not bind `":"`. F11 and F12 are unbound (richer-explorer reserved F12 against go-to-object).

`Editor::captures_key` swallows Insert `?` so App does not open Help, and swallows search-prompt printables so `/` can contain `?`. Binding Editor `":"` without also capturing Insert `:` would steal typing a Postgres cast (`::int`) and named parameters (`:id`). Search prompt already captures unmodded `Char(_)`, so `:` in `/` stays a pattern character.

Ctrl+p is completion navigation (`README.md`), not a palette chord.

### Actions vs Help labels

`Action::help_label` (`src/action.rs`) maps the bindable user-facing variants to Title Case English (`Run current`, not `SubmitEditorQuery`). Everything else falls through to `Display`. Help (`src/popups/help.rs`) lists **per-focus** bindings via `listed_bindings`. A palette that only mirrored the current keymap would hide `Format` from Schema and `Toggle Schema` until you already knew the key.

`PopUpKind::List` already frames ExecuteChooser. Palette is the same family, with a filter field.

### Colors are hardcoded; `Config.styles` is unused

Focus green, keyword magenta, selection LightBlue, statement `DarkGray`, Output ok/error, popup kinds: all `Color::…` literals in `app.rs`, `editor.rs`, `data.rs`, `menu.rs`, `history.rs`, `favorites.rs`, `popups/mod.rs`, `focus.rs`. `Config.styles: Styles` (`HashMap<Focus, HashMap<String, Style>>`) deserializes `parse_style` strings and is never read by draw. `parse_color` in `src/config.rs` is the TOML color vocabulary to reuse.

### DataGrip / k9s (what we take)

| Situation | DataGrip / k9s | This epic |
| --- | --- | --- |
| Find action | Cmd+Shift+A | **Normal `:`** (k9s; dry.2 leftover) |
| Hide Database tool window | Hide / restore | **Toggle Schema**; Alt+1 restores |
| Extra editor / services pane | Many tool windows | **Out** (keep three-pane default) |
| Theme | IDE theme picker | **TOML tokens only**; default = today |

We do **not** take Neovim `:` as Ex, DataGrip’s many simultaneous tool windows, or a second color system before `[theme]` lands.

---

## Goals / Non-goals

**Goals**

- Normal `:` (every pane) opens `Commands`; filter + Enter dispatches a real `Action`.
- Insert `:` and search-prompt `:` do not open the palette.
- F11 hides Schema; layout is Query over Results; Alt+1 / `ToggleSchema` restores.
- Tab/Shift+Tab skip hidden Schema.
- `[theme]` overrides tokens; omitted keys keep today’s colors; green remains the default focus accent.
- Help / README document `:`, F11, and `[theme]`.

**Non-goals**

- which-key, command-line `:` / Ex, regex palette scoring (fzf).
- A fourth top-level pane, hide Results, split editor, or persisting Schema-hidden.
- In-app theme picker, light/dark named schemes beyond `[theme]` keys, or wiring the unused per-Focus `styles` map.
- Result-set tabs (#12, shipped), Output as a tab, EXPLAIN as a pane (#13).
- Changing sacred keys or Title Case chrome.

---

## Design

### Command palette (PR 1)

`Action::ShowCommandPalette`. Default `":"` in `[keybindings.Menu]`, `Editor`, `History`, `Data`, `Favorites` (not PopUp). Help label **Commands**.

`Editor::captures_key`: Insert unmodded `:` is captured (extend the Insert `?` arm). Search prompt already captures `Char(_)`.

New `src/popups/command_palette.rs`, `PopUpKind::List`, title ` Commands `. Rows:

```text
> Run current          F5
  Run buffer           F9
  Format               F8
  Toggle Schema        F11
  Focus Schema         ALT + 1
  …
```

Build once from `config.keybindings`: unique `Action`s that are `palette_eligible()` (the `help_label` match arms, plus `ToggleSchema` / `ShowCommandPalette` after they exist). Preferred hint: Editor binding if present, else first listed. Sort by `help_label`.

Filter: case-insensitive substring on label **or** hint as the user types. `j`/`k` / arrows move in the filtered list. Backspace edits the filter. Enter → `PopUpPayload::Dispatch(Action)` (new payload). Esc / empty Enter → `Cancel`. `q` is **not** abort here (popup owns keys); abort stays App-level when no popup.

App: close popup (`last_focused_component`) **then** `action_tx.send(dispatched)`. Do not dispatch `ShowCommandPalette`.

Compact footer: no `:` glyph. Empty-editor hint unchanged.

### Hide Schema (PR 2)

`Action::ToggleSchema`. Default `"<F11>"` in the same five keymaps. Help label **Toggle Schema**. Palette (PR 1) lists it once F11 exists; until PR 2, palette still ships without this row.

`App` field `schema_hidden: bool` (default false) plus remembered `menu_width_percent` (already stored). `draw_layout`:

| `schema_hidden` | Horizontal split |
| --- | --- |
| false | today’s `Percentage(menu_width)` / rest |
| true | Schema constraint `Length(0)` (or a single-column layout). Do not draw Menu. Mouse has no Schema hit-target. |

`FocusMenu`: `schema_hidden = false`, then `set_focus(Focus::Menu)`.

`ToggleSchema` on:

- visible + focus Menu → hide, `set_focus(last_focused_tab)` (Editor/History/Favorites).
- visible + other focus → hide, stay on that focus.
- hidden → show, `set_focus(Focus::Menu)`.

If focus is Menu when we hide, never leave `state.focus == Menu` with no pane.

`CycleFocusForwards` / `Backwards`: when hidden, Favorites ↔ Editor, skip Menu. Alt+2–5 unchanged.

`IncreaseSectionSize` / `DecreaseSectionSize` while hidden and focus would have been Menu: no-op (focus is never Menu while hidden). Data fullscreen still uses `MIN_SECTION_PERCENT` on the stored percents; if Schema is hidden, the left column stays zero width even in “fullscreen” restore until unhidden.

Tests: draw with Schema hidden has no `Tables` / schema title in the left cells; Alt+1 after hide focuses Menu and the column is back; Tab from Favorites with hidden Schema focuses Editor.

### Theme (PR 3)

New `src/theme.rs` (or a `Theme` struct on `Config`):

| Token | Default (today) | Used for |
| --- | --- | --- |
| `focus` | green | focused border, selected tab reverse, footer keys, current search match |
| `muted` | dark gray / dim | unfocused borders, timestamps, comments, other search matches |
| `keyword` | magenta | SQL keywords |
| `string` | cyan | string literals |
| `number` | light yellow | numbers |
| `line_number` | yellow | gutter |
| `selection` | light blue | visual-line (wins over statement + search) |
| `statement` | dark gray | current-statement background |
| `ok` | green | Output success, empty-ok copy |
| `error` | red | Output error, danger popup, `DataState` error |
| `warn` | yellow | confirm popup, cancelled |
| `list` | white | List popup frame |
| `help` | gray | Help frame |

TOML:

```toml
[theme]
focus = "green"
keyword = "magenta"
```

Reuse `parse_color`. Unknown / missing keys → default. Put a copy on `AppState` (or pass `&Theme` through draw) so components stop using `Color::Green` literals.

Default theme keeps every existing TestBackend color assertion. A unit test loads `[theme] focus = "cyan"` and checks a focused border is not green.

Do not add `[styles.Editor]` docs. Do not add a Commands row that opens a theme picker.

Help: a short static note that colors live in `[theme]`. README: a small table of tokens.

---

## PR slices

Stacked off `origin/main`. Merge commits bottom-up. Child `--base` is the parent branch. Independent of [#13](https://github.com/drydevelopment/rainfrog/issues/13)–[#19](https://github.com/drydevelopment/rainfrog/issues/19). Do not file `type:slice` issues unless asked.

### PR 1 — Command palette

- **Title:** `feat: open a command palette with :`
- **Branch:** `feat/command-palette` from `origin/main`
- **Dependencies:** none
- **Files:** `src/popups/command_palette.rs` (new), `src/popups/mod.rs`, `src/action.rs`, `src/app.rs`, `src/components/editor.rs` (`captures_key`), `.config/rainfrog_config.toml`, `src/config.rs` tests, `CHANGELOG.md`
- **Behavior:** `:` in Menu/Editor(Normal)/History/Data/Favorites opens `Commands`. Filter + Enter dispatches. Insert `:` types. Search prompt `:` is a pattern char. Help label Commands. Compact footer / empty-editor hint unchanged.
- **Tests:** Insert `:` does not emit `ShowCommandPalette` (`captures_key`). Normal `:` does. Filter `run` keeps `Run current` / `Run buffer`. Enter on `Format` yields `Dispatch(FormatQuery)`. Esc cancels. Palette body contains `Run current` and not `SubmitEditorQuery`. Default config binds `":"` on the five panes.
- **Out of this PR:** F11, `schema_hidden`, `[theme]`, Help/README beyond CHANGELOG **Added**.

### PR 2 — Hide Schema

- **Title:** `feat: hide the Schema pane with F11`
- **Branch:** `feat/hide-schema` from `feat/command-palette`
- **Dependencies:** PR 1
- **Files:** `src/app.rs` (`draw_layout`, focus cycle, `ToggleSchema` / `FocusMenu`), `src/action.rs`, `.config/rainfrog_config.toml`, `src/popups/command_palette.rs` (new row once eligible), `CHANGELOG.md`
- **Behavior:** F11 toggles Schema off the layout. Alt+1 unhides and focuses. Tab skips hidden Schema. Data fullscreen does not force Schema visible. Palette lists Toggle Schema. Footer / empty hint still omit F11.
- **Tests:** Hidden draw: Schema column width 0 / no Tables header. `FocusMenu` after hide restores a non-zero Schema column and `Focus::Menu`. Cycle: hidden Favorites `Tab` → Editor. Toggle from Menu lands on last Query tab. `test_draw_layout_applies_resized_percentages` still passes when Schema is shown. Palette contains `Toggle Schema` and `F11`.
- **Out of this PR:** theme tokens, Help/README polish.

### PR 3 — Theme + Help / README

- **Title:** `feat: theme tokens and document TUI chrome`
- **Branch:** `feat/tui-chrome-docs` from `feat/hide-schema`
- **Dependencies:** PR 2
- **Files:** `src/theme.rs` (new) or `src/config.rs`, draw sites that currently hardcode `Color::Green` / keyword / Output / popup kinds, `src/popups/help.rs`, `README.md`, `.config/rainfrog_config.toml` (commented `[theme]` example), `CHANGELOG.md`
- **Behavior:** `[theme]` overrides; defaults match today’s colors. Help documents `:`, F11, Insert `:` types, `[theme]`. README general / query-editor tables: `:` Commands after Help, F11 with layout keys (not between Alt+1 and Alt+2).
- **Tests:** Default theme: existing green/magenta assertions still pass. Custom `focus = "cyan"` changes a focused border. Help contains `Commands`, `F11` / `Toggle Schema`, and not `ShowCommandPalette`. Empty-editor hint still F5 / F9 / F8 only.
- **Out of this PR:** which-key, named scheme picker, `Config.styles` revival.

---

## Testing Plan

- Unit tests next to `command_palette.rs`, `app.rs` layout/focus, `theme` / config parse, and `editor` `captures_key`. **No live DB.**
- Cover: Insert `:` vs Normal `:`; search prompt `:` does not open Commands; filter + Enter; Schema hidden/shown draw; Tab skip; Alt+1 restore; default theme keeps green; override changes focus color.
- After each PR: `make ci`.
- Manual (`make dev`): Normal `:`, type `format`, Enter; Insert type `::int`; F11 then write SQL full-width; Alt+1; F11 from Schema returns to Query; `?` still Help.

No browser e2e. TestBackend for palette body, Schema column, and theme.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres).

### Backend / API

Does not apply. No new database protocol.

### Frontend / client

- Palette, hide Schema, and default/override theme are unit-tested.
- Existing `cargo test --workspace --all-features` must pass (layout resize, Query tabs, Vim search, Help labels).

### End-to-end

Skip automated e2e. Manual smoke: `:`, F11, Alt+1, Insert `::`, `q` / Tab / F5 / F8.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent. Do not silence clippy.
- Match List popup / Query-tab selected style / Title Case labels.

### Regressions

| Behavior | Guard |
| --- | --- |
| Insert `?` | Still inserts; F1 Help. |
| Insert `:` | Types `:` (`::int`, `:id`). |
| `/` search | Prompt still captures `:`; overlay search unchanged. |
| Data fullscreen | Still 10% sliver when Schema is shown; does not unhide. |
| Layout resize | `MIN_SECTION_PERCENT` clamp tests still pass with Schema visible. |
| Compact footer | No required `:` / F11. Empty hint still F5 / F9 / F8. |
| Sacred keys / F2–F10 | F11 is the only new default F-key. |

---

## Implementation order

1. **PR 1 — Palette.** `feat/command-palette` from `origin/main`. CHANGELOG **Added**.
2. **PR 2 — Hide Schema.** `feat/hide-schema` stacked on PR 1.
3. **PR 3 — Theme + Help / README.** `feat/tui-chrome-docs` stacked on PR 2.

Do not commit, push, or open GitHub PRs until asked. Do not `gh issue create` for slices unless asked.

---

## Assumptions

- k9s `:` is the right chord: dry.2 already promised it, Ctrl+p is completion, F-keys through F10 are taken.
- Hide Schema is the extra-pane that matches “do not explode the three-pane default.” A fourth pane would fight Schema / Results / Output / consoles that already exist.
- Theme-as-TOML is enough for a daily driver; a picker can wait until someone needs more than one file.
- `palette_eligible` tracking `help_label` keeps internals out without a second Action taxonomy.

---

## Open questions

Leftovers only. Do not re-open `:` vs Ctrl+p, hide-Schema vs a fourth pane, sacred keys, or Title Case chrome.

- Fuzzy ranking beyond substring (later).
- Persist Schema-hidden in config.
- Named light/dark tables as additional `[theme]` presets.
- which-key overlay sharing the palette catalog.

---

## Changelog / release notes (when it ships)

Under `[Unreleased]`. Do not invent a cut number.

- PR 1 **Added:** Command palette on `:` (Insert `:` still types).
- PR 2 **Added:** Hide Schema with F11; Alt+1 restores.
- PR 3 **Added:** `[theme]` color tokens (optional). Help/README; skip an extra Added unless PR 1/2 wording is incomplete.
