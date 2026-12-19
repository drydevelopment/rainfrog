# TUI developer UX — chrome, capitalization, and SQL readability

| Field | Value |
| --- | --- |
| **Status** | Implemented in working tree (uncommitted; four PRs not yet split/pushed) |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-18 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Crate** | `rainfrog` 0.4.7-dry.1 (working tree includes 0.4.7-dry.2) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Next fork cut after `0.4.7-dry.2` (expected `0.4.7-dry.3`) via `make fork-release`. |

---

## Decisions (locked 2026-12-18)

| Topic | Decision |
| --- | --- |
| Capitalization | Chrome uses capitals. See [Copy](#copy). Lowercase-everything is not a constraint. |
| Keys | Display keys uppercase: `F5`, `ALT + ENTER`. Config TOML tokens stay lowercase. Vim motion case stays as bound. |
| Color | One accent: **green = you are here**. SQL is the loudest object in the editor. Keys bright, labels dim. |
| Current statement | Visible on 16-color terminals: gutter bar + `DarkGray` / indexed background. Visual-line LightBlue stays on top. |
| Footer | Styled spans, not one blue string. Status left, keys right. Last-run time as `131ms` / `1.3s`, not `00:00.131s` on the editor border. |
| Output | Colored log (dim time, default SQL, green ok, red error). Data title shows `2/5` while a script runs. |
| Help | Pager with human labels. Distinct chrome from confirms. `J`/`K` scroll. |
| Popups | Confirm = yellow; destructive = red; chooser = list; help = dim/white frame. |
| Syntax | Comments dim, strings and numbers distinct, keywords as today. `/` search still blocked while keyword highlighting owns `set_search_pattern`. |
| History / favorites | One compact line per entry. No dash rules. |
| Out of this cut | Command palette, which-key, extra panes, result-set tabs, theme system, `/` search. |

---

## Overview

`0.4.7-dry.2` fixed **what runs** (current statement, buffer, Output log) and **where keys live** (one-row footer, `?`/`F1`). The panes still look like a bag of ratatui defaults: green focus, magenta keywords, light-blue selection, yellow line numbers, all-blue footer, all-yellow popups, and a near-black “current statement” wash that disappears on a dark terminal.

This cut is **developer UX of the TUI**: make the existing three-pane Vim SQL client scannable. Layout stays. Chrome starts telling the truth.

Four PRs:

1. **Readability.** Title Case chrome. Visible statement mark. Footer spans. `131ms`.
2. **Results / Output.** Colored log, real in-pane tabs, script progress in the title.
3. **Help and popups.** Human Help pager; chooser as a list; danger confirms in red.
4. **SQL and lists.** Syntax colors beyond keyword magenta; compact History/Favorites; empty/running copy.

---

## Why everything is lowercase

It is an **upstream aesthetic**, not a platform limit. Rainfrog copied the lazygit / k9s / helix habit of quiet lowercase chrome (`query`, `history`, `loading...`, `no results`, `[<enter>] rows`). That look says “this is a power-user TUI.” It also makes every label the same weight as SQL identifiers, so the UI never forms a hierarchy.

The fork already mixes styles:

| Already Title Case | Still lowercase |
| --- | --- |
| Menu section headers `Tables` / `Views` / `Functions` | Tabs `query` `history` `favorites` |
| Vim modes `NORMAL` / `INSERT` (keep) | Data `results \| output` |
| Confirm body “Are you sure…” | Menu actions `rows`, `columns`, `rls policies` |
| Popup default `" Confirm Action "` | Footer `current` `buffer` `format` `help` |
| | Empty states `loading...` `no results` `query cancelled.` |
| | Completion title ` suggestions ` |

There is nothing wrong with capitalization. This cut standardizes it.

---

## Copy

**Title Case** — pane titles, tabs, popup titles, menu actions, section headers:

`Query`, `History`, `Favorites`, `Results`, `Output`, `Help`, `Execute`, `Suggestions`, `Rows`, `Columns`, `Constraints`, `Indexes`, `RLS Policies`, `Schema Definition`, `Entire Buffer`.

**Sentence case** — status, empty states, footer *labels* (the word after the key):

`Loading…`, `No results.`, `Query cancelled.`, `Run a statement to see rows.`, `Current`, `Buffer`, `Format`, `Help`.

**Keys** — uppercase in footer, Help, empty-editor hint, and popup chrome. Config TOML and `key_event_to_string` stay lowercase (`<f5>`, `<alt+enter>`); display is a formatter on top (`format_footer_key_hint` / shared helper used by Help).

| Kind | Display |
| --- | --- |
| Function keys | `F1` `F5` `F8` `F9` |
| Named keys | `ENTER` `ESC` `TAB` `SPACE` `BACKSPACE` `DELETE` `UP` `DOWN` `LEFT` `RIGHT` `HOME` `END` `PGUP` `PGDN` |
| Modifiers | `CTRL` `ALT` `SHIFT` |
| Combos | `ALT + ENTER` `CTRL + C` `SHIFT + TAB` `ALT + 1` (spaces around `+`, no `<>`) |
| Punctuation | as typed: `?` `/` |
| Letter app bindings | uppercase: `Y` `R` `O` `Q` |
| Vim help block | bound case: `j` / `J`, `dd`, `p` / `P`, `$` (case is the binding) |

**Leave alone**

- Vim modes: `NORMAL` / `INSERT` / `VISUAL` / `VISUAL LINE` / `REPLACE`.
- Schema, table, column, and function names from the database.
- SQL in the editor and in Output previews.

Footer shape after this cut:

```
postgres/app  NORMAL  stmt 2/5 │ F5 Current  F9 Buffer  F8 Format  ? Help
```

Help overlay uses the same English (`Run current`, not `SubmitEditorQuery`). Title is `Query editor`, not `Help — Editor`.

---

## Visual system

Keep green as “you are here.” That is already the frog.

| Token | Role |
| --- | --- |
| **Focus** | Green border + green title on the active pane only |
| **Muted** | Dim / dark gray for unfocused borders, labels, timestamps |
| **SQL keyword** | Magenta (or cyan if a follow-up wants it); strings, comments, numbers each get their own |
| **Current statement** | Left gutter `▏` (or reversed space) + `Color::DarkGray` / `Indexed(236)` background |
| **Selection** | Light blue, as today; wins over statement mark |
| **Ok / running** | Green |
| **Error / danger** | Red (errors, DROP / script confirm) |
| **Warn** | Yellow (transaction confirm, cancelled) |

Do not add a second accent. Do not introduce a theme config in this cut.

---

## Background (what is on screen today)

Grounded in `src/app.rs`, `src/components/{editor,data,menu,history,favorites}.rs`, `src/popups/`, `src/vim.rs`, `src/completion/render.rs`.

**Current-statement highlight is almost invisible.** `highlight_statement_rows` in `editor.rs` paints `Color::Rgb(32, 40, 52)` on `Reset` cells after scanning gutter digits. On a typical dark terminal that is a 2% luminance bump. The feature from 0.4.7-dry.2 does not read as a feature.

**Footer is one blue string.** `render_hints` applies `Style::default().fg(Color::Blue)` to the whole line. `postgres/app`, `NORMAL`, `stmt 2/5`, `<f5> current`, and `? help` have the same weight. The 0.4.7-dry.2 plan asked for key-in-accent, label dim; the implementation did not land that.

**Help is a debug dump.** `Help — {focus:?}`, bindings as `<alt+1>  FocusMenu`, Vim section points at `src/vim.rs`. Same yellow confirm chrome. No scroll.

**Output is unstyled.** `format_execution_log` concatenates timestamps, SQL, `ok`, and `ERROR:` as default foreground. During a buffer run the play-by-play is the product.

**Duration is a stopwatch on the editor (and history) border.** `00:00.131s` in `editor.rs` / `history.rs`. Developers want `131ms`. It also duplicates Vim mode (`{MODE}` on the editor title *and* `NORMAL` in the footer).

**SQL coloring is one magenta regex.** Keyword highlighting owns `TextArea::set_search_pattern`. Strings, comments, and numbers are unstyled.

**History / favorites burn rows.** Each item is yellow timestamp + N SQL lines + a 200-character `---` rule.

**Every popup is a confirm.** Default title `" Confirm Action "`, yellow border, centered padding. Help, chooser, name-favorite, and DROP share that frame.

**Focus is only a green box.** Correct, quiet. The focused pane needs interior cues (statement mark, footer mode) more than a louder border.

---

## PR slices

Land on `main` with **merge commits**, bottom-up if stacked. `--repo drydevelopment/rainfrog`. Base the first PR on `main` after 0.4.7-dry.2 is on `main`; until then, stack on `fix/vim-visual-line-viewport` (the dry.2 working branch).

Changelog: each PR writes user-facing bullets under `## [Unreleased]`. The cut moves them to `## [0.4.7-dry.3]`.

### PR 1 — `feat/tui-readable-chrome`

**Files:** `src/app.rs`, `src/components/editor.rs`, `src/components/menu.rs`, `src/components/data.rs`, `src/components/history.rs`, `src/components/favorites.rs`, `src/completion/render.rs`, `src/popups/*.rs`, `src/sql_script.rs` (chooser label), `.config/rainfrog_config.toml` only if a label is hardcoded there, `README.md`, `CHANGELOG.md`.

- Apply the [Copy](#copy) rules to every user-visible chrome string (inventory below). Tests that `contains("loading...")` / `contains("query")` update to the new strings.
- Current-statement mark: gutter bar + `DarkGray`/`Indexed(236)` background; line numbers in range use focus color, others dim. Drop `Rgb(32,40,52)`. Visual-line overlay still wins.
- Footer as `Line` of `Span`s: connection dim, vim mode reversed green when Editor is focused, `stmt 2/5` when the splitter finds more than one statement, keys green, labels dim. One `Abort` hint, not the word twice. Display keys via `format_footer_key_hint`: uppercase tokens, ` + ` between modifiers, drop `<>`. Do not change `key_event_to_string` or TOML.
- Last-run duration: `format_duration` helper (`12ms` / `1.3s` / `1m 02s`) in the footer when a query has finished. Remove the `00:00.131s` editor/history title. Vim mode stays in the footer; editor border title is empty or duration-free.
- Menu nested actions: `Rows`, `Columns`, `Constraints`, `Indexes`, `RLS Policies`, `Schema Definition`. Title `(schema)` → `(Schema)` or drop the parenthetical if the icon is enough.

### PR 2 — `feat/tui-output-tabs`

**Files:** `src/components/data.rs`, `src/app.rs` (script progress into title/state), `CHANGELOG.md`, `README.md`.

- Output log as styled `Line`s: dim `[22:04:01]`, default SQL, green `50 rows  31ms`, red `ERROR: …`. Separators DarkGray.
- `results | output` uses the same tab language as Query/History/Favorites: reversed active, dim inactive. Counts allowed (`Output 12`). Row/cell preview stays to the right of the tabs.
- While `QueryScript` is in flight: data title `Output  2/5`. Loading copy `Running 2/5…` instead of `loading...`.
- Empty results: `Run a statement to see rows.`

### PR 3 — `feat/tui-help-popups`

**Files:** `src/popups/{mod,help,execute_chooser,confirm_query,confirm_script,confirm_tx,confirm_bypass}.rs`, `src/app.rs` (`render_popup`), `CHANGELOG.md`.

- Help: title `Help`; heading per focus (`Query editor`, `Schema`, `Results`, …). Keys as footer glyphs (`F5`, `ALT + ENTER`). English labels (`Run current`, `Focus Query`). Short Vim block with no source paths; Vim motions keep bound case (`j`/`J`). `J`/`K`/`PGUP`/`PGDN` scroll. Dim/white frame, not yellow. Reuse the same key-display helper as the footer.
- `PopUp` grows `border_style` (or `kind`: Confirm / Danger / List / Help). Default confirm stays yellow. `ConfirmQuery` / `ConfirmScript` for DROP/DELETE/script → red. Execute chooser: list with `>` on current, dim `Entire Buffer`.
- Help open/close still must not send `Query`. Insert `?` still inserts; `F1` still opens Help.

### PR 4 — `feat/tui-syntax-lists`

**Files:** `src/components/editor.rs`, `src/components/history.rs`, `src/components/favorites.rs`, `src/vim.rs` only if overlay order requires it, `CHANGELOG.md`.

- After render (same pass as statement highlight): comments dim, string literals one color, numbers another. Keywords stay on `set_search_pattern` (magenta). `/` search stays blocked.
- History and Favorites: one line per entry (dim relative time or timestamp, truncated first SQL line, no `---`). Selected row reversed. Copied state stays a prefix, not a multi-line blob.
- Empty editor: dim `F5 Run current · F9 Run buffer · F8 Format` inside the pane, gone once there is text.

---

## Inventory (PR 1 strings)

| Location | Today | After |
| --- | --- | --- |
| Tabs (`app.rs`) | `query` `history` `favorites` | `Query` `History` `Favorites` |
| Data tabs | `results \| output` | `Results \| Output` |
| Menu title | `loading...` `(schema)` | `Loading…` `(Schema)` |
| Menu actions | `rows` `columns` `constraints` `indexes` `rls policies` `schema definition` | Title Case |
| Data empty | `no results` `loading...` `query cancelled.` | `No results.` `Loading…` `Query cancelled.` |
| Completion | ` suggestions ` | ` Suggestions ` |
| Footer labels | `current` `buffer` `format` `help` `abort` `output` `clear` | `Current` `Buffer` `Format` `Help` `Abort` `Output` `Clear` |
| Menu footer | `enter preview  / search  R reload` | `ENTER Preview  / Search  R Reload` |
| History/Favorites footer | `I edit  y copy  D delete` | `I Edit  Y Copy  D Delete` |
| Footer keys | `<f5> current` `<alt + enter>` | `F5 Current` `ALT + ENTER` (no `<>`) |
| Chooser | `entire buffer (N statements)` | `Entire Buffer (N statements)` |
| Help title | ` Help ` | ` Help ` (already fine); body is not |
| Confirm default | ` Confirm Action ` | ` Confirm ` |
| Execute chooser title | ` Execute ` | ` Execute ` |

Schema and table names are unchanged.

---

## Files / areas

| Area | Files |
| --- | --- |
| Layout / footer / tabs / popup frame | `src/app.rs` |
| Key display (`F5`, `ALT + ENTER`) | `format_footer_key_hint` in `src/app.rs`; Help reuses it. TOML / `key_event_to_string` unchanged. |
| Editor highlight, duration, empty hint, syntax overlay | `src/components/editor.rs` |
| Data tabs, Output style, loading copy | `src/components/data.rs` |
| Menu titles and nested actions | `src/components/menu.rs` |
| History / favorites list density | `src/components/history.rs`, `src/components/favorites.rs` |
| Completion title | `src/completion/render.rs` |
| Help, chooser, confirms | `src/popups/` |
| Chooser label | `src/sql_script.rs` |
| Docs | `README.md`, `CHANGELOG.md`, this plan |

---

## Quality bar

- **Style:** `cargo fmt --all --check`, `cargo clippy --all-targets --all-features --workspace -- -D warnings`. Do not silence clippy.
- **TUI:** unit tests with `TestBackend` for strings and styles. No browser e2e. Smoke is `make dev` / `make dev-sqlite`.
- **Do not steal:** `Q` / `ALT + Q` abort, Normal `CTRL + C` quit, `CTRL + F` / `ALT + F` favorites, `TAB` / `SHIFT + TAB` focus, `ALT + ENTER` / `F5` execute, `F8` format, Insert `CTRL + U` grouped format undo. Insert `?` still inserts.

**PR 1**

- Draw tests: tab row contains `Query`, `History`, `Favorites`; menu actions contain `Rows`; data empty state is `No results.`
- Current-statement rows use a non-`Reset` background that is not `Rgb(32,40,52)`; visual-line LightBlue still covers the last row.
- Footer `Line` has more than one span style (key vs label). `131ms` appears after a finished query; editor title has no `00:`.
- Existing footer remapping test still finds `X` + `Current`.
- Footer and Help render `F5` and `ALT + ENTER`; they do not render `f5` or `alt + enter`. TOML fixtures still use `<f5>` / `<alt+enter>`.

**PR 2**

- Output draw: an `LogStatus::Error` line uses red; an ok line uses green.
- Title contains `Results` and `Output`; active tab is reversed.
- Script in flight: title or loading copy contains `2/5` (use a fixture `ScriptProgress`).

**PR 3**

- Help body contains `Run current` and does not contain `SubmitEditorQuery` or `src/vim.rs`.
- Help `J`/`K` change scroll offset; `ESC` closes without `Query`. Vim block still contains lowercase `j` as a motion.
- ConfirmScript border style is red; ExecuteChooser title stays `Execute`.

**PR 4**

- Editor draw: a `-- comment` line is dimmer than a keyword on the next line (fg differs).
- History with two entries: buffer has no `---` rule; each entry occupies one SQL line.
- Empty editor shows `F5`; after `insert_str` the hint is gone.

**Regressions**

- 0.4.7-dry.2 run model: caret on statement 2 still runs only statement 2; chooser on blanks; visual subquery; buffer stop-on-error; one batch confirm.
- Keyword highlighting still uses the textarea search slot.
- ConfirmQuery / ConfirmBypass / transaction popups still fire for a single DELETE/UPDATE.
- Menu preview queries still auto-run.
- Visual-line yank/paste (`p` below) from 0.4.7-dry.1.
- Layout tests (`test_draw_layout_applies_resized_percentages`, fullscreen) still pass; 1-row footer geometry is unchanged.

---

## Out of this cut

Command palette, which-key tree, extra top-level panes, result-set tabs, DataGrip clone, theme/config color schemes, in-buffer `/` `n` `N` `*`, persisting the Output log, exec-vs-fetch split, PostgreSQL notice capture.

---

## Implementation order

1. PR 1 — Title Case chrome, statement mark, footer spans, duration, uppercase keys.
2. PR 2 — Output colors, Results/Output tabs, script progress in the title.
3. PR 3 — Help pager, popup kinds, danger confirms.
4. PR 4 — SQL syntax overlay, compact History/Favorites, empty-editor hint.

Kickoff (2026-12-18): implement in this working tree; commit / split PRs / push only when asked. `stash@{0}` `wip: mac option-digit remap` stays.

## Verification

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features --workspace -- -D warnings
cargo test --workspace --all-features
```

No browser e2e (binary TUI). Smoke is `make dev` / `make dev-sqlite`. Baseline is the existing suite on this branch (`ebdcf2e` plus this plan).

## After the PRs

1. Merge each PR with `--merge` (`gh pr merge N --repo drydevelopment/rainfrog --merge`).
2. Move `CHANGELOG.md` `[Unreleased]` into `## [0.4.7-dry.3] - YYYY-MM-DD` (or whatever the next fork version is if 0.4.7-dry.2 has not been cut yet — then this work can ride with dry.2).
3. From a clean `main`: `make fork-release version=…`.
4. Rewrite GitHub release notes from the changelog.
