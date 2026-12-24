# Connections and profiles

| Field | Value |
| --- | --- |
| **Status** | Implemented in v0.4.7-dry.7 via #56–#58 |
| **Author** | Doug Yoder (`drydevelopment`) |
| **Date** | 2026-12-22 |
| **Audience** | Maintainers of the `drydevelopment/rainfrog` fork |
| **Epic** | [#21](https://github.com/drydevelopment/rainfrog/issues/21) |
| **Crate** | `rainfrog` 0.4.7-dry.6 (Rust 2024 edition, `rust-version = "1.89"`) |
| **License** | MIT (original copyright retained; crate/binary name unchanged) |
| **Upstream** | `achristmascarl/rainfrog` no longer accepts external PRs. This work lives on the fork and must stay mergeable with `upstream/main`. |
| **Release** | Shipped in [v0.4.7-dry.7](https://github.com/drydevelopment/rainfrog/releases/tag/v0.4.7-dry.7). |

---

## Decisions (locked 2026-12-22)

| Topic | Decision |
| --- | --- |
| vs [#18](https://github.com/drydevelopment/rainfrog/issues/18) | **This epic does not switch connections.** [#18](https://github.com/drydevelopment/rainfrog/issues/18) owns the Schema Connections band, F4, Enter/click reconnect, and the TUI password overlay. This epic is **profile files, binary identity, and DataGrip Properties** (add / edit / test / delete) on that list. |
| Config dir | `RAINFROG_CONFIG` still wins. If unset, **prefer `~/.config/rainfrog` when `rainfrog_config.toml` already exists there**, else the `directories` crate path (`~/Library/Application Support/dev.rainfrog.rainfrog` on macOS). Do **not** copy or migrate files between the two. Do **not** change Linux XDG or Windows defaults except for that same “toml already exists under `~/.config/rainfrog`” probe. |
| Existing profiles | Never rewrite `[keybindings]`, `[formatter]`, `[theme]`, or comments. TUI add/edit/delete mutates **only** `[db]` keys via `toml_edit`. JSON / YAML / INI configs stay `rainfrog edit` only (overlay if the user tries TUI write). |
| TUI form | Title Case popup `Connection`. Structured fields only: name, driver, host, port, database, username, default. **No password field** (keychain + [#18](https://github.com/drydevelopment/rainfrog/issues/18) overlay). Raw `connection_string` rows and SQLite / DuckDB stay `rainfrog edit`. |
| List keys (Connections focused) | **Enter / click** still switch ([#18](https://github.com/drydevelopment/rainfrog/issues/18)). **`n`** new, **`e`** edit focused, **`t`** test focused. Delete is **not** a list key (Menu `d` is DDL from [#17](https://github.com/drydevelopment/rainfrog/issues/17); Data `x` closes result tabs). |
| Test | Throwaway `Database::init` on a **new** driver; drop it. Overlay `Connected to {name}.` or the error. Does **not** replace the live `Database`, Results, Output, or Query. May run while a query is in flight (unlike switch). Keychain miss uses the existing Password overlay, then tests; Esc cancels the test. |
| Empty `[db]` | Band stays hidden ([#18](https://github.com/drydevelopment/rainfrog/issues/18)). **F4 with zero profiles opens New Connection** (not only `No named connections in config.`). After a successful save, the band appears. |
| Default flag | Saving `default = true` clears `default` on every other `[db]` row in the file (one default). |
| Rename | Unique name among `[db]` keys (scratch-console sanitization: letters, digits, `_`, `-`). If the keychain has a secret under the old name + username, save it under the new name + username. Do not delete the old keychain entry. |
| Binary identity | `rainfrog --version` (already prints config / data / favorites / export dirs) also prints **`current_exe`**. If that path is Homebrew (`/opt/homebrew/…`, `Cellar/rainfrog`, `/usr/local/Homebrew/…`), add one sentence: Homebrew is **upstream**; this fork is `cargo install --git --tag` or a local build. Do **not** vendor Doug’s zsh `rf` wrapper. |
| Keys we do not steal | `q` / `Alt+q` abort, Normal `Ctrl+c` quit, `Ctrl+f` / `Alt+f` favorites, `Tab` / `Shift+Tab` focus, F5 / `Ctrl+Enter` execute, F8 format, Insert `Ctrl+u` grouped format undo. In-buffer `/` `n` `N` `*` stays blocked on `main` until [#19](https://github.com/drydevelopment/rainfrog/issues/19) (wrap-safe overlay on that stack). Do not steal Data `P` `y` `Y` `o` `r` `[` `]` `x`, Menu `y` `R` `hjkl` `g`/`G` `/` `d`, F2 consoles, F3 go-to-object, F4 connections, F6 external, F7 bypass, F9 buffer, F10 explain, F11 hide Schema, Normal `:`. |
| Footer / empty hint | Compact footer and the 50-column empty-editor hint **do not** grow `n` / `e` / `t`. `F5` / `F9` / `F8` stay. Help and README list them. |
| Persistence | `[db]` rows live in the resolved TOML. The live connection still dies with the process ([#18](https://github.com/drydevelopment/rainfrog/issues/18): no “last source” file). |
| Packaging | **Out.** No Homebrew formula, no crates.io package, no in-repo `rf` script. |

Product owner: Doug Yoder. When DataGrip, Neovim, and upstream disagree, DataGrip-in-the-TUI wins. Sacred keys and Title Case chrome stay locked (do not re-open them). Profile **names** display as the user typed them (`wastebits-local`), not Title Case.

---

## Overview

Startup already picks a `[db]` profile (`prompt_for_database_selection` in `src/cli.rs`). [#18](https://github.com/drydevelopment/rainfrog/issues/18) will switch that profile without restart. Daily use is still uncalm in three other ways:

1. **Two config homes on macOS.** `RAINFROG_CONFIG` → `~/.config/rainfrog`. Unset, `directories` → `~/Library/Application Support/dev.rainfrog.rainfrog`. Homebrew `rainfrog` and a local `target/debug/rainfrog` (`rf`) can load different `[db]` lists.
2. **`rainfrog` vs `rf`.** `brew install rainfrog` is upstream 0.4.7. This fork is `0.4.7-dry.N`. `--version` does not print which binary ran.
3. **No DataGrip Properties.** Named profiles are TOML plus `rainfrog edit`. There is no in-TUI add / edit / test.

This epic is those three, without a Homebrew formula and without a second in-app connection list:

1. **One resolved config dir**, with `~/.config/rainfrog` preferred when that file already exists.
2. **`--version` tells the truth** (path + Homebrew vs fork).
3. **Connection form** on the [#18](https://github.com/drydevelopment/rainfrog/issues/18) list: `n` / `e` / `t`, structured `[db]` only.

Do not start simultaneous live sources, a connections-only pane, or rewriting the whole config file.

---

## Background

### Config dir is env, then Application Support

`CONFIG_FOLDER` (`src/utils.rs`) is `RAINFROG_CONFIG`. `get_config_dir` otherwise uses `ProjectDirs::from("dev", "rainfrog", "rainfrog")` → macOS `~/Library/Application Support/dev.rainfrog.rainfrog`. Favorites and logs follow `data_local_dir` (same project path). `rainfrog --version` already prints the four resolved directories (`utils::version`); it does **not** print `std::env::current_exe()`.

`Config::new` loads the first existing candidate under that dir (`rainfrog_config.json5` / `.json` / `.yaml` / `.toml` / `.ini`). `rainfrog edit` (`CliCommand::Edit` in `src/main.rs`) opens `existing_config_path()` or writes the embedded `.config/rainfrog_config.toml` to `preferred_config_path()`. `tests/config_edit.rs` covers create + preserve edits.

`DatabaseConnection` is **Deserialize only**. There is no writer for `[db]`. A naive `toml::to_string` of `Config` would drop comments and reorder keybindings.

### Named profiles are the product list

`Config.db: HashMap<String, DatabaseConnection>` (`src/config.rs`). Structured rows: `host`, `port`, `database`, `username`, `driver`, optional `default`, optional MySQL `enable_cleartext_plugin`. Raw rows: `connection_string`. Passwords are not in the file (`src/keyring.rs`, service `rainfrog`, account `{name}` + username).

[#18](https://github.com/drydevelopment/rainfrog/issues/18) (PRs [#47](https://github.com/drydevelopment/rainfrog/pull/47)–[#49](https://github.com/drydevelopment/rainfrog/pull/49), not on `origin/main` yet) puts those keys in Schema above schemas, F4 jumps there, Enter reconnects. Its non-goals include replacing `~/.config/rainfrog/`, packaging / `rf`, and **in-app create/edit/delete** (still `rainfrog edit`). This epic takes that last leftover.

### Homebrew is a different binary

README still documents `brew install rainfrog` and `cargo install rainfrog` (upstream crates.io). [docs/fork-releases.md](../fork-releases.md) already says: install this fork from the GitHub tag or a local build (`rf` wrapper), not Homebrew. Doug’s `rf` is a **zsh function** (`~/.zsh/functions/harlequin.zsh`), not this repo: it prefers `~/Sites/rainfrog/target/{release,debug}/rainfrog`, then `~/.local/bin/rainfrog`, then PATH. Isolated `cargo install --git --tag` is skipped while those exist.

### DataGrip (what we take)

| Situation | DataGrip | This epic |
| --- | --- | --- |
| Settings dir | One IDE config home | One resolved dir; prefer existing `~/.config/rainfrog` |
| Properties | Form on the data source | Title Case `Connection` popup; structured `[db]` only |
| Test Connection | Probe without switching | Throwaway `init`; live session unchanged |
| Add data source | New → Postgres | `n` / F4-when-empty → same form |
| Which IDE | About | `--version` prints `current_exe` (+ Homebrew sentence) |

We do **not** take DataGrip’s many simultaneous sources (that is still [#18](https://github.com/drydevelopment/rainfrog/issues/18) non-goal), a JDBC URL field in the TUI (password leak), or shipping a Homebrew tap.

---

## Goals / Non-goals

**Goals**

- Same `[db]` file for Homebrew and a local build when `~/.config/rainfrog/rainfrog_config.toml` already exists, even if `RAINFROG_CONFIG` is unset.
- `rainfrog --version` prints the binary path; Homebrew path gets an upstream-vs-fork sentence.
- Add / edit / test structured profiles from Schema Connections without `rainfrog edit`.
- `rainfrog edit` remains the escape hatch (raw URLs, SQLite / DuckDB, keybindings, formatter, theme).
- Help / README: config search order, fork vs brew, `n` / `e` / `t`.

**Non-goals**

- Homebrew formula, crates.io package, in-repo `rf` wrapper, or changing the crate/binary name.
- Switching connections, F4 jump, password overlay, one-live-`Database` (all [#18](https://github.com/drydevelopment/rainfrog/issues/18)).
- Replacing `RAINFROG_CONFIG`, migrating Application Support → XDG, or touching favorites / logs / export dirs.
- TUI editor for raw `connection_string`, SQLite, DuckDB, or `enable_cleartext_plugin`.
- Remember last profile across process restarts.
- Per-connection History / result tabs.
- Auto-abort of a running query (test does not need it; switch still refuses).

---

## Design

### Config dir (PR 1)

Extract a pure helper from `get_config_dir` (lazy_static makes the env hard to test in-process):

```text
fn resolve_config_dir(
  rainfrog_config: Option<PathBuf>,
  xdg_toml_exists: bool,           // $HOME/.config/rainfrog/rainfrog_config.toml
  xdg_dir: PathBuf,                // $HOME/.config/rainfrog
  directories_fallback: PathBuf,   // ProjectDirs::config_local_dir
) -> PathBuf
```

Order: env dir → `xdg_dir` if the toml exists → fallback. `get_config_dir` calls this. Do not probe Application Support for a toml and prefer it over XDG; the daily-driver file is `~/.config/rainfrog`.

`utils::version`: after the existing directory lines, print:

```text
Binary: {current_exe}
```

If `current_exe` looks like Homebrew, one more line:

```text
Homebrew rainfrog is upstream. This fork: cargo install --git --tag, or a local build.
```

Heuristic (path as string): `Cellar/rainfrog`, `/opt/homebrew/bin/rainfrog`, `/usr/local/Homebrew/`, `/home/linuxbrew/`. Do not sniff `CARGO_PKG_VERSION` for `-dry.` (a fork binary can live anywhere). Missing `current_exe` omits the Binary line (do not panic).

Unit tests: env wins even when XDG toml exists; XDG wins over Application Support when the toml exists; fallback when neither env nor XDG toml; Homebrew sentence present / absent from fixture paths. No live FS required if the helper takes booleans / paths.

### Connection form (PR 2)

Depends on `MenuFocus::Connections` from [#18](https://github.com/drydevelopment/rainfrog/issues/18).

New `src/popups/connection.rs`, `PopUpKind::List` (field list, same family as Parameters). Title ` Connection `. Fields in order: Name, Driver, Host, Port, Database, Username, Default (`Y`/`n`, default `n` on New; current value on Edit).

- Tab / Shift+Tab / Up / Down move fields. Printable keys, Backspace, paste edit the focused field (`j`/`k` type, like Parameters — not list nav).
- Driver: cycle Postgres / MySql / Oracle (`h`/`l` or Left/Right on that row only). Hidden Oracle when the feature is off.
- Enter saves. Esc cancels (no file write).
- `t` from the form runs Test with the **on-screen** values (not yet saved).
- `D` (shift) on Edit only: danger confirm `Delete {name}?` then remove the `[db]` key. Current live profile: overlay `Switch away before deleting this connection.` (do not drop the live `Database`).

`Action::NewConnection`, `EditConnection`, `TestConnection`. Not bindable in the default TOML (Menu Connections handles `n` / `e` / `t` like Menu `d` DDL — hardcoded in `menu.rs` when `MenuFocus::Connections`). Palette ([#20](https://github.com/drydevelopment/rainfrog/issues/20)) can list them once those `Action`s exist; this epic does not bind `:`.

Validation on save: name non-empty and unique (rename may keep the same name); host / database / username non-empty; port parse as `u32`. Overlay the first error; stay in the popup.

Write path: `existing_config_path()` must end in `rainfrog_config.toml`. Use `toml_edit::DocumentMut`: ensure `[db]`, set `db[name]` as an inline table matching today’s README shape (`host`, `driver`, `port`, `database`, `username`, optional `default = true`). Remove the old key on rename. Clear `default` on siblings when this row is default. `fs::write` the document. Then update in-memory `config.db` (and the Connections list) **without** restarting. Do not call `Config::new` in a way that drops merged keybinding defaults.

Failed write: overlay, keep the popup’s fields, do not change `config.db`.

Keychain on save: do not prompt. Test / later switch use [#18](https://github.com/drydevelopment/rainfrog/issues/18).

### Test (PR 2)

`App` builds a **second** driver via the shared `connection_cli` helper from [#18](https://github.com/drydevelopment/rainfrog/issues/18), `init`s it, drops it. Success overlay uses the profile name. Failure overlay is the `init` error (same sentence-case style as switch failures). Do not `set_data_state`. Do not `LoadMenu`. Do not touch Output.

Password: `keyring::try_get_password`; miss → existing Password popup; payload continues the test (not `SwitchConnection`). `--reenter-password` stays CLI-only.

Refuse Test only when the popup cannot build a `Cli` (missing fields). A running query is **allowed**.

### F4 when empty

Today ([#18](https://github.com/drydevelopment/rainfrog/issues/18)): overlay `No named connections in config.` Change in this epic: open New Connection instead. After save, `MenuFocus::Connections` with the new name selected.

### `rainfrog edit`

Unchanged. Document that it is for the whole file; the TUI form is `[db]` structured rows only.

---

## PR slices

Three stacked PRs. **PR 1 from `origin/main`** (does not need [#18](https://github.com/drydevelopment/rainfrog/issues/18)). **PR 2 needs the Connections band** — branch from `origin/main` after [#47](https://github.com/drydevelopment/rainfrog/pull/47)–[#49](https://github.com/drydevelopment/rainfrog/pull/49) land, or from `feat/connection-docs` while that stack is open. Do **not** stack on `feat/tui-chrome-*`, `feat/vim-search-*`, or other unrelated heads. Independent of [#13](https://github.com/drydevelopment/rainfrog/issues/13)–[#17](https://github.com/drydevelopment/rainfrog/issues/17), [#19](https://github.com/drydevelopment/rainfrog/issues/19), [#20](https://github.com/drydevelopment/rainfrog/issues/20).

### PR 1 — Config dir + binary path

- **Title:** `feat: prefer ~/.config/rainfrog and print the binary path`
- **Branch:** `feat/config-dirs` from `origin/main`
- **Dependencies:** none
- **Files:** `src/utils.rs`, `CHANGELOG.md`; tests next to `resolve_config_dir` / `version`
- **Behavior:** Search order above. `--version` prints `Binary:` and the Homebrew sentence when the path matches. `get_config_dir` used by `Config::new` and `rainfrog edit` follows the helper (so `edit` creates `~/.config/rainfrog/rainfrog_config.toml` when that file already exists, not a second file under Application Support).
- **Tests:** helper table for env / XDG-exists / fallback; version string contains `Binary:`; Homebrew fixture contains the upstream sentence; non-Homebrew fixture does not. Existing `tests/config_edit.rs` still passes with `RAINFROG_CONFIG` set.
- **Out of this PR:** Connection form, F4-empty change, Help/README beyond CHANGELOG **Added**.

### PR 2 — Connection form + test

- **Title:** `feat: add, edit, and test named connections in the TUI`
- **Branch:** `feat/connection-form` from `feat/config-dirs` **and** an [#18](https://github.com/drydevelopment/rainfrog/issues/18)-on-base (see stack note)
- **Dependencies:** PR 1; [#18](https://github.com/drydevelopment/rainfrog/issues/18) Connections / `connection_cli` / Password overlay
- **Files:** `src/popups/connection.rs`, `src/popups/mod.rs`, `src/components/menu.rs`, `src/action.rs`, `src/app.rs`, `src/config.rs` (toml_edit write helper), `Cargo.toml`, `CHANGELOG.md`
- **Behavior:** Connections `n` / `e` / `t`. Form save writes `[db]` only. Test throwaway `init`. F4 with zero profiles opens New. Delete from the form with danger confirm. Live profile cannot be deleted.
- **Tests:** Menu emits `NewConnection` / `EditConnection` / `TestConnection` only when Connections-focused (`n` from Schema/Tables is ignored). `toml_edit` helper inserts / renames / deletes a `[db]` key and leaves a `[keybindings.Editor]` comment (or a dummy key) intact. Unique-name reject. Clearing sibling `default`. Test success does not clear result tabs (injectable / fake driver if the switch tests already do). F4-empty opens the popup. No live DB required for write-helper or menu keys.
- **Out of this PR:** Help/README polish.

### PR 3 — Help / README

- **Title:** `docs: document config dirs and connection properties`
- **Branch:** `feat/connection-profile-docs` from `feat/connection-form`
- **Dependencies:** PR 2
- **Files:** `src/popups/help.rs`, `README.md` (customization + a short fork vs Homebrew note pointing at [docs/fork-releases.md](../fork-releases.md)), Schema Help static note
- **Behavior:** Help Schema lists `n` New, `e` Edit, `t` Test, Enter switch. Help mentions resolved config dir (not a dump of Application Support). README `[db]` section: TUI form vs `rainfrog edit`; search order; Homebrew is upstream. Empty-editor hint still no `n`/`e`/`t`.
- **Tests:** `help_uses_human_labels_*` / Schema sibling contains `New`, `Edit`, `Test`, and not `NewConnection`. Empty-editor hint still F5 / F9 / F8.
- **Out of this PR:** extra CHANGELOG **Added** unless PR 1/2 wording is incomplete.

---

## Testing Plan

- Unit tests next to `utils.rs` (dir + version), `config.rs` (toml_edit `[db]` patch), `menu.rs` (Connections `n`/`e`/`t`), `popups/connection.rs` (Tab fields, unique name). **No live DB** for dir resolution, TOML patch, or form bookkeeping. Test Connection’s overlay copy can use a stub `init` if App tests already stub drivers; otherwise manual.
- After each PR: `make ci`.
- Manual (`make dev` + `RAINFROG_CONFIG` unset, with `~/.config/rainfrog/rainfrog_config.toml` present): `--version` shows that dir and `target/debug/rainfrog`; `n` add a throwaway profile; `t` against local Postgres; `e` rename; Enter still switches ([#18](https://github.com/drydevelopment/rainfrog/issues/18)); `rainfrog edit` comments survive a TUI save; `q` / Tab / F5 / F8 unchanged.

No browser e2e. TestBackend for the form if a draw test is cheap; otherwise key/payload tests only.

---

## Quality bar

This is a TUI binary crate (`src/main.rs`). There is no HTTP API, no web frontend, and no browser e2e (`AGENTS.md`: `make dev` against local Postgres).

### Backend / API

Does not apply. Test reuses `Database::init`. Writes are local TOML.

### Frontend / client

- Config helper and `[db]` patch are unit-tested (no live DB).
- Existing `cargo test --workspace --all-features` must pass (Schema search, F3, result tabs, Vim, `config_edit`).

### End-to-end

Skip automated e2e. Manual smoke: `--version`, add/edit/test, `rainfrog edit` comments, sacred keys.

### Style

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features --workspace -- -D warnings`
- 2-space indent. Do not silence clippy.
- Match Parameters popup field nav and [#18](https://github.com/drydevelopment/rainfrog/issues/18) Password overlay.

### Regressions

| Behavior | Guard |
| --- | --- |
| `RAINFROG_CONFIG` | Still wins; `config_edit` sets it. |
| Application Support | Used only when env is unset **and** no `~/.config/rainfrog/rainfrog_config.toml`. |
| `rainfrog edit` | Still creates/opens the preferred toml; comments in `[keybindings]` survive TUI `[db]` writes. |
| Switch / F4 / password | Unchanged except F4-empty opens New. Enter still switches. |
| Menu `d` DDL / `/` tables | `n`/`e`/`t` only when Connections-focused. |
| Result tabs / Output / Query | Untouched by Test and by save. Deleted live profile refused. |
| Sacred keys / F2–F11 / empty hint | No new default F-key. Hint still F5 / F9 / F8. |
| Packaging | No formula, no `publish = true`, no `make release`. |

Baseline: `make ci` on the branch before calling a PR done. `main` at `0.4.7-dry.5` is expected green (later `origin/main` after [#18](https://github.com/drydevelopment/rainfrog/issues/18) if PR 2 waits).

---

## Implementation order

1. **PR 1 — Config dir + `--version` Binary.** CHANGELOG **Added**.
2. **PR 2 — Form, test, F4-empty, toml_edit.** After [#18](https://github.com/drydevelopment/rainfrog/issues/18) is on the base. CHANGELOG **Added**.
3. **PR 3 — Help / README.** Footer unchanged unless `n`/`e`/`t` already fit (they should not be added).

Do not commit, push, or open GitHub PRs until asked. Do not `gh issue create` for slices unless asked.

---

## Assumptions

- Prefer-if-exists is enough for Doug’s machine (`harlequin.zsh` already exports `RAINFROG_CONFIG`, and `~/.config/rainfrog/rainfrog_config.toml` exists). People who only ever used Application Support keep that path until they create the XDG file.
- Structured Postgres/MySQL/Oracle covers Wastebits daily driver. SQLite file URLs stay `rainfrog edit`.
- `toml_edit` is the comment-preserving write; rolling our own `[db]` splice is not worth it.
- Printing `current_exe` is enough “rf vs brew” inside this crate. The zsh function stays personal.

---

## Open questions

Leftovers only. Do not re-open sacred keys, Title Case chrome, one-live-connection, or packaging.

- Remember last profile across process restarts.
- TUI field for raw `connection_string` / SQLite.
- Move or delete the old keychain row on rename.
- Probe Application Support *and* XDG and warn if both tomls exist.

---

## Changelog / release notes (when it ships)

Under `[Unreleased]`. Do not invent a cut number.

- PR 1 **Added:** Prefer existing `~/.config/rainfrog` when `RAINFROG_CONFIG` is unset; `--version` prints the binary path.
- PR 2 **Added:** Add, edit, and test named `[db]` connections from Schema (`n` / `e` / `t`).
- PR 3 folds README / Help; skip an extra Added unless PR 1/2 wording is incomplete.
