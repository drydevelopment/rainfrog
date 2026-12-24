use std::{
  collections::HashMap,
  path::{Path, PathBuf},
};

use color_eyre::eyre::{self, Result};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use derive_deref::{Deref, DerefMut};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use ratatui::style::{Color, Modifier, Style};
use serde::{Deserialize, de, de::Deserializer};
use toml_edit::{DocumentMut, InlineTable, Item, Value};

use crate::{action::Action, cli::Driver, focus::Focus, keyring::Password, theme::Theme};

// percent encoding for passwords in connection strings
const FRAGMENT: &AsciiSet = &CONTROLS
  .add(b' ')
  .add(b'"')
  .add(b'<')
  .add(b'>')
  .add(b'`')
  .add(b'#')
  .add(b'{')
  .add(b'}')
  .add(b'|')
  .add(b'^')
  .add(b'\\')
  .add(b'[')
  .add(b']')
  .add(b'$')
  .add(b'&')
  .add(b'(')
  .add(b')')
  .add(b':')
  .add(b';')
  .add(b'=')
  .add(b'?')
  .add(b'@')
  .add(b'!')
  .add(b'~')
  .add(b'\'')
  .add(b'*')
  .add(b'+')
  .add(b',')
  .add(b'/');

const CONFIG: &str = include_str!("../.config/rainfrog_config.toml");
const CONFIG_FILE_CANDIDATES: [(&str, config::FileFormat); 5] = [
  ("rainfrog_config.json5", config::FileFormat::Json5),
  ("rainfrog_config.json", config::FileFormat::Json),
  ("rainfrog_config.yaml", config::FileFormat::Yaml),
  ("rainfrog_config.toml", config::FileFormat::Toml),
  ("rainfrog_config.ini", config::FileFormat::Ini),
];
const PREFERRED_CONFIG_FILENAME: &str = "rainfrog_config.toml";

#[derive(Clone, Debug, Deserialize, Default)]
pub struct AppConfig {
  #[serde(default)]
  pub _data_dir: PathBuf,
  #[serde(default)]
  pub _config_dir: PathBuf,
  #[serde(default)]
  pub _favorites_dir: PathBuf,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ConnectionString {
  Raw {
    connection_string: String,
  },
  Structured {
    #[serde(flatten)]
    details: StructuredConnection,
  },
}

#[derive(Clone, Debug, Deserialize)]
pub struct StructuredConnection {
  pub host: String,
  pub port: u32,
  pub database: String,
  pub username: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct DatabaseConnection {
  pub driver: Driver,
  #[serde(flatten)]
  pub connection: ConnectionString,
  #[serde(default)]
  pub default: bool,
  #[serde(default)]
  pub enable_cleartext_plugin: Option<bool>,
}

/// Structured `[db]` row the TUI Connection form can add, edit, or test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionDraft {
  pub name: String,
  pub driver: Driver,
  pub host: String,
  pub port: u32,
  pub database: String,
  pub username: String,
  pub default: bool,
}

impl ConnectionDraft {
  pub fn new_postgres() -> Self {
    Self {
      name: String::new(),
      driver: Driver::Postgres,
      host: "localhost".to_owned(),
      port: 5432,
      database: String::new(),
      username: String::new(),
      default: false,
    }
  }

  pub fn from_named(name: &str, conn: &DatabaseConnection) -> Option<Self> {
    let ConnectionString::Structured { details } = &conn.connection else {
      return None;
    };
    match conn.driver {
      Driver::Sqlite => return None,
      #[cfg(feature = "duckdb")]
      Driver::DuckDb => return None,
      _ => {},
    }
    Some(Self {
      name: name.to_owned(),
      driver: conn.driver,
      host: details.host.clone(),
      port: details.port,
      database: details.database.clone(),
      username: details.username.clone(),
      default: conn.default,
    })
  }

  pub fn to_database_connection(&self) -> DatabaseConnection {
    DatabaseConnection {
      driver: self.driver,
      connection: ConnectionString::Structured {
        details: StructuredConnection {
          host: self.host.clone(),
          port: self.port,
          database: self.database.clone(),
          username: self.username.clone(),
        },
      },
      default: self.default,
      enable_cleartext_plugin: None,
    }
  }
}

pub fn driver_toml_name(driver: Driver) -> &'static str {
  match driver {
    Driver::Postgres => "postgres",
    Driver::MySql => "mysql",
    Driver::Sqlite => "sqlite",
    #[cfg(feature = "oracle")]
    Driver::Oracle => "oracle",
    #[cfg(feature = "duckdb")]
    Driver::DuckDb => "duckdb",
  }
}

fn inline_db_row(draft: &ConnectionDraft, enable_cleartext_plugin: Option<bool>) -> InlineTable {
  let mut row = InlineTable::new();
  row.insert("host", Value::from(draft.host.as_str()));
  row.insert("driver", Value::from(driver_toml_name(draft.driver)));
  row.insert("port", Value::from(i64::from(draft.port)));
  row.insert("database", Value::from(draft.database.as_str()));
  row.insert("username", Value::from(draft.username.as_str()));
  if draft.default {
    row.insert("default", Value::from(true));
  }
  if let Some(flag) = enable_cleartext_plugin {
    row.insert("enable_cleartext_plugin", Value::from(flag));
  }
  row
}

fn existing_cleartext_plugin(db: &toml_edit::Table, name: &str) -> Option<bool> {
  match db.get(name)? {
    Item::Value(Value::InlineTable(inline)) => {
      inline.get("enable_cleartext_plugin").and_then(Value::as_bool)
    },
    Item::Table(table) => table.get("enable_cleartext_plugin").and_then(Item::as_bool),
    _ => None,
  }
}

fn clear_inline_default(item: &mut Item) {
  match item {
    Item::Value(Value::InlineTable(inline)) => {
      inline.remove("default");
    },
    Item::Table(table) => {
      table.remove("default");
    },
    _ => {},
  }
}

/// Patch only `[db]` keys. Comments and other tables are preserved.
pub fn patch_db_connection(
  toml: &str,
  original_name: Option<&str>,
  draft: &ConnectionDraft,
) -> Result<String> {
  let mut doc: DocumentMut =
    toml.parse().map_err(|error: toml_edit::TomlError| eyre::eyre!("{error}"))?;
  if doc.get("db").is_none() {
    doc["db"] = Item::Table(toml_edit::Table::new());
  }
  let keep_cleartext = {
    let db = doc["db"].as_table().ok_or_else(|| eyre::eyre!("[db] is not a table"))?;
    let lookup = original_name.unwrap_or(draft.name.as_str());
    existing_cleartext_plugin(db, lookup)
      .or_else(|| existing_cleartext_plugin(db, draft.name.as_str()))
  };
  let db = doc["db"].as_table_mut().ok_or_else(|| eyre::eyre!("[db] is not a table"))?;
  if let Some(old) = original_name
    && old != draft.name
  {
    db.remove(old);
  }
  if draft.default {
    for (_, item) in db.iter_mut() {
      clear_inline_default(item);
    }
  }
  db.insert(&draft.name, Item::Value(Value::InlineTable(inline_db_row(draft, keep_cleartext))));
  Ok(doc.to_string())
}

pub fn remove_db_connection(toml: &str, name: &str) -> Result<String> {
  let mut doc: DocumentMut =
    toml.parse().map_err(|error: toml_edit::TomlError| eyre::eyre!("{error}"))?;
  if let Some(table) = doc.get_mut("db").and_then(Item::as_table_mut) {
    table.remove(name);
  }
  Ok(doc.to_string())
}

pub fn config_path_is_toml(path: &Path) -> bool {
  path.extension().is_some_and(|ext| ext == "toml")
}

pub fn persist_db_connection(
  original_name: Option<&str>,
  draft: &ConnectionDraft,
) -> Result<PathBuf> {
  let (path, current) = load_toml_for_db_write()?;
  let next = patch_db_connection(&current, original_name, draft)?;
  write_config_toml(&path, &next)?;
  Ok(path)
}

pub fn persist_db_delete(name: &str) -> Result<PathBuf> {
  let (path, current) = load_toml_for_db_write()?;
  let next = remove_db_connection(&current, name)?;
  write_config_toml(&path, &next)?;
  Ok(path)
}

fn load_toml_for_db_write() -> Result<(PathBuf, String)> {
  match existing_config_path() {
    Some(path) if config_path_is_toml(&path) => {
      let current = std::fs::read_to_string(&path)?;
      Ok((path, current))
    },
    Some(_) => Err(eyre::eyre!("Use rainfrog edit to change JSON, YAML, or INI configs.")),
    None => Ok((preferred_config_path(), default_config_contents().to_owned())),
  }
}

fn write_config_toml(path: &Path, contents: &str) -> Result<()> {
  if let Some(parent) = path.parent() {
    std::fs::create_dir_all(parent)?;
  }
  std::fs::write(path, contents)?;
  Ok(())
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FormatterEngine {
  #[default]
  Sqlformat,
  Command,
  Sqruff,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum IndentStyle {
  #[default]
  Spaces,
  Tabs,
}

fn default_timeout_ms() -> u64 {
  15_000
}

fn default_indent_width() -> u8 {
  2
}

fn default_true() -> bool {
  true
}

fn default_lines_between() -> u8 {
  1
}

fn default_max_inline_block() -> usize {
  50
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct FormatterConfig {
  #[serde(default)]
  pub engine: FormatterEngine,
  #[serde(default)]
  pub command: String,
  #[serde(default = "default_timeout_ms")]
  pub timeout_ms: u64,
  #[serde(default)]
  pub working_dir: String,
  #[serde(default)]
  pub indent: IndentStyle,
  #[serde(default = "default_indent_width")]
  pub indent_width: u8,
  #[serde(default = "default_true")]
  pub uppercase: bool,
  #[serde(default)]
  pub dialect: String,
  #[serde(default = "default_true")]
  pub joins_as_top_level: bool,
  #[serde(default = "default_lines_between")]
  pub lines_between_queries: u8,
  #[serde(default)]
  pub inline: bool,
  #[serde(default = "default_max_inline_block")]
  pub max_inline_block: usize,
  #[serde(default)]
  pub max_inline_arguments: Option<usize>,
  #[serde(default)]
  pub max_inline_top_level: Option<usize>,
  #[serde(default)]
  pub format_on_execute: bool,
}

impl Default for FormatterConfig {
  fn default() -> Self {
    Self {
      engine: FormatterEngine::Sqlformat,
      command: String::new(),
      timeout_ms: default_timeout_ms(),
      working_dir: String::new(),
      indent: IndentStyle::Spaces,
      indent_width: default_indent_width(),
      uppercase: true,
      dialect: String::new(),
      joins_as_top_level: true,
      lines_between_queries: default_lines_between(),
      inline: false,
      max_inline_block: default_max_inline_block(),
      max_inline_arguments: None,
      max_inline_top_level: None,
      format_on_execute: false,
    }
  }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Config {
  #[serde(default, flatten)]
  pub config: AppConfig,
  #[serde(default)]
  pub keybindings: KeyBindings,
  #[serde(default)]
  pub styles: Styles,
  #[serde(default)]
  pub settings: Settings,
  #[serde(default)]
  pub db: HashMap<String, DatabaseConnection>,
  #[serde(default)]
  pub formatter: FormatterConfig,
  #[serde(default)]
  pub theme: Theme,
}

impl StructuredConnection {
  pub fn connection_string(&self, driver: Driver, password: &Password) -> Result<String> {
    let encoded_password = utf8_percent_encode(password.as_ref(), FRAGMENT);
    match driver {
      Driver::Postgres => Ok(format!(
        "postgresql://{}:{}@{}:{}/{}",
        self.username, encoded_password, self.host, self.port, self.database
      )),
      Driver::MySql => Ok(format!(
        "mysql://{}:{}@{}:{}/{}",
        self.username, encoded_password, self.host, self.port, self.database
      )),
      Driver::Sqlite => Err(eyre::Report::msg("Sqlite only supports raw connection strings")),
      #[cfg(feature = "oracle")]
      Driver::Oracle => Ok(format!(
        "jdbc:oracle:thin:{}/{}@//{}:{}/{}",
        self.username, encoded_password, self.host, self.port, self.database
      )),
      #[cfg(feature = "duckdb")]
      Driver::DuckDb => Err(eyre::Report::msg("DuckDb only supports raw connection strings")),
    }
  }
}

impl Config {
  pub fn apply_connection_draft(&mut self, original_name: Option<&str>, draft: &ConnectionDraft) {
    let keep_cleartext = original_name
      .and_then(|old| self.db.get(old))
      .or_else(|| self.db.get(&draft.name))
      .and_then(|conn| conn.enable_cleartext_plugin);
    if let Some(old) = original_name
      && old != draft.name
    {
      self.db.remove(old);
    }
    if draft.default {
      for conn in self.db.values_mut() {
        conn.default = false;
      }
    }
    let mut conn = draft.to_database_connection();
    conn.enable_cleartext_plugin = keep_cleartext;
    self.db.insert(draft.name.clone(), conn);
  }

  pub fn remove_named_connection(&mut self, name: &str) {
    self.db.remove(name);
  }

  pub fn new() -> Result<Self, config::ConfigError> {
    let default_config: Config = toml::from_str(CONFIG).unwrap();
    let data_dir = crate::utils::get_data_dir();
    let config_dir = crate::utils::get_config_dir();
    let favorites_dir = crate::utils::get_favorites_dir();
    let mut builder = config::Config::builder()
      .set_default("_data_dir", data_dir.to_str().unwrap())?
      .set_default("_config_dir", config_dir.to_str().unwrap())?
      .set_default("_favorites_dir", favorites_dir.to_str().unwrap())?;

    let mut found_config = false;
    for (file, format) in &CONFIG_FILE_CANDIDATES {
      builder = builder
        .add_source(config::File::from(config_dir.join(file)).format(*format).required(false));
      if config_dir.join(file).exists() {
        found_config = true
      }
    }
    if !found_config {
      log::error!("No configuration file found. Application may not behave as expected");
    }

    let mut cfg: Self = builder.build()?.try_deserialize()?;

    cfg.keybindings.merge_defaults(&default_config.keybindings);
    for (focus, default_styles) in default_config.styles.iter() {
      let user_styles = cfg.styles.entry(*focus).or_default();
      for (style_key, style) in default_styles.iter() {
        user_styles.entry(style_key.clone()).or_insert_with(|| *style);
      }
    }
    match cfg.settings.mouse_mode {
      Some(_) => {},
      None => {
        cfg.settings.mouse_mode = default_config.settings.mouse_mode;
      },
    };
    match cfg.settings.data_compact_columns {
      Some(_) => {},
      None => {
        cfg.settings.data_compact_columns = default_config.settings.data_compact_columns;
      },
    };
    match cfg.settings.data_row_spacer {
      Some(_) => {},
      None => {
        cfg.settings.data_row_spacer = default_config.settings.data_row_spacer;
      },
    };
    if cfg.settings.autocomplete_enabled.is_none() {
      cfg.settings.autocomplete_enabled = default_config.settings.autocomplete_enabled;
    }
    if cfg.settings.autocomplete_debounce_ms.is_none() {
      cfg.settings.autocomplete_debounce_ms = default_config.settings.autocomplete_debounce_ms;
    }
    if cfg.settings.autocomplete_trigger_len.is_none() {
      cfg.settings.autocomplete_trigger_len = default_config.settings.autocomplete_trigger_len;
    }
    if cfg.settings.autopairs_enabled.is_none() {
      cfg.settings.autopairs_enabled = default_config.settings.autopairs_enabled;
    }

    Ok(cfg)
  }
}

pub fn preferred_config_path() -> PathBuf {
  crate::utils::get_config_dir().join(PREFERRED_CONFIG_FILENAME)
}

pub fn existing_config_path() -> Option<PathBuf> {
  let config_dir = crate::utils::get_config_dir();
  CONFIG_FILE_CANDIDATES.iter().map(|(name, _)| config_dir.join(name)).find(|path| path.exists())
}

pub fn default_config_contents() -> &'static str {
  CONFIG
}

#[derive(Clone, Debug, Default, Deref, DerefMut)]
pub struct KeyBindings(pub HashMap<Focus, HashMap<Vec<KeyEvent>, Action>>);

impl KeyBindings {
  fn merge_defaults(&mut self, defaults: &Self) {
    for (focus, default_bindings) in defaults.iter() {
      let user_bindings = self.entry(*focus).or_default();
      for (key, action) in default_bindings {
        user_bindings.entry(key.clone()).or_insert_with(|| action.clone());
      }
    }
  }

  pub fn hint_for_action(
    &self,
    focus: Focus,
    action: &Action,
    preferred_hint: &str,
  ) -> Option<String> {
    let hints = self.hints_for_action(focus, action);

    hints
      .iter()
      .find(|hint| hint.as_str() == preferred_hint)
      .cloned()
      .or_else(|| hints.into_iter().next())
  }

  pub fn hints_for_action(&self, focus: Focus, action: &Action) -> Vec<String> {
    let Some(bindings) = self.get(&focus) else {
      return Vec::new();
    };
    let mut hints = bindings
      .iter()
      .filter(|(_, configured_action)| *configured_action == action)
      .map(|(key_sequence, _)| key_sequence_to_hint(key_sequence))
      .collect::<Vec<_>>();
    hints.sort_unstable();
    hints
  }

  pub fn listed_bindings(&self, focus: Focus) -> Vec<(String, Action)> {
    let Some(bindings) = self.get(&focus) else {
      return Vec::new();
    };
    let mut pairs: Vec<_> = bindings
      .iter()
      .filter(|(_, action)| !matches!(action, Action::NoOp))
      .map(|(keys, action)| (key_sequence_to_hint(keys), action.clone()))
      .collect();
    pairs.sort_by(|left, right| {
      left.1.help_label().cmp(&right.1.help_label()).then(left.0.cmp(&right.0))
    });
    pairs
  }

  pub fn palette_entries(&self) -> Vec<(Action, String, String)> {
    let mut entries = Vec::new();
    for focus in
      [Focus::Editor, Focus::Menu, Focus::Data, Focus::History, Focus::Favorites, Focus::PopUp]
    {
      for (_, action) in self.listed_bindings(focus) {
        if !action.palette_eligible() {
          continue;
        }
        if entries.iter().any(|(existing, _, _)| existing == &action) {
          continue;
        }
        let hint = Self::preferred_palette_hint(self.hints_for_action(focus, &action));
        entries.push((action.clone(), action.help_label(), hint));
      }
    }
    entries.sort_by(|left, right| left.1.cmp(&right.1).then(left.2.cmp(&right.2)));
    entries
  }

  fn preferred_palette_hint(mut hints: Vec<String>) -> String {
    hints.sort_by(|left, right| {
      palette_hint_rank(left).cmp(&palette_hint_rank(right)).then(left.cmp(right))
    });
    hints.into_iter().next().unwrap_or_default()
  }
}

impl<'de> Deserialize<'de> for KeyBindings {
  fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
  where
    D: Deserializer<'de>,
  {
    let parsed_map = HashMap::<Focus, HashMap<String, Action>>::deserialize(deserializer)?;

    let keybindings = parsed_map
      .into_iter()
      .map(|(focus, inner_map)| {
        let converted_inner_map = inner_map
          .into_iter()
          .map(|(key_str, cmd)| {
            // a typo in the config file must not abort the process
            parse_key_sequence(&key_str)
              .map(|keys| (keys, cmd))
              .map_err(|e| de::Error::custom(format!("invalid keybinding \"{key_str}\": {e}")))
          })
          .collect::<Result<HashMap<_, _>, D::Error>>()?;
        Ok((focus, converted_inner_map))
      })
      .collect::<Result<HashMap<_, _>, D::Error>>()?;

    Ok(KeyBindings(keybindings))
  }
}

fn parse_key_event(raw: &str) -> Result<KeyEvent, String> {
  let raw_lower = raw.to_ascii_lowercase();
  let (remaining, modifiers) = extract_modifiers(&raw_lower);
  parse_key_code_with_modifiers(remaining, modifiers)
}

fn extract_modifiers(raw: &str) -> (&str, KeyModifiers) {
  let mut modifiers = KeyModifiers::empty();
  let mut current = raw;

  loop {
    match current {
      rest if rest.starts_with("ctrl-") => {
        modifiers.insert(KeyModifiers::CONTROL);
        current = &rest[5..];
      },
      rest if rest.starts_with("alt-") => {
        modifiers.insert(KeyModifiers::ALT);
        current = &rest[4..];
      },
      rest if rest.starts_with("shift-") => {
        modifiers.insert(KeyModifiers::SHIFT);
        current = &rest[6..];
      },
      _ => break, // break out of the loop if no known prefix is detected
    };
  }

  (current, modifiers)
}

fn parse_key_code_with_modifiers(
  raw: &str,
  mut modifiers: KeyModifiers,
) -> Result<KeyEvent, String> {
  let c = match raw {
    "esc" => KeyCode::Esc,
    "enter" => KeyCode::Enter,
    "left" => KeyCode::Left,
    "right" => KeyCode::Right,
    "up" => KeyCode::Up,
    "down" => KeyCode::Down,
    "home" => KeyCode::Home,
    "end" => KeyCode::End,
    "pageup" => KeyCode::PageUp,
    "pagedown" => KeyCode::PageDown,
    "backtab" => {
      modifiers.insert(KeyModifiers::SHIFT);
      KeyCode::BackTab
    },
    "backspace" => KeyCode::Backspace,
    "delete" => KeyCode::Delete,
    "insert" => KeyCode::Insert,
    "f1" => KeyCode::F(1),
    "f2" => KeyCode::F(2),
    "f3" => KeyCode::F(3),
    "f4" => KeyCode::F(4),
    "f5" => KeyCode::F(5),
    "f6" => KeyCode::F(6),
    "f7" => KeyCode::F(7),
    "f8" => KeyCode::F(8),
    "f9" => KeyCode::F(9),
    "f10" => KeyCode::F(10),
    "f11" => KeyCode::F(11),
    "f12" => KeyCode::F(12),
    "space" => KeyCode::Char(' '),
    "hyphen" => KeyCode::Char('-'),
    "minus" => KeyCode::Char('-'),
    "tab" => KeyCode::Tab,
    c if c.chars().count() == 1 => {
      let mut c = c.chars().next().unwrap();
      if modifiers.contains(KeyModifiers::SHIFT) {
        c = c.to_ascii_uppercase();
      }
      KeyCode::Char(c)
    },
    _ => return Err(format!("Unable to parse {raw}")),
  };
  Ok(KeyEvent::new(c, modifiers))
}

pub fn key_event_to_string(key_event: &KeyEvent) -> String {
  let char;
  let key_code = match key_event.code {
    KeyCode::Backspace => "backspace",
    KeyCode::Enter => "enter",
    KeyCode::Left => "left",
    KeyCode::Right => "right",
    KeyCode::Up => "up",
    KeyCode::Down => "down",
    KeyCode::Home => "home",
    KeyCode::End => "end",
    KeyCode::PageUp => "pageup",
    KeyCode::PageDown => "pagedown",
    KeyCode::Tab => "tab",
    KeyCode::BackTab => "backtab",
    KeyCode::Delete => "delete",
    KeyCode::Insert => "insert",
    KeyCode::F(c) => {
      char = format!("f{c}");
      &char
    },
    KeyCode::Char(' ') => "space",
    KeyCode::Char(c) => {
      char = c.to_string();
      &char
    },
    KeyCode::Esc => "esc",
    KeyCode::Null => "",
    KeyCode::CapsLock => "",
    KeyCode::Menu => "",
    KeyCode::ScrollLock => "",
    KeyCode::Media(_) => "",
    KeyCode::NumLock => "",
    KeyCode::PrintScreen => "",
    KeyCode::Pause => "",
    KeyCode::KeypadBegin => "",
    KeyCode::Modifier(_) => "",
  };

  let mut modifiers = Vec::with_capacity(3);

  if key_event.modifiers.intersects(KeyModifiers::CONTROL) {
    modifiers.push("ctrl");
  }

  if key_event.modifiers.intersects(KeyModifiers::SHIFT) {
    modifiers.push("shift");
  }

  if key_event.modifiers.intersects(KeyModifiers::ALT) {
    modifiers.push("alt");
  }

  let mut key = modifiers.join("-");

  if !key.is_empty() {
    key.push('-');
  }
  key.push_str(key_code);

  key
}

/// US-layout Option+digit characters macOS sends when Option is a compose key
/// (`¡` for 1, `™` for 2, …). Remap them to Alt+digit so rainfrog's `<Alt-1>`
/// bindings work even when the terminal does not send Esc+ or CSI-u.
pub fn normalize_key_event(mut key: KeyEvent) -> KeyEvent {
  if let KeyCode::Char(c) = key.code
    && let Some(digit) = mac_us_option_digit(c)
  {
    key.code = KeyCode::Char(digit);
    key.modifiers |= KeyModifiers::ALT;
  }
  key
}

fn mac_us_option_digit(c: char) -> Option<char> {
  Some(match c {
    '¡' => '1',
    '™' => '2',
    '£' => '3',
    '¢' => '4',
    '∞' => '5',
    '§' => '6',
    '¶' => '7',
    '•' => '8',
    'ª' => '9',
    'º' => '0',
    _ => return None,
  })
}

pub fn is_bare_esc(key: &KeyEvent) -> bool {
  key.code == KeyCode::Esc && key.modifiers.is_empty()
}

/// When EventStream splits Esc+key into two Press events, fold them into Alt+key.
pub fn combine_esc_followup(esc: KeyEvent, followup: KeyEvent) -> (KeyEvent, Option<KeyEvent>) {
  if !is_bare_esc(&esc) || followup.modifiers.contains(KeyModifiers::ALT) {
    return (esc, Some(followup));
  }
  match followup.code {
    KeyCode::Char(_) | KeyCode::Enter | KeyCode::Backspace => {
      let mut combined = followup;
      combined.modifiers |= KeyModifiers::ALT;
      (combined, None)
    },
    _ => (esc, Some(followup)),
  }
}

fn key_sequence_to_hint(key_sequence: &[KeyEvent]) -> String {
  key_sequence
    .iter()
    .map(|key| {
      let hint = key_event_to_string(key)
        .replace("ctrl-", "ctrl+")
        .replace("shift-", "shift+")
        .replace("alt-", "alt+");
      format!("<{hint}>")
    })
    .collect()
}

fn palette_hint_rank(hint: &str) -> u8 {
  let inner = hint.strip_prefix('<').and_then(|hint| hint.strip_suffix('>')).unwrap_or(hint);
  if inner.starts_with('f') && inner.len() > 1 && inner[1..].chars().all(|c| c.is_ascii_digit()) {
    0
  } else if inner.chars().count() == 1 {
    1
  } else {
    2
  }
}

pub fn parse_key_sequence(raw: &str) -> Result<Vec<KeyEvent>, String> {
  if raw.chars().filter(|c| *c == '>').count() != raw.chars().filter(|c| *c == '<').count() {
    return Err(format!("Unable to parse `{raw}`"));
  }
  let raw = if !raw.contains("><") {
    let raw = raw.strip_prefix('<').unwrap_or(raw);

    raw.strip_prefix('>').unwrap_or(raw)
  } else {
    raw
  };
  let sequences = raw
    .split("><")
    .map(|seq| {
      if let Some(s) = seq.strip_prefix('<') {
        s
      } else if let Some(s) = seq.strip_suffix('>') {
        s
      } else {
        seq
      }
    })
    .collect::<Vec<_>>();

  sequences.into_iter().map(parse_key_event).collect()
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Settings {
  pub mouse_mode: Option<bool>,
  pub data_compact_columns: Option<bool>,
  pub data_row_spacer: Option<bool>,
  pub autocomplete_enabled: Option<bool>,
  pub autocomplete_debounce_ms: Option<u64>,
  pub autocomplete_trigger_len: Option<usize>,
  pub autopairs_enabled: Option<bool>,
}

#[derive(Clone, Debug, Default, Deref, DerefMut)]
pub struct Styles(pub HashMap<Focus, HashMap<String, Style>>);

impl<'de> Deserialize<'de> for Styles {
  fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
  where
    D: Deserializer<'de>,
  {
    let parsed_map = HashMap::<Focus, HashMap<String, String>>::deserialize(deserializer)?;

    let styles = parsed_map
      .into_iter()
      .map(|(focus, inner_map)| {
        let converted_inner_map =
          inner_map.into_iter().map(|(str, style)| (str, parse_style(&style))).collect();
        (focus, converted_inner_map)
      })
      .collect();

    Ok(Styles(styles))
  }
}

pub fn parse_style(line: &str) -> Style {
  let (foreground, background) =
    line.split_at(line.to_lowercase().find("on ").unwrap_or(line.len()));
  let foreground = process_color_string(foreground);
  let background = process_color_string(&background.replace("on ", ""));

  let mut style = Style::default();
  if let Some(fg) = parse_color(&foreground.0) {
    style = style.fg(fg);
  }
  if let Some(bg) = parse_color(&background.0) {
    style = style.bg(bg);
  }
  style = style.add_modifier(foreground.1 | background.1);
  style
}

fn process_color_string(color_str: &str) -> (String, Modifier) {
  let color = color_str
    .replace("grey", "gray")
    .replace("bright ", "")
    .replace("bold ", "")
    .replace("underline ", "")
    .replace("inverse ", "");

  let mut modifiers = Modifier::empty();
  if color_str.contains("underline") {
    modifiers |= Modifier::UNDERLINED;
  }
  if color_str.contains("bold") {
    modifiers |= Modifier::BOLD;
  }
  if color_str.contains("inverse") {
    modifiers |= Modifier::REVERSED;
  }

  (color, modifiers)
}

pub(crate) fn parse_color(s: &str) -> Option<Color> {
  let s = s.trim_start();
  let s = s.trim_end();
  if s.contains("bright color") {
    let s = s.trim_start_matches("bright ");
    let c = s.trim_start_matches("color").parse::<u8>().unwrap_or_default();
    Some(Color::Indexed(c.wrapping_shl(8)))
  } else if s.contains("color") {
    let c = s.trim_start_matches("color").parse::<u8>().unwrap_or_default();
    Some(Color::Indexed(c))
  } else if s.contains("gray") {
    let c = 232 + s.trim_start_matches("gray").parse::<u8>().unwrap_or_default();
    Some(Color::Indexed(c))
  } else if s.contains("rgb") {
    let bytes = s.as_bytes();
    let digit_at = |i: usize| -> u8 {
      bytes.get(i).and_then(|b| (*b as char).to_digit(10)).unwrap_or_default() as u8
    };
    let red = digit_at(3);
    let green = digit_at(4);
    let blue = digit_at(5);
    let c = 16 + red * 36 + green * 6 + blue;
    Some(Color::Indexed(c))
  } else if s == "bold black" {
    Some(Color::Indexed(8))
  } else if s == "bold red" {
    Some(Color::Indexed(9))
  } else if s == "bold green" {
    Some(Color::Indexed(10))
  } else if s == "bold yellow" {
    Some(Color::Indexed(11))
  } else if s == "bold blue" {
    Some(Color::Indexed(12))
  } else if s == "bold magenta" {
    Some(Color::Indexed(13))
  } else if s == "bold cyan" {
    Some(Color::Indexed(14))
  } else if s == "bold white" {
    Some(Color::Indexed(15))
  } else if s == "black" {
    Some(Color::Indexed(0))
  } else if s == "red" {
    Some(Color::Indexed(1))
  } else if s == "green" {
    Some(Color::Indexed(2))
  } else if s == "yellow" {
    Some(Color::Indexed(3))
  } else if s == "blue" {
    Some(Color::Indexed(4))
  } else if s == "magenta" {
    Some(Color::Indexed(5))
  } else if s == "cyan" {
    Some(Color::Indexed(6))
  } else if s == "white" {
    Some(Color::Indexed(7))
  } else {
    None
  }
}

#[cfg(test)]
mod tests {
  use pretty_assertions::assert_eq;

  use super::*;

  #[test]
  fn mac_option_digit_glyphs_become_alt_number() {
    for (glyph, digit) in [('¡', '1'), ('™', '2'), ('£', '3'), ('¢', '4'), ('∞', '5')] {
      let remapped = normalize_key_event(KeyEvent::new(KeyCode::Char(glyph), KeyModifiers::NONE));
      assert_eq!(remapped, KeyEvent::new(KeyCode::Char(digit), KeyModifiers::ALT), "glyph {glyph}");
    }
    let already_alt = normalize_key_event(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::ALT));
    assert_eq!(already_alt, KeyEvent::new(KeyCode::Char('1'), KeyModifiers::ALT));
  }

  #[test]
  fn unicode_glyph_keybinding_parses() {
    assert_eq!(
      parse_key_sequence("¡").unwrap(),
      vec![KeyEvent::new(KeyCode::Char('¡'), KeyModifiers::NONE)]
    );
  }

  #[test]
  fn esc_followup_becomes_alt_digit_or_enter() {
    let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    let (combined, extra) =
      combine_esc_followup(esc, KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));
    assert_eq!(combined, KeyEvent::new(KeyCode::Char('2'), KeyModifiers::ALT));
    assert_eq!(extra, None);

    let (combined, extra) =
      combine_esc_followup(esc, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(combined, KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
    assert_eq!(extra, None);

    let shifted_enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT);
    let (combined, extra) = combine_esc_followup(esc, shifted_enter);
    assert_eq!(combined, KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT | KeyModifiers::ALT));
    assert_eq!(extra, None);

    let (esc_out, extra) =
      combine_esc_followup(esc, KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
    assert_eq!(esc_out, esc);
    assert_eq!(extra, Some(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)));
  }

  #[test]
  fn test_invalid_keybinding_is_an_error_not_a_panic() {
    let toml_src = "[keybindings.Editor]\n\"<bogus-key>\" = \"Quit\"\n";
    let err = toml::from_str::<Config>(toml_src).unwrap_err();
    assert!(err.to_string().contains("invalid keybinding \"<bogus-key>\""), "got: {err}");
  }

  #[test]
  fn test_invalid_non_empty_action_is_an_error() {
    let toml_src = "[keybindings.Editor]\n\"x\" = \"NotAnAction\"\n";
    let err = toml::from_str::<Config>(toml_src).unwrap_err();
    assert!(err.to_string().contains("NotAnAction"), "got: {err}");
  }

  #[test]
  fn test_empty_action_disables_default_keybinding() {
    let toml_src = r#"
      [keybindings.Menu]
      "<Alt-1>" = ""
      "<Ctrl-h>" = "FocusMenu"
    "#;
    let mut config: Config = toml::from_str(toml_src).unwrap();
    let default_config: Config = toml::from_str(CONFIG).unwrap();

    config.keybindings.merge_defaults(&default_config.keybindings);

    let menu_bindings = config.keybindings.get(&Focus::Menu).unwrap();
    assert_eq!(menu_bindings.get(&parse_key_sequence("<Alt-1>").unwrap()), Some(&Action::NoOp));
    assert_eq!(
      menu_bindings.get(&parse_key_sequence("<Ctrl-h>").unwrap()),
      Some(&Action::FocusMenu)
    );
  }

  #[test]
  fn test_focus_hint_is_absent_without_an_active_binding() {
    let config: Config = toml::from_str(
      r#"
        [keybindings.Menu]
        "<Alt-1>" = ""
      "#,
    )
    .unwrap();

    assert_eq!(
      config.keybindings.hint_for_action(Focus::Menu, &Action::FocusMenu, "<alt+1>"),
      None
    );
  }

  #[test]
  fn default_pane_jumps_are_alt_digits_and_execute_is_f5_or_ctrl_enter() {
    let c: Config = toml::from_str(CONFIG).unwrap();
    for focus in [Focus::Menu, Focus::Editor, Focus::History, Focus::Data, Focus::Favorites] {
      let keymap = c.keybindings.get(&focus).unwrap();
      assert_eq!(keymap.get(&parse_key_sequence("<Alt-1>").unwrap()), Some(&Action::FocusMenu));
      assert_eq!(keymap.get(&parse_key_sequence("<Alt-2>").unwrap()), Some(&Action::FocusEditor));
      assert_eq!(keymap.get(&parse_key_sequence("<Alt-3>").unwrap()), Some(&Action::FocusData));
      assert_eq!(keymap.get(&parse_key_sequence("<Alt-4>").unwrap()), Some(&Action::FocusHistory));
      assert_eq!(
        keymap.get(&parse_key_sequence("<Alt-5>").unwrap()),
        Some(&Action::FocusFavorites)
      );
      for chord in ["<Ctrl-k>", "<Ctrl-j>", "<Ctrl-h>", "<Ctrl-g>", "<Ctrl-m>"] {
        assert_eq!(
          keymap.get(&parse_key_sequence(chord).unwrap()),
          None,
          "{chord} must not be a default pane jump in {focus:?}"
        );
      }
      assert_eq!(
        keymap.get(&parse_key_sequence("<F4>").unwrap()),
        Some(&Action::FocusConnections),
        "missing F4 Connections in {focus:?}"
      );
    }
    let popup = c.keybindings.get(&Focus::PopUp).unwrap();
    assert_eq!(
      popup.get(&parse_key_sequence("<F4>").unwrap()),
      None,
      "F4 must not leave a password popup"
    );
    let editor = c.keybindings.get(&Focus::Editor).unwrap();
    assert_eq!(editor.get(&parse_key_sequence("<F2>").unwrap()), Some(&Action::ShowConsoleChooser));
    assert_eq!(editor.get(&parse_key_sequence("<F3>").unwrap()), Some(&Action::NavigateToObject));
    assert_eq!(editor.get(&parse_key_sequence("<Ctrl-b>").unwrap()), None);
    assert_eq!(editor.get(&parse_key_sequence("<F5>").unwrap()), Some(&Action::SubmitEditorQuery));
    assert_eq!(
      editor.get(&parse_key_sequence("<Ctrl-enter>").unwrap()),
      Some(&Action::SubmitEditorQuery)
    );
    assert_eq!(
      editor.get(&parse_key_sequence("<F7>").unwrap()),
      Some(&Action::SubmitEditorQueryBypassParser)
    );
    assert_eq!(editor.get(&parse_key_sequence("<F8>").unwrap()), Some(&Action::FormatQuery));
    assert_eq!(editor.get(&parse_key_sequence("<F9>").unwrap()), Some(&Action::SubmitEditorBuffer));
    assert_eq!(
      editor.get(&parse_key_sequence("<F10>").unwrap()),
      Some(&Action::ExplainEditorQuery)
    );
    assert_eq!(
      editor.get(&parse_key_sequence("<Shift-F10>").unwrap()),
      Some(&Action::ExplainAnalyzeEditorQuery)
    );
    let history = c.keybindings.get(&Focus::History).unwrap();
    assert_eq!(
      history.get(&parse_key_sequence("<Enter>").unwrap()),
      Some(&Action::SubmitHistoryQuery)
    );
    assert_eq!(
      history.get(&parse_key_sequence("<F5>").unwrap()),
      Some(&Action::SubmitHistoryQuery)
    );
    assert_eq!(
      history.get(&parse_key_sequence("<Ctrl-enter>").unwrap()),
      Some(&Action::SubmitHistoryQuery)
    );
    let data = c.keybindings.get(&Focus::Data).unwrap();
    assert_eq!(data.get(&parse_key_sequence("[").unwrap()), Some(&Action::PrevResultTab));
    assert_eq!(data.get(&parse_key_sequence("]").unwrap()), Some(&Action::NextResultTab));
    assert_eq!(data.get(&parse_key_sequence("x").unwrap()), Some(&Action::CloseResultTab));
    for focus in [Focus::Menu, Focus::Editor, Focus::History, Focus::Data, Focus::Favorites] {
      let keymap = c.keybindings.get(&focus).unwrap();
      assert_eq!(
        keymap.get(&parse_key_sequence(":").unwrap()),
        Some(&Action::ShowCommandPalette),
        ": must open Commands in {focus:?}"
      );
      assert_eq!(
        keymap.get(&parse_key_sequence("<F11>").unwrap()),
        Some(&Action::ToggleSchema),
        "F11 must toggle Schema in {focus:?}"
      );
    }
    assert_eq!(
      c.keybindings.get(&Focus::PopUp).unwrap().get(&parse_key_sequence(":").unwrap()),
      None
    );
    assert_eq!(
      c.keybindings.get(&Focus::PopUp).unwrap().get(&parse_key_sequence("<F11>").unwrap()),
      None
    );
  }

  #[test]
  fn palette_hint_rank_prefers_function_keys_then_single_glyphs() {
    assert_eq!(palette_hint_rank("<f5>"), 0);
    assert_eq!(palette_hint_rank("<?>"), 1);
    assert_eq!(palette_hint_rank("<q>"), 1);
    assert_eq!(palette_hint_rank("<ctrl+enter>"), 2);
  }

  #[test]
  fn test_default_config_section_resize_bindings() {
    let c: Config = toml::from_str(CONFIG).unwrap();
    for focus in [Focus::Menu, Focus::Editor, Focus::History, Focus::Data, Focus::Favorites] {
      let keymap = c.keybindings.get(&focus).unwrap();
      assert_eq!(
        keymap.get(&parse_key_sequence("<Alt-minus>").unwrap()),
        Some(&Action::DecreaseSectionSize),
        "missing decrease binding for {focus:?}"
      );
      assert_eq!(
        keymap.get(&parse_key_sequence("<Alt-+>").unwrap()),
        Some(&Action::IncreaseSectionSize),
        "missing increase binding for {focus:?}"
      );
      assert_eq!(
        keymap.get(&parse_key_sequence("<Alt-shift-+>").unwrap()),
        Some(&Action::IncreaseSectionSize),
        "missing shifted increase binding for {focus:?}"
      );
    }
    let popup = c.keybindings.get(&Focus::PopUp).unwrap();
    assert!(
      !popup
        .values()
        .any(|a| matches!(a, Action::IncreaseSectionSize | Action::DecreaseSectionSize)),
      "popup must not have resize bindings"
    );
  }

  #[test]
  fn embedded_config_formatter_matches_default() {
    let config: Config = toml::from_str(CONFIG).unwrap();
    assert_eq!(config.formatter, FormatterConfig::default());
    assert_eq!(
      config.keybindings.get(&Focus::Editor).unwrap().get(&parse_key_sequence("<F8>").unwrap()),
      Some(&Action::FormatQuery)
    );
  }

  #[test]
  fn partial_formatter_table_fills_serde_defaults() {
    let config: Config = toml::from_str(
      r#"
        [formatter]
        uppercase = false
      "#,
    )
    .unwrap();
    assert_eq!(config.formatter.uppercase, false);
    assert_eq!(config.formatter.timeout_ms, 15_000);
    assert_eq!(config.formatter.indent_width, 2);
    assert_eq!(config.formatter.joins_as_top_level, true);
    assert_eq!(config.formatter.engine, FormatterEngine::Sqlformat);
  }

  #[test]
  fn empty_f8_binding_disables_format_query() {
    let toml_src = r#"
      [keybindings.Editor]
      "<F8>" = ""
    "#;
    let mut config: Config = toml::from_str(toml_src).unwrap();
    let default_config: Config = toml::from_str(CONFIG).unwrap();
    config.keybindings.merge_defaults(&default_config.keybindings);
    let editor_bindings = config.keybindings.get(&Focus::Editor).unwrap();
    assert_eq!(editor_bindings.get(&parse_key_sequence("<F8>").unwrap()), Some(&Action::NoOp));
  }

  #[test]
  fn unknown_engine_fails_deserialize() {
    let err = toml::from_str::<Config>(
      r#"
        [formatter]
        engine = "foo"
      "#,
    )
    .unwrap_err();
    assert!(err.to_string().contains("foo"), "got: {err}");
  }

  #[test]
  fn engine_sqruff_deserializes_before_it_is_implemented() {
    let config: Config = toml::from_str(
      r#"
        [formatter]
        engine = "sqruff"
      "#,
    )
    .unwrap();
    assert_eq!(config.formatter.engine, FormatterEngine::Sqruff);
  }

  #[test]
  fn engine_command_with_empty_command_deserializes() {
    let config: Config = toml::from_str(
      r#"
        [formatter]
        engine = "command"
      "#,
    )
    .unwrap();
    assert_eq!(config.formatter.engine, FormatterEngine::Command);
    assert!(config.formatter.command.is_empty());
  }

  fn sample_db_toml() -> &'static str {
    r#"
[db]
alpha = { host = "localhost", driver = "postgres", port = 5432, database = "a", username = "u" }

[keybindings.Editor]
# keep this comment
"<F5>" = "SubmitEditorQuery"
"#
  }

  fn sample_draft(name: &str) -> ConnectionDraft {
    ConnectionDraft {
      name: name.to_owned(),
      driver: Driver::Postgres,
      host: "localhost".to_owned(),
      port: 5433,
      database: "wastebits".to_owned(),
      username: "doug".to_owned(),
      default: false,
    }
  }

  #[test]
  fn patch_db_connection_inserts_and_keeps_keybinding_comments() {
    let next = patch_db_connection(sample_db_toml(), None, &sample_draft("beta")).unwrap();
    assert!(next.contains("beta = {"));
    assert!(next.contains("host = \"localhost\""));
    assert!(next.contains("driver = \"postgres\""));
    assert!(next.contains("port = 5433"));
    assert!(next.contains("# keep this comment"));
    assert!(next.contains("\"<F5>\" = \"SubmitEditorQuery\""));
    assert!(next.contains("alpha = {"));
  }

  #[test]
  fn patch_db_connection_renames_and_clears_sibling_default() {
    let toml = r#"
[db]
alpha = { host = "localhost", driver = "postgres", port = 5432, database = "a", username = "u", default = true }
beta = { host = "localhost", driver = "postgres", port = 5432, database = "b", username = "u" }
"#;
    let mut draft = sample_draft("gamma");
    draft.default = true;
    let next = patch_db_connection(toml, Some("alpha"), &draft).unwrap();
    assert!(!next.contains("alpha = {"));
    assert!(next.contains("gamma = {"));
    assert!(next.contains("default = true"));
    let beta_line = next.lines().find(|line| line.contains("beta =")).expect("beta");
    assert!(!beta_line.contains("default"), "{beta_line}");
  }

  #[test]
  fn remove_db_connection_drops_only_that_key() {
    let next = remove_db_connection(sample_db_toml(), "alpha").unwrap();
    assert!(!next.contains("alpha = {"));
    assert!(next.contains("# keep this comment"));
  }

  #[test]
  fn apply_connection_draft_updates_memory_and_unique_default() {
    let mut config = Config::default();
    let mut alpha = sample_draft("alpha");
    alpha.default = true;
    config.apply_connection_draft(None, &alpha);
    let mut beta = sample_draft("beta");
    beta.default = true;
    config.apply_connection_draft(None, &beta);
    assert!(!config.db["alpha"].default);
    assert!(config.db["beta"].default);
    config.apply_connection_draft(Some("beta"), &sample_draft("gamma"));
    assert!(!config.db.contains_key("beta"));
    assert!(config.db.contains_key("gamma"));
  }

  #[test]
  fn patch_db_connection_keeps_enable_cleartext_plugin() {
    let toml = r#"
[db]
alpha = { host = "localhost", driver = "mysql", port = 3306, database = "a", username = "u", enable_cleartext_plugin = true }
"#;
    let mut draft = sample_draft("alpha");
    draft.driver = Driver::MySql;
    draft.port = 3306;
    let next = patch_db_connection(toml, Some("alpha"), &draft).unwrap();
    assert!(next.contains("enable_cleartext_plugin = true"), "{next}");
  }

  #[test]
  fn apply_connection_draft_keeps_enable_cleartext_plugin() {
    let mut config = Config::default();
    let mut alpha = sample_draft("alpha");
    alpha.driver = Driver::MySql;
    config.apply_connection_draft(None, &alpha);
    config.db.get_mut("alpha").unwrap().enable_cleartext_plugin = Some(true);
    config.apply_connection_draft(Some("alpha"), &alpha);
    assert_eq!(config.db["alpha"].enable_cleartext_plugin, Some(true));
  }

  #[test]
  fn from_named_rejects_raw_connection_strings() {
    let raw = DatabaseConnection {
      driver: Driver::Postgres,
      connection: ConnectionString::Raw { connection_string: "postgres://localhost/db".into() },
      default: false,
      enable_cleartext_plugin: None,
    };
    assert!(ConnectionDraft::from_named("raw", &raw).is_none());
  }
}
