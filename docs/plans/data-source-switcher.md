# Multi data-source switcher

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.6 via #47–#49 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-22 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#18](https://github.com/drydevelopment/rainfrog/issues/18) |
| **Crate** | `rainfrog` 0.4.7-dry.5 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.6](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.6). |

---

## Decisions (locked 2026-12-22)

| Topic | Decision |
| --- | --- |
| Live count | **One** live `Database` for the process. Switching **replaces** the current connection. Not DataGrip’s many simultaneous sources. |
| Where the list lives | Named `[db]` profiles appear **in the Schema pane above schemas** (DataGrip Database tool window). Not a second pane. Not an F2-style popup. Schema catalog stays the current source only. |
| Session on switch | **New session:** reload Schema; drop result tabs and Output; **keep** Query text (and scratch consoles if [#16](https://github.com/drydevelopment/rainfrog/issues/16) is on the base). History and Favorites stay (they are not connection-scoped today). |
| Same name | Enter/click on the **current** profile is a no-op (do not wipe). |
| Failed connect | Keep the old `Database` until the new `init` succeeds. Overlay the error. Do not leave the process disconnected. |
| Busy query | Refuse switch while `query_task_running`. Overlay `A query is running. Abort it first.` Do **not** auto-abort (`q` / `Alt+q` stay abort). |
| Passwords | Reuse the keychain (`src/keyring.rs`) by profile name + username. If missing, a TUI password overlay (hidden input) — **not** stdin (`rpassword` is startup-only). Optional save to keychain, same Y/n idea as startup. `--reenter-password` stays CLI-only. |
| What is listed | `[db]` keys from the loaded config, sorted. CLI / `DATABASE_URL` sessions that are not a named profile still show the footer `connection_label`; they do not add an extra row. Zero `[db]` entries: hide the Connections band (today’s Schema). |
| Jump from Editor | **F4** focuses Schema on the Connections list (`Action::FocusConnections`). Off the 50-column empty-editor hint (`F5` / `F9` / `F8` must remain). F2 consoles, F3 go-to-object, F5–F9, F10 explain stay. |
| Keys we do not steal | `q` / `Alt+q` abort, Normal `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, `Tab` / `Shift+Tab` focus, F5 / `Ctrl+Enter` execute, F8 format, Insert `Ctrl+u` grouped format undo. In-buffer `/` `n` `N` `*` stays blocked. Menu `y` copy, `R` reload, `hjkl`, `g`/`G` stay. Menu `/` stays **table** filter, not a connection filter. |
| rf vs brew | **Out of this epic.** One `[db]` list in `rainfrog_config.toml` is the product. The `rf` wrapper’s keychain URLs vs Homebrew PATH is install, not a second in-app list. |
| Persistence | Named profiles stay in config. The live connection dies with the process. No “last source” file. |

Product owner: Doug Yoder. When DataGrip, Neovim, and upstream disagree, DataGrip-in-the-TUI wins. Sacred keys and Title Case chrome stay locked (do not re-open them). Profile **names** display as the user typed them (`wastebits-local`), not Title Case.

---

## Overview

Startup can pick a `[db]` profile (`prompt_for_database_selection` in `src/cli.rs`) or a CLI URL. After `App::run` calls `Database::init`, that connection is **fixed** until the process exits. README already says switching without restart is a future plan.

This epic is DataGrip’s **data-source list** in the TUI, with one live connection:

1. **See named profiles** in Schema, above the current catalog.
2. **Enter / click** a different name: reconnect, reload Schema, drop Results + Output, keep Query.
3. **F4** jumps to that list from any pane.

Do not start multiple live pools, a connections-only pane, or rewriting `~/.config/rainfrog/`.

---

## Background

### One `Box<dyn Database>` for the process

`App::run` (`src/app.rs`) builds a driver from `Cli.driver`, calls `database.init(args)`, stores `connection_label` (profile name or `init`’s default title), and never swaps that box. Completion (`CompletionCoordinator`) and Schema (`LoadMenu`) are tied to it.

`resolve_driver` in `src/main.rs` is the only place that turns a `[db]` name into a URL + password (`get_password` → structured `connection_string`). That path uses **stdin** (`println` / `rpassword`). It cannot run after the TUI owns the terminal.

### Schema pane is the catalog, not a data-source tree

`Menu` (`src/components/menu.rs`) is `MenuFocus::{Schema, Tables}` plus `table_map`. `h`/`l` move between schema list and objects when there is more than one schema. There is no connection row. `R` reloads the current catalog (`LoadMenu`).

### Config already has the list

`Config.db: HashMap<String, DatabaseConnection>` (`src/config.rs`). Keys are the profile names. `default = true` picks the startup profile when no CLI URL is set. Passwords are **not** in the file.

Startup stdin picker (`[0] name`) goes away from daily use once in-app switch exists; keep it for pre-TUI when there is no default and no CLI URL.

### DataGrip (what we take)

| Situation | DataGrip | This epic |
| --- | --- | --- |
| Several sources | Many connected | **One** live; others are names only |
| Switch | Click another source in Database | Enter/click another `[db]` name in Schema |
| Query consoles | Stay | Keep Query / consoles |
| Result tabs | Usually stay on the old source | **Drop** (one Results pane, one connection) |
| Failed connect | Old source remains | Same |

We do **not** take simultaneous connections or browsing another source’s tree without connecting.

### Scratch consoles (#16)

[#16](https://github.com/drydevelopment/rainfrog/issues/16) is a **second connection** non-goal. If that stack is on the base, switch keeps every console’s text. If not, keep the single Query buffer. Results/Output still drop.

---

## Goals / Non-goals

**Goals**

- Switch `[db]` profile without restarting rainfrog.
- Connections list in Schema above schemas; current name marked.
- Reconnect replaces `Database`; Schema reloads; result tabs and Output clear; Query stays.
- Keychain hit is silent; miss opens a TUI password overlay.
- F4 focuses Connections. Help / README replace the “future plans” sentence.
- Footer `connection_label` and terminal title follow the live profile.

**Non-goals**

- Two live connections, per-source result tabs, or per-source History.
- Replacing `~/.config/rainfrog/` or `RAINFROG_CONFIG`.
- Packaging / Homebrew / `rf` wrapper.
- In-app create/edit/delete of `[db]` rows (still `rainfrog edit` / the TOML).
- Connection filter (`/` stays tables). Nested DBMS/schema folders beyond today’s schema list.
- Auto-abort of a running query on switch.
- `--reenter-password` inside the TUI.

---

## Design

### Model

Keep `database: Box<dyn Database>` in `App::run`. Add `Action::SwitchConnection(String)` (profile name). App:

1. If `query_task_running` → overlay, return.
2. If name is the current `connection_name` → no-op.
3. Resolve profile from `config.db` (error overlay if missing).
4. Password: keychain, else password popup then continue.
5. Build a **new** driver + `Cli` (extract a helper from `resolve_driver` so App and `main` share it). `init`. On `Err`, drop the new driver, overlay, keep the old box.
6. On `Ok`: replace `database`, `state.driver`, `state.connection_label`, TUI title; `completion.cancel_all()`; `set_builtin_functions`; clear result tabs + Output (`ClearExecutionLog` + a new `Data` reset that drops `tabs`); `LoadMenu`; stay on Schema, `MenuFocus::Connections`, current name selected.

Do not send `QueryToEditor`. Do not clear History / Favorites / editor lines.

Extract `fn connection_cli(config, name, password) -> Result<(Driver, Cli)>` from `src/main.rs` (or `cli.rs`) so the stdin picker is not copied.

### Schema chrome

`MenuFocus::Connections | Schema | Tables`.

When `config.db` is non-empty, draw a **Connections** block above today’s schema/table layout (Title Case title, green border when that list is focused). Rows are sorted keys. Current profile: reversed green (same selected style as tables). Other names dim.

`h` / `l` (and arrows):

| From | `h` / Left | `l` / Right |
| --- | --- | --- |
| Tables | Schema if more than one schema, else Connections | (stay) |
| Schema | Connections | Tables |
| Connections | (stay) | Schema if more than one schema, else Tables |

`g`/`G` jump in the focused list. `y` copies the focused **profile name** when Connections is focused. `R` still `LoadMenu` (current catalog), not reconnect.

Enter / mouse-up on a non-current name → `SwitchConnection`. Click current name → focus Connections (no wipe).

Zero `[db]`: do not draw the band; `change_focus` stays today’s two-level rule.

`/` while Connections is focused: do **not** start table search (printable keys ignored except existing shortcuts). Table `/` still works from Schema/Tables.

F3 `select_object` stays catalog-only; it must not land in Connections.

### F4

Bindable `Action::FocusConnections` in every pane keymap (same pattern as `FocusMenu` / Alt+1), default `"<F4>"`. Help label **Connections**. Sets `Focus::Menu` and `MenuFocus::Connections`. If there are no `[db]` entries, overlay `No named connections in config.` and stay put.

Empty-editor hint unchanged (no F4). Compact Schema footer: add `F4` only if it fits; Help/README always list it.

### Password overlay

New `PopUp` (`src/popups/password.rs`), Title Case title `Password`, hidden field. Enter submits; Esc cancels (stay on old connection). After a non-empty password, a small save confirm (Y/n, default Y) matching startup copy, then `SwitchConnection` continues. Do not log the secret. Do not use `rpassword` after `tui.enter()`.

### Driver change

Postgres → MySql (etc.) is allowed. Keywords, completion builtins, and preview SQL follow the new `state.driver`. Formatter dialect already keys off driver.

---

## PR slices

Three stacked PRs off `origin/main` (independent of the #13 / #14 / #15 / #16 / #17 stacks):

### PR 1 — Connections list + switch (keychain hit)

- **Title:** `feat: switch named database connections without restarting`
- **Branch:** `feat/connection-switch` from `origin/main`
- **Dependencies:** none
- **Files:** `src/components/menu.rs`, `src/action.rs`, `src/app.rs`, `src/cli.rs` / `src/main.rs` (shared resolve helper), `src/components/data.rs` (clear tabs), `CHANGELOG.md`
- **Behavior:** Connections band when `[db]` is non-empty. Enter/click a different name reconnects (keychain password only). Wipe Results + Output; keep Query; `LoadMenu`. Same name no-op. Failed `init` keeps the old connection. No `[db]` → today’s Schema.
- **Tests:** Menu emits `SwitchConnection`; `h` from Schema reaches Connections; current name marked; zero `[db]` hides the band. App helper: busy query does not swap (can land in PR 2 if easier); tab count → 0 and Output cleared on a successful fake swap if injectable; editor lines unchanged. No live DB required for menu bookkeeping. Keychain-hit reconstruct of `Cli` from a structured `[db]` row (password stub).
- **Out of this PR:** password overlay, F4, Help/README beyond a CHANGELOG **Added**.

### PR 2 — Password overlay + busy refuse + F4

- **Title:** `feat: prompt for connection passwords in the TUI`
- **Branch:** `feat/connection-password` from `feat/connection-switch`
- **Dependencies:** PR 1
- **Files:** `src/popups/password.rs`, `src/popups/mod.rs`, `src/app.rs`, `.config/rainfrog_config.toml`, `src/config.rs` tests, `CHANGELOG.md`
- **Behavior:** Keychain miss → Password popup, then optional save. Esc cancels. Running query → overlay, no swap. F4 focuses Connections (or the no-profiles overlay). Completion catalog resets on successful switch (`cancel_all` + builtins + menu load).
- **Tests:** Overlay copy for busy and missing profile. F4 default bind. Empty-editor hint still has no F4. Password popup Esc does not call `init`.
- **Out of this PR:** Help/README polish.

### PR 3 — Help / README

- **Title:** `docs: document in-app connection switching`
- **Branch:** `feat/connection-docs` from `feat/connection-password`
- **Dependencies:** PR 2
- **Files:** `src/popups/help.rs`, `README.md` (replace “future plans for database connections…”), Schema footer if `F4` / `h` fit, tests in `help.rs`
- **Behavior:** Help Schema lists Connections, `h`/`l`, Enter switch. Editor Help mentions F4. README `[db]` section: switch without restart, keychain, Query kept / Results dropped.
- **Tests:** `help_uses_human_labels_*` / Schema sibling contains `Connections`, `F4`, and not `SwitchConnection`. Empty-editor hint still no F4.
- **Out of this PR:** `rf` docs, Homebrew.

---

## Testing Plan

- Unit tests next to `menu.rs`, `app.rs`, and the resolve helper. **No live DB** for list chrome, no-op same-name, busy refuse, or `Cli` reconstruction.
- Cover: Connections band hidden when `db` is empty; sorted names; Enter on other name emits `SwitchConnection`; Enter on current does not; `h`/`l` three-level; Query lines survive a successful swap helper; tabs/Output cleared; failed init leaves the old driver label.
- After each PR: `make ci`.
- Manual (`make dev` + a second `[db]` profile): F4, Enter on another name, Schema reloads, Query SQL still there, Results empty; running F5 then Enter on another name stays put; missing keychain password overlay then connect.

No browser e2e. TestBackend for the Connections rows.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres).

### Backend / API

Does not apply. Switch reuses `Database::init` and existing `[db]` / keyring. No new network protocol.

### Frontend / client

- Connections list and `h`/`l` / Enter are unit-tested (no live DB).
- Existing `cargo test --workspace --all-features` must pass (Schema search, F3 `select_object`, result tabs, Vim).

### End-to-end

Skip automated e2e. Manual smoke: two `[db]` profiles, F4, switch, `q` / Tab / F5 / F8.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent. Do not silence clippy.
- Match Menu draw / `MenuFocus` / Query-tab selected style.

### Regressions

| Behavior | Guard |
| --- | --- |
| Single-schema `h`/`l` | Three-level table; with zero `[db]`, today’s two-level tests still pass. |
| Menu `/` | Still table filter; ignored from Connections. |
| F3 go-to-object | Still selects catalog items, not profile names. |
| Result tabs / Output | Cleared only on **successful** switch. |
| Query / consoles | Untouched by switch. History `I` still `QueryToEditor`. |
| Sacred keys / F2 / F3 / F5–F9 | F4 is the only new default F-key. Empty hint still F5 / F9 / F8. |
| Startup stdin picker | Unchanged when no TUI yet. |

Baseline: `make ci` on the branch before calling a PR done. `main` at `0.4.7-dry.5` is expected green (later `origin/main` if #13–#17 have landed).

---

## Implementation order

1. **PR 1 — List + switch (keychain).** `MenuFocus::Connections`, shared `Cli` helper, App swap, wipe Results/Output, CHANGELOG **Added**.
2. **PR 2 — Password overlay, busy refuse, F4.**
3. **PR 3 — Help / README.** Footer only if F4 fits.

Do not commit, push, or open GitHub PRs until asked. Do not `gh issue create` for slices unless asked.

---

## Assumptions

- One live connection is enough for daily Wastebits profile hopping (`wastebits-local` ↔ `wastebits-dyoder-qa`). Multiple live sources can be a later child of #18.
- Dropping result tabs on switch matches “one Results pane, one connection.” Keeping Query avoids losing unsaved SQL.
- F4 is free in `.config/rainfrog_config.toml` (confirmed: no `<F4>`). F2/F3/F10 stay taken or reserved.
- Extracting `resolve_driver`’s named-profile arm is mechanical; the stdin picker remains for process start.

---

## Open questions

Leftovers only. Do not re-open one-live-connection, Schema-tree list, wipe Results/keep Query, sacred keys, or Title Case chrome.

- In-app add/edit `[db]` rows (still `rainfrog edit`).
- Remember last profile across process restarts.
- Per-connection History / result tabs (needs multiple live sources or a stash).
- `rf` wrapping named profiles vs URLs.

---

## Changelog / release notes (when it ships)

Under `[Unreleased]`. Do not invent a cut number.

- PR 1 **Added:** Switch named `[db]` connections from Schema without restarting (Results and Output reset; Query stays).
- PR 2 **Added:** TUI password prompt when the keychain misses; F4 focuses Connections.
- PR 3 folds README / Help; skip an extra Added unless PR 1/2 wording is incomplete.
