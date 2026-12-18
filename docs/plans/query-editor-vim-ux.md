# Query Editor Vim UX

| Field | Value |
| --- | --- |
| **Status** | In progress (PR 1) |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-18 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Crate** | `rainfrog` 0.4.7 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |

---

## Overview

The query editor’s Vim layer (`src/vim.rs`, used by `src/components/editor.rs`) is a subset of the [ratatui-textarea vim example](https://github.com/rhysd/tui-textarea/blob/main/examples/vim.rs). It is good enough to move around and type SQL, and visual-line (`V`) plus linewise `p` now match Vim. It is still a poor Vim for the motions people actually use while editing queries.

This plan is **not** “port Vim.” The target is: a Vim user editing SQL in rainfrog should not be surprised by the keys they hit every minute. Full Vim, macros, visual-block, marks, and named registers are out.

Work is already on `fix/vim-visual-line` (whole-line `V` highlight, linewise yank/paste). Later PRs stack on that.

Three incremental slices after visual-line:

1. **PR 1 — Muscle memory.** Counts, word objects (`iw`/`aw`), EOL `a`/`x`, character-wise `p`/`P`, `Y`=`yy`, `s`, `^` vs `0`, Esc-from-insert moves left.
2. **PR 2 — SQL editor motions.** `%`, `{`/`}`, `J`, `gcc`/`gc`, `>>`/`<<`, `f`/`F`/`t`/`T`/`;`/`,`.
3. **PR 3 — Repeat and extras.** `.` repeat, `W`/`B`/`E`, visual `o`, `gv`. In-buffer `/` search is **blocked** until keyword highlighting no longer owns `TextArea`’s single search slot.

---

## Background & Motivation

### Current state (`src/vim.rs`)

Present today:

- Modes: Normal, Insert, Visual, VisualLine, Replace (single `r`), Operator (`y`/`d`/`c`).
- Motions: `hjkl`, `w`/`e`/`b`, `0`/`$`/`^` (the last two are the same: `CursorMove::Head`), `gg`/`G`.
- Insert: `i`/`I`/`a`/`A`/`o`/`O`.
- Line ops: `dd`/`yy`/`cc` (double operator), `D`/`C`/`S`/`X`, visual `y`/`d`/`c`.
- Visual-line (`V`) selects whole lines, extends with `j`/`k`, yanks with a trailing newline, `p` inserts below.
- Undo/redo: `u` / `Ctrl+r`. Scroll: `Ctrl+e/y/d/u` and page keys.

Broken or missing relative to muscle memory:

| Key / sequence | What happens now | What Vim users expect |
| --- | --- | --- |
| `3j`, `2dd`, `10G` | Digits are pending no-ops (except `0` = head of line) | Repeat / go to line |
| `ciw`, `diw`, `daw` | `i` in operator-pending **enters Insert** and cancels the operator. `a` after `d`/`y` is a stub that recenters on `WordBack` and stays in Operator | Inner/around word objects |
| `a` on last character | `CursorMove::Forward` wraps to the next line | Insert after last character, stay on the line |
| `x` on last character | Inclusive `Forward` can wrap and cut the newline | Delete the character under the cursor |
| Character-wise `p` | `insert` at the cursor | Insert **after** the cursor |
| `P` | Unbound (falls through to pending) | Paste before cursor / line above |
| `Y` | Unbound | Yank line (`yy`, Neovim/sane-default — not Vim’s yank-to-EOL) |
| `s` | Unbound | `cl` — substitute character, enter Insert |
| `^` | Same as `0` (`Head`) | First non-blank |
| Esc from Insert | Cursor stays on the insert position | Move one left onto the last typed character |
| `%` `{` `}` `J` `>>` `f` | Unbound | Matching bracket, paragraph, join, indent, find-char |

`q` in Normal is **abort query** (`Editor::transition_vim_state`), not a Vim command. `Ctrl+f` is save-favorite. `Ctrl+c` in Normal is quit. `Tab` in non-Insert cycles focus. Those must not be stolen.

### Keyword search occupies the textarea search slot

`Editor` sets `textarea.set_search_pattern(keyword_regex())` for SQL keyword highlighting. ratatui-textarea 0.9.2 has **one** search pattern. Shipping `/` or `*` that calls `set_search_pattern` would replace keyword highlights. PR 3 must not add `/`/`n`/`N`/`*` until keywords are highlighted some other way (or the crate grows a second pattern). Call that out rather than paper over it.

### Upstream example vs rainfrog

The crate’s `examples/vim.rs` already has several pieces rainfrog dropped or never took: `J` (normal + visual), `S` only in Normal via `delete_line_by_end`, `a`/`x` gated on “before line end”, `R` overtype. Prefer copying those behaviors over inventing new ones when they match.

---

## Goals & Non-Goals

### Goals

- Counts on motions, operators, and `G`/`gg` (`3j`, `2dd`, `d3w`, `10G`, `3p`).
- Text objects `iw` / `aw` for `y`/`d`/`c` (and visual).
- Put model: linewise `p`/`P` (already have linewise `p`), character-wise `p` after cursor, `P` before.
- `Y` yanks the current line (linewise).
- `s` substitutes the character under the cursor.
- `^` first non-blank; `0` column 0. Leading `0` with an in-progress count is a digit (`10j`).
- Esc from Insert leaves the cursor on the last inserted character.
- SQL-useful motions: `%`, `{`/`}`, `J`, `>>`/`<<`, `f`/`t` family, `--` comment toggle (`gcc` / visual `gc`).
- Unit tests in `src/vim.rs` (same style as the visual-line tests). README query-editor table updated per PR.
- Stay mergeable with `upstream/main`: additive vim behavior, no crate rename, no drive-by refactors of `Editor` beyond wiring that a binding requires.

### Non-Goals

- A complete Vim. No macros (`q` is abort), no marks, no named registers, no visual-block (`Ctrl+v` is a terminal paste/verbatim chord), no `R` overtype in PR 1–2.
- Stealing rainfrog chords: `q` / `Alt+q` abort, `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, `Tab` / `Shift+Tab` focus, `Alt+Enter` / `F5` execute, `F8` format.
- In-buffer `/` search, `n`/`N`, `*` until keyword highlighting is independent of `set_search_pattern`.
- vim-surround (`cs"'`, `ysiw'`). Revisit after PR 3 if quote editing is still painful.
- Changing results-grid / menu / history Vim-like keys. This plan is **query editor only**.
- Visual-selection SQL format (`F8`). Still deferred per `docs/plans/sql-formatting-query-editor.md`.

---

## Keybinding conflicts (do not steal)

| Chord | Owner | Vim meaning we will **not** take |
| --- | --- | --- |
| `q` (Normal) | `Action::AbortQuery` in `editor.rs` | Record macro |
| `Alt+q` | Abort (config) | — |
| `Ctrl+c` (Normal) | `Action::Quit` | — |
| `Ctrl+f` | Save favorite | Page down (`Ctrl+f` already also scrolls in vim.rs when it reaches vim; editor intercepts first in Normal) |
| `Tab` (non-Insert) | Cycle focus | Insert indent |
| `Ctrl+u` (Insert) | Grouped format undo | Delete to start of line |
| `Ctrl+r` | Redo | — |

`Ctrl+w` in Insert is free and is a good PR 3 add (delete word back; textarea has `delete_word()`). Do not take it in PR 1.

---

## Proposed Design

### Where code lives

Almost everything is `src/vim.rs` (`Vim::transition`, helpers next to `select_visual_line` / `paste_from_register`). `Editor::transition_vim_state` only changes when a key is currently intercepted *before* vim (today: `Alt+Enter`, `Tab`, `Ctrl+f`/`Alt+f`, Normal `Ctrl+c`/`q`). PR 1–3 should not need new `Action` variants.

README query-editor table and the known-issues list are updated with each PR.

### Count state

Add `count: usize` on `Vim` (`0` = no count).

- Digits `1`–`9` start or append (`count = count * 10 + d`). Cap at something boring (e.g. 10_000) so a held key cannot freeze the TUI.
- Digit `0`: if `count == 0`, `CursorMove::Head`; else append.
- Apply `n = count.max(1)` to the following motion or operator, then clear.
- `G` / `gg` with a count: jump to that **1-based** line, clamped to `lines.len()`.
- `3dd`: count applies to the linewise operator (delete 3 lines). `d3d` and `d3j` must both work (count on the operator, or on the motion after operator-pending).
- Visual-line `j`/`k` with a count: move `n` lines, then snap as today.
- After a command, `count = 0`. Esc / mode change also clears it.
- Do not treat count as `pending: Input`. `pending` stays for `g` (and later `f`/`t`). A digit after `g` is `3gg`, not a new pending.

### Text objects

`i` is currently unconditional Insert. Split:

- Normal / Visual / VisualLine: `i` → Insert (unchanged).
- Operator-pending + `i` / `a`: wait for the object (`w` only in PR 1). Then apply `y`/`d`/`c` to that range and leave Operator.

`iw`: from word start to word end (no surrounding whitespace). `aw`: word plus the following space, or the preceding space if none follows (Vim’s around-word). Use existing `WordBack` / `WordEnd` / `WordForward`; do not reimplement word boundaries.

Replace the current Operator `a` stub (Forward + WordBack + `Nop`) with this. `diw` must not enter Insert.

### Put (`p` / `P`)

Keep trailing-newline detection in `paste_from_register` (linewise).

- Linewise `p`: below current line (already). Linewise `P`: above current line (`Head` + `insert_newline` + `Up`, then insert, cursor on first pasted line).
- Character-wise `p`: if not at end of line, `Forward` once, then `paste()`. At end of line, paste at End (after last char).
- Character-wise `P`: paste at cursor (current `paste()`).
- Clipboard read (arboard) stays as it is: `p`/`P` refresh yank from the clipboard, then classify linewise vs character-wise by trailing `\n`.

### `Y`, `s`, `^`, Esc

- `Y` in Normal: same path as `yy` (linewise yank, trailing newline, copy action).
- `s` in Normal: delete character under cursor (same EOL rule as `x`), enter Insert. Visual `s` can wait; `c` already covers that.
- `^`: first non-blank on the line (scan `chars().position(|c| !c.is_whitespace())`, `Jump`). Empty / all-whitespace line: stay at Head.
- Insert Esc / `Ctrl+c`: if `col > 0`, `CursorMove::Back`, then Normal.

### EOL `a` / `x`

Match the upstream example’s `is_before_line_end`: cursor column `< line.chars().count().saturating_sub(1)` (block cursor on the last character, not past it).

- `a`: `Forward` only when before line end; otherwise Insert at End.
- `x`: `delete_next_char()` when before line end or the line is empty; do not `Forward` off the line.

Optional clamp in Normal: after motions, if cursor is past last character and the line is non-empty, step back. Only if tests show `$` + `x` still feels wrong. Prefer the `a`/`x` gates first.

### PR 2 motions

**`%`.** If the character under the cursor is `()[]{}`, jump to its pair. Else find the next opener on the current line (Vim). Skip matches inside `'...'` / `"..."` / `` `...` `` with a simple toggle; do not parse SQL. Unmatched: no-op.

**`{` / `}`.** `CursorMove::ParagraphBack` / `ParagraphForward`. Blank-line separated statements.

**`J`.** Normal: join current line with next (delete newline, one space). Visual / VisualLine: join every line in the selection. Copy the crate example; do not join if already on the last line.

**`>>` / `<<`.** Operator `>` / `<` with linewise `>>` / `<<`. Insert `indent()` (`tab_len` is 2, spaces) at Head, or strip one indent width of leading spaces. Count repeats. Visual-line applies to the selected rows. Do not bind `Tab` in Normal.

**`gcc` / visual `gc`.** Toggle `-- ` comments. If every non-empty selected line already starts with optional whitespace plus `--`, strip one `--` and one following space if present. Otherwise prefix `-- ` after leading whitespace. Empty lines stay empty. Portable across Postgres / MySQL / SQLite / Oracle / DuckDB (`#` is MySQL-only; do not use it). `gc` is operator-pending + `c` for the current line (`gcc`) and for a motion (`gcj`) if that falls out of the operator machinery; visual `gc` is the important one. Do not steal `c` in Normal (change).

**`f` / `F` / `t` / `T` / `;` / `,`.** Pending find-char on the current line. `;` repeats last find; `,` reverses. Counts: `2f,` second comma. Store last find on `Vim` (`char`, inclusive, backward).

### PR 3

**`.`.** Record the last **change** (operator + motion, `dd`, `>>`, `gcc`, `s`, `x`, `p`/`P`, `J`, not pure motions). Replay with the same count unless a new count is typed. Start with an explicit `LastChange` enum, not a raw key log — a key log will replay `i` incorrectly.

**`W` / `B` / `E`.** Whitespace-separated WORDs so `schema.table` is one hop. Keep `w`/`b`/`e` punctuation-aware.

**Visual `o`.** Swap cursor and visual anchor (`visual_line_anchor` for VisualLine; `selection_start` vs cursor for Visual).

**`gv`.** Restore last visual range and mode. Save range + `Mode::Visual | VisualLine` on leave.

**Insert `Ctrl+w`.** `delete_word()`.

**`/` search.** Blocked. See keyword-search slot.

---

## PR Plan

### Foundation (already in flight)

- **Branch:** `fix/vim-visual-line`
- **Title:** `fix: visual-line selection and linewise paste in the query editor`
- **Files:** `src/vim.rs`, `src/components/editor.rs`, `README.md`
- **Done when:** `V` highlights the full row; `j`/`k` keep whole lines; `Vy`/`yy` + `p` insert below; character-wise `v` yank stays inline; existing editor tests still pass.

Later PRs assume this is merged (or stacked on it).

### PR 1 — Muscle memory

- **Title:** `fix: vim counts, word objects, and put/EOL defaults`
- **Dependencies:** visual-line
- **Files:** `src/vim.rs` (count, objects, `p`/`P`/`Y`/`s`/`^`, EOL `a`/`x`, Esc-back), `README.md`
- **Tests (all in `vim::tests`):**
  - `3j` from line 0 on a 5-line buffer lands on line 3; `10j` clamps
  - `2dd` deletes two lines and yanks linewise
  - `10G` / `3gg` jump to that line; `0G` / huge count clamp
  - `0` with no count → column 0; `10` then `j` moves 10 (digit `0` in the count)
  - `diw` / `ciw` / `daw` on `select foo from` (cursor in `foo`)
  - `ciw` does **not** leave Insert after only `c` `i`
  - `a` on last character stays on the line
  - `x` on last character deletes that character, not a newline
  - character-wise `p` / `P` around a mid-line cursor
  - linewise `P` inserts above
  - `Y` yank text equals `yy`
  - `s` deletes one char and enters Insert
  - `^` on `  select` lands on `s`
  - Insert `x` then Esc: cursor on `x`, not after it
- **Mergeable:** no new actions; no search; no `gcc`.

### PR 2 — SQL editor motions

- **Title:** `feat: vim %, paragraphs, join, indent, comments, find-char`
- **Dependencies:** PR 1 (counts apply to `>>`, `2f`, `gcc`)
- **Files:** `src/vim.rs`, `README.md`
- **Tests:**
  - `%` on `(` in `count(id)` jumps to `)`; unmatched no-op
  - `%` does not match a paren inside `'a(b)'`
  - `}` from a CTE blank-line block lands on the next paragraph
  - `J` joins two SQL lines with one space; visual `J` joins a 3-line selection
  - `>>` / `<<` on an indented and an unindented line; `2>>`
  - `gcc` comments `select 1`; second `gcc` restores; does not comment a blank line
  - visual-line `gc` on two lines
  - `f,` / `;` / `,` on `a, b, c`
- **Mergeable:** still no `/` search; `c` in Normal remains change.

### PR 3 — Repeat and extras

- **Title:** `feat: vim dot-repeat, WORD motions, gv`
- **Dependencies:** PR 2 (`.` should replay `gcc` / `>>`)
- **Files:** `src/vim.rs`, `README.md`
- **Tests:** `dd` then `.`; `2.` ; `W` over `schema.table`; visual `o` swaps ends; `gv` after `Vjy`; Insert `Ctrl+w`.
- **Out of this PR:** `/` `n` `N` `*`. Document the keyword-search blocker in the PR body.

---

## Testing Plan

- Prefer `vim::tests` helpers already on the visual-line branch (`apply(vim, textarea, c)`, `paste_from_register`).
- Do not drive `p` through the arboard clipboard in unit tests; set `yank_text` and call the paste helper (same as visual-line).
- Editor render tests only when a change is visual (highlight). PR 1–3 are behavior.
- After each PR: `cargo fmt --all --check`, `cargo clippy --all-targets --all-features --workspace -- -D warnings`, `cargo test --workspace --all-features`.
- Manual: open the query editor, exercise the PR’s keys on a short CTE (parens, commas, indented lines, `--` comments). No browser; this is a TUI.

---

## Open Questions

- **Normal-mode cursor past EOL.** `$` currently sits *after* the last character (`CursorMove::End`). Gating `a`/`x` may be enough; a full clamp is extra and can fight Insert. Decide in PR 1 with the EOL tests, not up front.
- **`gc` as a first-class operator** vs **only `gcc` + visual `gc`.** Full `gcj` is nicer if Operator can take a second letter without breaking `cc`. If that fight is messy, ship `gcc` + visual `gc` only.
- **Comment style.** `-- ` is the plan. If MySQL-only `#` matters later, make it driver-aware; do not do that in PR 2.
- **`.` recording granularity.** Insert-mode sessions (`i…Esc`) as one change is real Vim and a bigger project (textarea history is per key). PR 3 can start with Normal-mode changes only and leave insert-repeat for later.
- **`/` search.** Requires splitting keyword highlighting off `set_search_pattern`. Track as its own plan if we still want it after PR 3.

---

This section is the implementation quality bar for **PR 1 only**. PR 2 and PR 3 stay out of this change. Work continues on `fix/vim-visual-line` (nothing has been pushed remote).

### Assumptions (open questions)

- **No Normal-mode cursor clamp in PR 1.** Gate `a`/`x` (and character-wise `p`) with `is_before_line_end` / End. `$` may still sit after the last character.
- **`gc` is PR 2.** Prefer `gcc` + visual `gc` if a full `gc` operator fights `cc`.
- **Comment style is `-- `** in PR 2. Not driver-aware; no MySQL `#`.
- **`.` is Normal-mode changes only** when PR 3 lands. Insert-session repeat is later.
- **`/` / `n` / `N` / `*` stay blocked** while keyword highlighting owns `set_search_pattern`.
- **Visual `i` stays Insert.** `iw`/`aw` are operator-pending only in PR 1 (`diw`/`ciw`/`daw`/`yiw`).
- **Word boundaries** copy ratatui-textarea’s crate-private `CharKind` (Space / Punct / Other, `_` is Other) inside `vim.rs`.
- **Count cap is 10_000.** `0` is `Head` when `count == 0`, otherwise a digit. `G`/`gg` with a count jump to that 1-based line, clamped to the buffer. `G` with no count stays Bottom; `0` then `G` is Head then Bottom.
- **`d3j` stays characterwise** (repeat `j`). `2dd` / `d2d` are linewise n lines.
- **Do not steal** `q`, `Ctrl+c` (Normal), `Ctrl+f` / `Alt+f`, `Tab`, Insert `Ctrl+u`.

### Implementation order

1. Count state on `Vim`, digit arms, `take_count`, counted motions, `G`/`gg` line jump, counted `yy`/`dd`/`cc`.
2. Operator-pending `i`/`a` + `w` text objects (`diw`/`ciw`/`daw`); `i` in Operator must not enter Insert.
3. `Put { After, Before }` in `paste_from_register`; character-wise `p` after cursor; linewise `P` above; `Y`=`yy`; `s`; `^`; Insert Esc/`Ctrl+c` Back; EOL `a`/`x`.
4. `vim::tests` for the PR 1 list; README query-editor table.
5. Verification commands below.

### Quality bar

**Backend / API (Rust crate)**
- New behavior has unit tests in `src/vim.rs` (`vim::tests`), same helpers as visual-line (`apply`, set `yank_text`, call `paste_from_register`). Do not drive `p` through arboard in unit tests.
- Cover the PR 1 test list: counts (`3j`, `10j`, `2dd`, `10G`/`3gg`/`0G`, digit `0` in a count), `diw`/`ciw`/`daw`, `ci` stays Operator, EOL `a`/`x`, character-wise `p`/`P`, linewise `P`, `Y`=`yy`, `s`, `^`, Insert then Esc.
- Existing suite: `cargo test --workspace --all-features` (CONTRIBUTING.md / CI). Visual-line tests keep passing; `paste_from_register` grows a `Put` argument.

**Frontend / client**
- Does not apply. rainfrog is a terminal app. PR 1 is vim behavior; no editor render change (visual-line highlight already landed).

**End-to-end**
- Skip. No e2e harness. Manual TUI check is optional (`make dev`): counts, `ciw`, `p`/`P`, `a`/`x` on the last character, Esc from Insert.

**Style**
- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- Match surrounding 2-space indent (`.rustfmt.toml`). Do not silence clippy.

**Regressions**
- Most likely to break: visual-line `p` (linewise still trailing `\n`); character-wise yank staying inline; `i` entering Insert from Normal/Visual; Operator `a` stub (`d`+`a` must wait for `w`, not WordBack); `0` as Head vs count digit; `q` abort / `Ctrl+c` quit / `Ctrl+f` favorites / `Tab` focus still intercepted in `editor.rs` before vim; keyword `set_search_pattern` untouched.
- Baseline: CONTRIBUTING commands before the PR 1 edit; pre-existing failures are noted and not treated as new. Unrelated stash `wip: mac option-digit remap` stays popped only if the user asks.

### Verification

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features --workspace -- -D warnings
cargo test --workspace --all-features
```
