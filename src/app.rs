use std::collections::HashMap;

#[cfg(feature = "arboard")]
use arboard::Clipboard;
use color_eyre::eyre::{Result, eyre};
use crossterm::event::{KeyEvent, MouseEvent, MouseEventKind};
use ratatui::{
  Frame,
  layout::{Constraint, Direction, Layout, Position},
  prelude::Rect,
  style::{Modifier, Style},
  text::{Line, Span},
  widgets::{Block, Borders, Clear, Padding, Paragraph, Tabs, Wrap},
};
use sqlparser::ast::Statement;
use strum::IntoEnumIterator;
use tokio::sync::mpsc::{self};
use unicode_width::UnicodeWidthStr;

use crate::{
  action::{Action, ExplainWrapMode, MenuItemKind, MenuPreview, MenuTarget},
  cli::{Cli, Driver, connection_cli, connection_cli_from_draft},
  completion::{CompletionCoordinator, CompletionDatabaseEvent},
  components::{
    Component, ComponentImpls,
    data::{Data, DataComponent},
    editor::{Editor, EditorComponent},
    favorites::{FavoriteEntries, Favorites},
    history::History,
    menu::{Menu, MenuComponent},
  },
  config::{
    Config, ConnectionDraft, ConnectionString, KeyBindings, persist_db_connection,
    persist_db_delete,
  },
  database::{self, Database, DbTaskResult, ExecutionType, Rows},
  explain::{ExplainWrap, wrap_explain},
  external_editor,
  focus::Focus,
  formatter,
  keyring::{Password, save_password, try_get_password},
  popups::{
    PopUp, PopUpPayload, command_palette::CommandPalette, confirm_bypass::ConfirmBypass,
    confirm_export::ConfirmExport, confirm_query::ConfirmQuery, confirm_script::ConfirmScript,
    confirm_tx::ConfirmTx, confirm_yank::ConfirmYank, connection::ConnectionForm,
    consoles::ConsoleChooser, execute_chooser::ExecuteChooser, export_chooser::ExportChooser,
    exporting::Exporting, help::Help, name_favorite::NameFavorite, parameters::Parameters,
    password::PasswordPrompt, rename_console::RenameConsole,
  },
  theme::Theme,
  tui,
  ui::center,
};

const DEFAULT_MENU_WIDTH_PERCENT: u16 = 25;
const DEFAULT_TABS_HEIGHT_PERCENT: u16 = 45;
const MIN_SECTION_PERCENT: u16 = 10;
const MAX_SECTION_PERCENT: u16 = 90;
const SECTION_RESIZE_STEP: i16 = 5;
const BUSY_SWITCH_MESSAGE: &str = "A query is running. Abort it first.";
const RAW_CONNECTION_MESSAGE: &str = "Use rainfrog edit for this connection.";
const CONNECTED_TO_PREFIX: &str = "Connected to ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SwitchPreflight {
  NoOp,
  Busy,
  Ready,
}

#[derive(Debug)]
enum PreparedSwitch {
  Ready { driver: Driver, cli: Cli },
  NeedPassword { name: String, username: String },
}

struct PendingSwitch<'a> {
  driver: Driver,
  cli: Cli,
  name: String,
  persist_password: Option<&'a Password>,
}

#[derive(Debug)]
enum PreparedTest {
  Ready { driver: Driver, cli: Cli, name: String },
  NeedPassword { name: String, username: String },
}

#[derive(Clone, Debug)]
struct PendingConnectionForm {
  draft: ConnectionDraft,
  original_name: Option<String>,
}

fn database_for_driver(driver: Driver) -> Box<dyn Database> {
  match driver {
    Driver::Postgres => Box::new(database::PostgresDriver::new()),
    Driver::MySql => Box::new(database::MySqlDriver::new()),
    Driver::Sqlite => Box::new(database::SqliteDriver::new()),
    #[cfg(feature = "oracle")]
    Driver::Oracle => Box::new(database::OracleDriver::new()),
    #[cfg(feature = "duckdb")]
    Driver::DuckDb => Box::new(database::DuckDbDriver::new()),
  }
}

/// Padding and divider passed to the Query/History/Favorites `Tabs` widget.
const QUERY_TAB_PADDING_LEFT: &str = " ";
const QUERY_TAB_PADDING_RIGHT: &str = "";
const QUERY_TAB_DIVIDER: &str = " ";
const QUERY_TABS: [Focus; 3] = [Focus::Editor, Focus::History, Focus::Favorites];

fn resized_percent(percent: u16, delta: i16) -> u16 {
  (percent as i16 + delta).clamp(MIN_SECTION_PERCENT as i16, MAX_SECTION_PERCENT as i16) as u16
}

fn query_tab_titles(focus_hint: impl Fn(&Action, &str) -> String) -> [String; 3] {
  [
    format!(" 󰤏 Query{}", focus_hint(&Action::FocusEditor, "<alt+2>")),
    format!("   History{}", focus_hint(&Action::FocusHistory, "<alt+4>")),
    format!("   Favorites{}", focus_hint(&Action::FocusFavorites, "<alt+5>")),
  ]
}

/// Maps a click column to Query/History/Favorites using the same layout as
/// ratatui `Tabs` with `padding(" ", "")` and `divider(" ")`.
fn query_tab_at(tabs_area: Rect, titles: &[impl AsRef<str>], column: u16) -> Option<Focus> {
  if column < tabs_area.left() || column >= tabs_area.right() {
    return None;
  }
  let mut x = tabs_area.left();
  let last = titles.len().saturating_sub(1);
  for (i, title) in titles.iter().enumerate() {
    if x >= tabs_area.right() {
      break;
    }
    let mut width = UnicodeWidthStr::width(QUERY_TAB_PADDING_LEFT)
      .saturating_add(UnicodeWidthStr::width(title.as_ref()))
      .saturating_add(UnicodeWidthStr::width(QUERY_TAB_PADDING_RIGHT));
    if i != last {
      width = width.saturating_add(UnicodeWidthStr::width(QUERY_TAB_DIVIDER));
    }
    let end = x.saturating_add(width as u16).min(tabs_area.right());
    if column < end {
      return QUERY_TABS.get(i).copied();
    }
    x = end;
  }
  None
}

pub struct HistoryEntry {
  pub query_lines: Vec<String>,
  pub timestamp: chrono::DateTime<chrono::Local>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DataPaneView {
  #[default]
  Results,
  Output,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogStatus {
  Ok,
  Error(String),
}

#[derive(Debug, Clone)]
pub struct ExecutionLogEntry {
  pub timestamp: chrono::DateTime<chrono::Local>,
  pub sql_preview: String,
  pub status: LogStatus,
  pub rows: Option<u64>,
  pub duration: chrono::Duration,
}

#[derive(Debug, Clone)]
pub enum ExecutionLogLine {
  Separator(String),
  Entry(ExecutionLogEntry),
}

pub struct AppState {
  pub driver: Driver,
  pub focus: Focus,
  pub history: Vec<HistoryEntry>,
  pub favorites: FavoriteEntries,
  pub last_query_start: Option<chrono::DateTime<chrono::Utc>>,
  pub last_query_end: Option<chrono::DateTime<chrono::Utc>>,
  pub query_task_running: bool,
  pub connection_label: String,
  /// Named `[db]` profile for the live connection, if startup used one.
  pub connection_name: Option<String>,
  pub execution_log: Vec<ExecutionLogLine>,
  /// 1-based current statement and total while a buffer script is running.
  pub script_progress: Option<(usize, usize)>,
  pub theme: Theme,
}

pub struct Components<'a> {
  pub menu: Box<dyn MenuComponent<'a>>,
  pub editor: Box<dyn EditorComponent>,
  pub history: Box<dyn Component>,
  pub data: Box<dyn DataComponent<'a>>,
  pub favorites: Box<dyn Component>,
}

pub struct App {
  pub mouse_mode_override: Option<bool>,
  pub config: Config,
  pub components: Components<'static>,
  pub should_quit: bool,
  pub last_tick_key_events: Vec<KeyEvent>,
  pub last_frame_mouse_event: Option<MouseEvent>,
  pub state: AppState,
  last_focused_tab: Focus,
  last_focused_component: Focus,
  popup: Option<Box<dyn PopUp>>,
  completion: CompletionCoordinator,
  menu_width_percent: u16,
  schema_hidden: bool,
  tabs_height_percent: u16,
  data_fullscreen_restore: Option<(u16, u16)>,
  format_generation: Option<u64>,
  statement_started_at: Option<chrono::DateTime<chrono::Utc>>,
  last_submitted_sql: String,
  help_open: bool,
  script_added_result_tab: bool,
  last_parameter_values: HashMap<String, String>,
  pending_connection_test: Option<PendingConnectionForm>,
}

pub(crate) fn format_footer_key_hint(hint: &str) -> String {
  let inner = hint.strip_prefix('<').and_then(|hint| hint.strip_suffix('>')).unwrap_or(hint);
  inner.split('+').map(|part| display_key_token(part.trim())).collect::<Vec<_>>().join(" + ")
}

fn display_key_token(token: &str) -> String {
  match token.to_ascii_lowercase().as_str() {
    "pageup" => "PGUP".to_owned(),
    "pagedown" => "PGDN".to_owned(),
    "backtab" => "SHIFT + TAB".to_owned(),
    other if other.chars().count() == 1 => {
      let c = other.chars().next().unwrap();
      if c.is_ascii_alphabetic() { c.to_ascii_uppercase().to_string() } else { other.to_owned() }
    },
    other => other.to_ascii_uppercase(),
  }
}

fn finished_query_duration(state: &AppState) -> Option<chrono::Duration> {
  match (state.last_query_start, state.last_query_end) {
    (Some(start), Some(end)) => Some(end.signed_duration_since(start)),
    _ => None,
  }
}

pub(crate) fn format_duration(duration: chrono::Duration) -> String {
  let ms = duration.num_milliseconds().max(0);
  if ms < 1_000 {
    format!("{ms}ms")
  } else if ms < 60_000 {
    let secs = ms as f64 / 1_000.0;
    if (secs - secs.round()).abs() < f64::EPSILON {
      format!("{}s", secs.round() as i64)
    } else {
      format!("{secs:.1}s")
    }
  } else {
    let minutes = ms / 60_000;
    let secs = (ms % 60_000) / 1_000;
    format!("{minutes}m {secs:02}s")
  }
}

struct FooterAction {
  keys: String,
  label: String,
}

impl FooterAction {
  fn text(&self) -> String {
    format!("{} {}", self.keys, self.label)
  }
}

fn footer_action_hints_preferring(
  keybindings: &KeyBindings,
  focus: Focus,
  action: &Action,
  preferred: &[&str],
) -> Vec<String> {
  let raw = keybindings.hints_for_action(focus, action);
  let preferred_raw: Vec<&str> = preferred
    .iter()
    .filter_map(|token| {
      raw.iter().find(|hint| hint.eq_ignore_ascii_case(token)).map(String::as_str)
    })
    .collect();
  let chosen = if preferred_raw.is_empty() {
    raw.iter().map(String::as_str).collect::<Vec<_>>()
  } else {
    preferred_raw
  };
  chosen.into_iter().map(format_footer_key_hint).collect()
}

fn footer_action(
  config: &Config,
  focus: Focus,
  action: &Action,
  label: &str,
) -> Option<FooterAction> {
  footer_action_preferring(config, focus, action, label, &[])
}

fn footer_action_preferring(
  config: &Config,
  focus: Focus,
  action: &Action,
  label: &str,
  preferred: &[&str],
) -> Option<FooterAction> {
  let hints = footer_action_hints_preferring(&config.keybindings, focus, action, preferred);
  if hints.is_empty() {
    None
  } else {
    Some(FooterAction { keys: hints.join("|"), label: label.to_owned() })
  }
}

fn compose_footer(left: &str, actions: &[FooterAction]) -> String {
  let right = actions.iter().map(FooterAction::text).collect::<Vec<_>>().join("  ");
  if left.is_empty() { right } else { format!("{left} │ {right}") }
}

fn compose_left(connection_label: &str, status: Option<&str>, duration: Option<&str>) -> String {
  let mut parts = Vec::new();
  if !connection_label.is_empty() {
    parts.push(connection_label.to_owned());
  }
  if let Some(status) = status.filter(|status| !status.is_empty()) {
    parts.push(status.to_owned());
  }
  if let Some(duration) = duration.filter(|duration| !duration.is_empty()) {
    parts.push(duration.to_owned());
  }
  parts.join("  ")
}

fn fit_footer(
  left: &str,
  mut actions: Vec<FooterAction>,
  width: usize,
) -> (bool, Vec<FooterAction>, String) {
  if width == 0 {
    return (false, Vec::new(), String::new());
  }
  let mut text = compose_footer(left, &actions);
  if text.chars().count() <= width {
    return (true, actions, text);
  }
  while actions.len() > 1 {
    let help = actions.pop().unwrap();
    actions.pop();
    actions.push(help);
    text = compose_footer(left, &actions);
    if text.chars().count() <= width {
      return (true, actions, text);
    }
  }
  if !left.is_empty() {
    text = compose_footer("", &actions);
    if text.chars().count() <= width {
      return (false, actions, text);
    }
  }
  let mut truncated: String = text.chars().take(width.saturating_sub(1)).collect();
  truncated.push('…');
  (false, actions, truncated)
}

fn footer_help_parts(
  config: &Config,
  focus: Focus,
  query_task_running: bool,
  connection_label: &str,
  status: Option<&str>,
  result_tab_count: usize,
  search_prompt: Option<&str>,
) -> (String, Vec<FooterAction>) {
  let left = compose_left(connection_label, status, None);

  let mut actions: Vec<FooterAction> = Vec::new();
  let searching = focus == Focus::Editor && search_prompt.is_some();
  if query_task_running && focus != Focus::PopUp {
    if let Some(hint) = footer_action(config, focus, &Action::AbortQuery, "Abort") {
      actions.push(hint);
    }
  } else if searching {
    let pattern = search_prompt.unwrap_or("");
    actions.push(FooterAction { keys: format!("/{pattern}"), label: "Search".to_owned() });
    actions.push(FooterAction { keys: "ESC".to_owned(), label: "Cancel".to_owned() });
  } else {
    match focus {
      Focus::Editor => {
        if let Some(hint) = footer_action_preferring(
          config,
          focus,
          &Action::SubmitEditorQuery,
          "Current",
          &["<f5>", "<ctrl+enter>"],
        ) {
          actions.push(hint);
        }
        if let Some(hint) =
          footer_action_preferring(config, focus, &Action::SubmitEditorBuffer, "Buffer", &["<f9>"])
        {
          actions.push(hint);
        }
        if let Some(hint) = footer_action(config, focus, &Action::FormatQuery, "Format") {
          actions.push(hint);
        }
        if let Some(hint) = footer_action_preferring(
          config,
          focus,
          &Action::RequestExternalEditor,
          "External",
          &["<f6>"],
        ) {
          actions.push(hint);
        }
      },
      Focus::Menu => {
        actions.push(FooterAction {
          keys: "ENTER".to_owned(),
          label: "Preview  / Search  D DDL  R Reload".to_owned(),
        });
        if let Some(hint) = footer_action(config, focus, &Action::FocusConnections, "Connections") {
          actions.push(hint);
        }
      },
      Focus::Data => {
        if status == Some("Output") {
          if let Some(hint) = footer_action(config, focus, &Action::ShowDataResults, "Results") {
            actions.push(hint);
          }
          if let Some(hint) = footer_action(config, focus, &Action::ClearExecutionLog, "Clear") {
            actions.push(hint);
          }
        } else {
          if let Some(hint) = footer_action(config, focus, &Action::ShowDataOutput, "Output") {
            actions.push(hint);
          }
          if result_tab_count > 1 {
            if let Some(hint) = footer_action(config, focus, &Action::PrevResultTab, "Prev") {
              actions.push(hint);
            }
            if let Some(hint) = footer_action(config, focus, &Action::NextResultTab, "Next") {
              actions.push(hint);
            }
            if let Some(hint) = footer_action(config, focus, &Action::CloseResultTab, "Close") {
              actions.push(hint);
            }
          }
          actions.push(FooterAction {
            keys: "Y".to_owned(),
            label: "Copy  F Full  P Export".to_owned(),
          });
        }
      },
      Focus::History | Focus::Favorites => actions
        .push(FooterAction { keys: "I".to_owned(), label: "Edit  Y Copy  D Delete".to_owned() }),
      Focus::PopUp => {
        actions.push(FooterAction { keys: "ESC".to_owned(), label: "Cancel".to_owned() })
      },
    }
  }
  if searching {
    if let Some(hint) = footer_action_preferring(config, focus, &Action::Help, "Help", &["<f1>"]) {
      actions.push(hint);
    }
  } else if let Some(hint) = footer_action(config, focus, &Action::Help, "Help") {
    actions.push(hint);
  } else {
    actions.push(FooterAction { keys: "?".to_owned(), label: "Help".to_owned() });
  }

  (left, actions)
}

fn footer_left_spans(
  connection_label: &str,
  status: Option<&str>,
  duration: Option<&str>,
  focus: Focus,
  theme: &Theme,
) -> Vec<Span<'static>> {
  let mut spans = Vec::new();
  let mut first = true;
  let push = |spans: &mut Vec<Span<'static>>, span: Span<'static>, first: &mut bool| {
    if !*first {
      spans.push(Span::raw("  "));
    }
    *first = false;
    spans.push(span);
  };
  if !connection_label.is_empty() {
    push(&mut spans, Span::styled(connection_label.to_owned(), Style::new().dim()), &mut first);
  }
  if let Some(status) = status.filter(|status| !status.is_empty()) {
    if focus == Focus::Editor {
      let mut parts = status.splitn(2, "  ");
      let mode = parts.next().unwrap_or(status);
      push(
        &mut spans,
        Span::styled(
          mode.to_owned(),
          Style::new().fg(theme.focus).add_modifier(Modifier::REVERSED),
        ),
        &mut first,
      );
      if let Some(rest) = parts.next() {
        spans.push(Span::raw("  "));
        spans.push(Span::raw(rest.to_owned()));
      }
    } else {
      push(&mut spans, Span::styled(status.to_owned(), Style::new().dim()), &mut first);
    }
  }
  if let Some(duration) = duration.filter(|duration| !duration.is_empty()) {
    push(&mut spans, Span::styled(duration.to_owned(), Style::new().dim()), &mut first);
  }
  spans
}

fn footer_action_spans(actions: &[FooterAction], theme: &Theme) -> Vec<Span<'static>> {
  let mut spans = Vec::new();
  for (index, action) in actions.iter().enumerate() {
    if index > 0 {
      spans.push(Span::raw("  "));
    }
    spans.push(Span::styled(action.keys.clone(), Style::new().fg(theme.focus)));
    spans.push(Span::styled(format!(" {}", action.label), Style::new().dim()));
  }
  spans
}

#[cfg(test)]
fn footer_help_text(
  config: &Config,
  focus: Focus,
  query_task_running: bool,
  connection_label: &str,
  status: Option<&str>,
) -> String {
  let (left, actions) =
    footer_help_parts(config, focus, query_task_running, connection_label, status, 0, None);
  compose_footer(&left, &actions)
}

#[cfg(test)]
fn footer_help_text_with_search(
  config: &Config,
  focus: Focus,
  query_task_running: bool,
  connection_label: &str,
  status: Option<&str>,
  search_prompt: Option<&str>,
) -> String {
  let (left, actions) = footer_help_parts(
    config,
    focus,
    query_task_running,
    connection_label,
    status,
    0,
    search_prompt,
  );
  compose_footer(&left, &actions)
}

impl App {
  pub fn new(mouse_mode_override: Option<bool>, config: Config) -> Result<Self> {
    let focus = Focus::Menu;
    let (completion, completion_client) = CompletionCoordinator::new();
    let menu = Menu::new();
    let editor = Editor::with_completion_channels(completion_client);
    let history = History::new();
    let data = Data::new();
    let favorites = Favorites::new();
    let favorite_entries = FavoriteEntries::new(&config.config._favorites_dir)?;

    Ok(Self {
      components: Components {
        menu: Box::new(menu),
        editor: Box::new(editor),
        history: Box::new(history),
        data: Box::new(data),
        favorites: Box::new(favorites),
      },
      should_quit: false,
      mouse_mode_override,
      last_tick_key_events: Vec::new(),
      last_frame_mouse_event: None,
      state: AppState {
        driver: Driver::Postgres,
        focus,
        history: vec![],
        last_query_start: None,
        last_query_end: None,
        favorites: favorite_entries,
        query_task_running: false,
        connection_label: String::new(),
        connection_name: None,
        execution_log: Vec::new(),
        script_progress: None,
        theme: config.theme,
      },
      config,
      last_focused_tab: Focus::Editor,
      last_focused_component: focus,
      popup: None,
      completion,
      menu_width_percent: DEFAULT_MENU_WIDTH_PERCENT,
      schema_hidden: false,
      tabs_height_percent: DEFAULT_TABS_HEIGHT_PERCENT,
      data_fullscreen_restore: None,
      format_generation: None,
      statement_started_at: None,
      last_submitted_sql: String::new(),
      help_open: false,
      script_added_result_tab: false,
      last_parameter_values: HashMap::new(),
      pending_connection_test: None,
    })
  }

  fn add_to_history(&mut self, query_lines: Vec<String>) {
    self.state.history.insert(0, HistoryEntry { query_lines, timestamp: chrono::Local::now() });
    if self.state.history.len() > 50 {
      self.state.history.pop();
    }
  }

  fn clear_history(&mut self) {
    self.state.history = vec![];
  }

  fn set_data_state(
    &mut self,
    data: Option<Result<Rows>>,
    statement_type: Option<Statement>,
  ) -> bool {
    let result_rows = data
      .as_ref()
      .and_then(|result| result.as_ref().ok())
      .filter(|_| !matches!(statement_type.as_ref(), Some(Statement::Explain { .. })));
    self.completion.add_result_rows(result_rows);
    self.components.data.set_data_state(data, statement_type)
  }

  fn set_data_state_from_sql(
    &mut self,
    data: Option<Result<Rows>>,
    statement_type: Option<Statement>,
    sql: &str,
  ) -> bool {
    self.components.data.set_tab_sql(Some(sql));
    self.set_data_state(data, statement_type)
  }

  fn set_data_loading(&mut self) {
    self.components.data.set_loading();
  }

  fn set_data_cancelled(&mut self) {
    self.components.data.set_cancelled();
  }

  fn apply_script_progress(
    &mut self,
    progress: database::ScriptProgress,
    action_tx: &mpsc::UnboundedSender<Action>,
  ) {
    self.append_log_entry(&progress.sql, &progress.result.results);
    self.state.script_progress = Some((progress.index + 1, progress.total));

    let is_err = progress.result.results.is_err();
    let statement_type = progress.result.data_statement_type();
    if is_err && self.components.data.result_tab_count() > 0 {
      self.components.data.dismiss_overlay();
    } else if self.set_data_state_from_sql(
      Some(progress.result.results),
      statement_type,
      &progress.sql,
    ) {
      self.script_added_result_tab = true;
    }

    if progress.done {
      let last = progress.index + 1;
      let marker = if is_err {
        format!("stopped at {last}/{}", progress.total)
      } else {
        format!("done {}/{}", progress.total, progress.total)
      };
      self.state.execution_log.push(ExecutionLogLine::Separator(marker));
      self.state.last_query_end = Some(chrono::Utc::now());
      self.state.query_task_running = false;
      self.state.script_progress = None;
      if self.script_added_result_tab {
        let _ = action_tx.send(Action::ShowDataResults);
      }
      self.script_added_result_tab = false;
    } else {
      self.statement_started_at = Some(chrono::Utc::now());
      self.state.query_task_running = true;
    }
  }

  fn log_duration(&self) -> chrono::Duration {
    match self.statement_started_at {
      Some(start) => chrono::Utc::now().signed_duration_since(start),
      None => chrono::Duration::zero(),
    }
  }

  fn log_explain_unsupported(&mut self, sql: &str, reason: &str) {
    self.state.execution_log.push(ExecutionLogLine::Entry(ExecutionLogEntry {
      timestamp: chrono::Local::now(),
      sql_preview: crate::sql_script::preview_sql(sql, 80),
      status: LogStatus::Error(reason.to_owned()),
      rows: None,
      duration: chrono::Duration::zero(),
    }));
  }

  fn append_log_entry(&mut self, sql: &str, results: &color_eyre::eyre::Result<database::Rows>) {
    let (status, rows) = match results {
      Ok(rows) => {
        let count =
          if rows.rows.is_empty() { rows.rows_affected } else { Some(rows.rows.len() as u64) };
        (LogStatus::Ok, count)
      },
      Err(error) => (LogStatus::Error(format!("{error:#}")), None),
    };
    self.state.execution_log.push(ExecutionLogLine::Entry(ExecutionLogEntry {
      timestamp: chrono::Local::now(),
      sql_preview: crate::sql_script::preview_sql(sql, 80),
      status,
      rows,
      duration: self.log_duration(),
    }));
  }

  fn log_console_cap(&mut self, action_tx: &mpsc::UnboundedSender<Action>) {
    self
      .state
      .execution_log
      .push(ExecutionLogLine::Separator(crate::components::editor::CONSOLE_CAP_MESSAGE.to_owned()));
    let _ = action_tx.send(Action::ShowDataOutput);
  }

  fn set_focus(&mut self, focus: Focus) {
    self.state.focus = focus;
    if focus != Focus::PopUp {
      self.popup = None;
      self.help_open = false;
      self.last_focused_component = focus;
    }
    if focus == Focus::Editor || focus == Focus::History || focus == Focus::Favorites {
      self.last_focused_tab = focus;
    }
  }

  fn set_popup(&mut self, popup: Box<dyn PopUp>) {
    self.popup = Some(popup);
    self.set_focus(Focus::PopUp);
  }

  fn keybinding_action(&mut self, key: KeyEvent) -> Option<&Action> {
    let captured = match self.state.focus {
      Focus::Menu => self.components.menu.captures_key(key),
      Focus::Favorites => self.components.favorites.captures_key(key),
      Focus::Editor => self.components.editor.captures_key(key),
      Focus::PopUp => self.popup.as_ref().is_some_and(|popup| popup.captures_key(key)),
      _ => false,
    };
    if captured {
      self.last_tick_key_events.clear();
      return None;
    }

    let keymap = self.config.keybindings.get(&self.state.focus)?;
    if let Some(action) = keymap.get(&vec![key]) {
      return Some(action);
    }
    if self.popup.is_some() {
      return None;
    }
    self.last_tick_key_events.push(key);
    keymap.get(&self.last_tick_key_events)
  }

  fn last_focused_tab(&mut self) {
    match self.last_focused_tab {
      Focus::Editor => self.set_focus(Focus::Editor),
      Focus::History => self.set_focus(Focus::History),
      Focus::Favorites => self.set_focus(Focus::Favorites),
      _ => {},
    }
  }

  fn query_tab_titles(&self) -> [String; 3] {
    query_tab_titles(|action, preferred_hint| {
      self
        .config
        .keybindings
        .hint_for_action(self.state.focus, action, preferred_hint)
        .map_or_else(String::new, |hint| format!(" {}", format_footer_key_hint(&hint)))
    })
  }

  fn resize_focused_section(&mut self, delta: i16) {
    match self.state.focus {
      Focus::Menu => {
        self.menu_width_percent = resized_percent(self.menu_width_percent, delta);
      },
      Focus::Editor | Focus::History | Focus::Favorites => {
        self.tabs_height_percent = resized_percent(self.tabs_height_percent, delta);
      },
      // the stored percentage is the upper section's share, so growing
      // the results pane means shrinking the stored value
      Focus::Data => {
        self.tabs_height_percent = resized_percent(self.tabs_height_percent, -delta);
      },
      Focus::PopUp => {},
    }
  }

  fn toggle_data_fullscreen(&mut self) {
    if self.menu_width_percent == MIN_SECTION_PERCENT
      && self.tabs_height_percent == MIN_SECTION_PERCENT
    {
      (self.menu_width_percent, self.tabs_height_percent) = self
        .data_fullscreen_restore
        .take()
        .unwrap_or((DEFAULT_MENU_WIDTH_PERCENT, DEFAULT_TABS_HEIGHT_PERCENT));
    } else {
      self.data_fullscreen_restore = Some((self.menu_width_percent, self.tabs_height_percent));
      self.menu_width_percent = MIN_SECTION_PERCENT;
      self.tabs_height_percent = MIN_SECTION_PERCENT;
    }
  }

  fn focus_menu(&mut self) {
    self.schema_hidden = false;
    self.set_focus(Focus::Menu);
  }

  fn toggle_schema(&mut self) {
    if self.schema_hidden {
      self.schema_hidden = false;
      self.set_focus(Focus::Menu);
    } else {
      self.schema_hidden = true;
      if self.state.focus == Focus::Menu {
        self.last_focused_tab();
      }
    }
  }

  fn cycle_focus_forwards(&mut self) {
    match self.state.focus {
      Focus::Menu => self.set_focus(Focus::Editor),
      Focus::Editor => self.set_focus(Focus::Data),
      Focus::Data => self.set_focus(Focus::History),
      Focus::History => self.set_focus(Focus::Favorites),
      Focus::Favorites => {
        if self.schema_hidden {
          self.set_focus(Focus::Editor);
        } else {
          self.set_focus(Focus::Menu);
        }
      },
      Focus::PopUp => {},
    }
  }

  fn cycle_focus_backwards(&mut self) {
    match self.state.focus {
      Focus::History => self.set_focus(Focus::Data),
      Focus::Data => self.set_focus(Focus::Editor),
      Focus::Editor => {
        if self.schema_hidden {
          self.set_focus(Focus::Favorites);
        } else {
          self.set_focus(Focus::Menu);
        }
      },
      Focus::Menu => self.set_focus(Focus::Favorites),
      Focus::Favorites => self.set_focus(Focus::History),
      Focus::PopUp => {},
    }
  }

  fn last_focused_component(&mut self) {
    match self.last_focused_component {
      Focus::Menu => self.set_focus(Focus::Menu),
      Focus::Editor => self.set_focus(Focus::Editor),
      Focus::Data => self.set_focus(Focus::Data),
      Focus::History => self.set_focus(Focus::History),
      Focus::Favorites => self.set_focus(Focus::Favorites),
      Focus::PopUp => {},
    }
  }

  fn restore_pending_connection_form(&mut self) {
    let Some(pending) = self.pending_connection_test.take() else {
      return;
    };
    self.set_popup(Box::new(ConnectionForm::with_original(
      pending.draft,
      pending.original_name,
      self.profile_names(),
      self.state.connection_name.clone(),
    )));
  }

  fn dismiss_password_prompt(&mut self) {
    if self.pending_connection_test.is_some() {
      self.restore_pending_connection_form();
    } else {
      self.last_focused_component();
    }
  }

  fn dispatch_from_palette(
    &mut self,
    action: Action,
    action_tx: &mpsc::UnboundedSender<Action>,
  ) -> Result<()> {
    self.last_focused_component();
    if !matches!(action, Action::ShowCommandPalette) {
      action_tx.send(action)?;
    }
    Ok(())
  }

  fn switch_preflight(&self, name: &str) -> SwitchPreflight {
    if self.state.connection_name.as_deref() == Some(name) {
      SwitchPreflight::NoOp
    } else if self.state.query_task_running {
      SwitchPreflight::Busy
    } else {
      SwitchPreflight::Ready
    }
  }

  fn start_connection_switch(&mut self, name: &str) -> Option<PreparedSwitch> {
    match self.switch_preflight(name) {
      SwitchPreflight::NoOp => None,
      SwitchPreflight::Busy => {
        self.set_data_state(Some(Err(eyre!(BUSY_SWITCH_MESSAGE))), None);
        None
      },
      SwitchPreflight::Ready => match self.prepare_connection_switch(name) {
        Err(error) => {
          self.set_data_state(Some(Err(error)), None);
          None
        },
        Ok(prepared) => Some(prepared),
      },
    }
  }

  fn prepare_connection_switch(&self, name: &str) -> Result<PreparedSwitch> {
    let conn = self.config.db.get(name).ok_or_else(|| eyre!("Unknown connection '{name}'"))?;
    match &conn.connection {
      ConnectionString::Raw { .. } => {
        let (driver, cli) = connection_cli(&self.config, name, None)?;
        Ok(PreparedSwitch::Ready { driver, cli })
      },
      ConnectionString::Structured { details } => {
        match try_get_password(name, &details.username)? {
          Some(password) => {
            let (driver, cli) = connection_cli(&self.config, name, Some(&password))?;
            Ok(PreparedSwitch::Ready { driver, cli })
          },
          None => Ok(PreparedSwitch::NeedPassword {
            name: name.to_owned(),
            username: details.username.clone(),
          }),
        }
      },
    }
  }

  fn overlay_message(&mut self, message: impl std::fmt::Display) {
    self.set_data_state(Some(Err(eyre!("{message}"))), None);
  }

  fn profile_names(&self) -> Vec<String> {
    let mut names: Vec<String> = self.config.db.keys().cloned().collect();
    names.sort();
    names
  }

  fn refresh_menu_config(&mut self) -> Result<()> {
    self.components.menu.register_config_handler(self.config.clone())
  }

  fn open_new_connection(&mut self) {
    self.set_popup(Box::new(ConnectionForm::new(
      self.profile_names(),
      self.state.connection_name.clone(),
    )));
  }

  fn open_edit_connection(&mut self) {
    let Some(name) = self.components.menu.focused_connection_name() else {
      return;
    };
    let Some(conn) = self.config.db.get(&name) else {
      self.overlay_message(format!("Unknown connection '{name}'"));
      return;
    };
    match ConnectionDraft::from_named(&name, conn) {
      Some(draft) => {
        self.set_popup(Box::new(ConnectionForm::edit(
          draft,
          self.profile_names(),
          self.state.connection_name.clone(),
        )));
      },
      None => self.overlay_message(RAW_CONNECTION_MESSAGE),
    }
  }

  fn start_named_test(&mut self, name: &str) -> Option<PreparedTest> {
    self.pending_connection_test = None;
    let Some(conn) = self.config.db.get(name) else {
      self.overlay_message(format!("Unknown connection '{name}'"));
      return None;
    };
    match &conn.connection {
      ConnectionString::Raw { .. } => match connection_cli(&self.config, name, None) {
        Ok((driver, cli)) => Some(PreparedTest::Ready { driver, cli, name: name.to_owned() }),
        Err(error) => {
          self.overlay_message(error);
          None
        },
      },
      ConnectionString::Structured { details } => match try_get_password(name, &details.username) {
        Ok(Some(password)) => match connection_cli(&self.config, name, Some(&password)) {
          Ok((driver, cli)) => Some(PreparedTest::Ready { driver, cli, name: name.to_owned() }),
          Err(error) => {
            self.overlay_message(error);
            None
          },
        },
        Ok(None) => Some(PreparedTest::NeedPassword {
          name: name.to_owned(),
          username: details.username.clone(),
        }),
        Err(error) => {
          self.overlay_message(error);
          None
        },
      },
    }
  }

  fn start_draft_test(
    &mut self,
    original_name: Option<String>,
    draft: ConnectionDraft,
  ) -> Option<PreparedTest> {
    self.pending_connection_test = None;
    match try_get_password(&draft.name, &draft.username) {
      Ok(Some(password)) => match connection_cli_from_draft(&draft, Some(&password)) {
        Ok((driver, cli)) => Some(PreparedTest::Ready { driver, cli, name: draft.name.clone() }),
        Err(error) => {
          self.overlay_message(error);
          None
        },
      },
      Ok(None) => {
        self.pending_connection_test =
          Some(PendingConnectionForm { original_name, draft: draft.clone() });
        Some(PreparedTest::NeedPassword { name: draft.name.clone(), username: draft.username })
      },
      Err(error) => {
        self.overlay_message(error);
        None
      },
    }
  }

  fn save_tested_password(&self, name: &str, username: &str, password: &Password) {
    if let Err(error) = save_password(name, username, password) {
      log::error!("could not save connection password: {error:#}");
    }
  }

  fn copy_password_on_rename(&self, original_name: Option<&str>, draft: &ConnectionDraft) {
    let Some(old_name) = original_name else {
      return;
    };
    let Some(old_conn) = self.config.db.get(old_name) else {
      return;
    };
    let ConnectionString::Structured { details } = &old_conn.connection else {
      return;
    };
    if old_name == draft.name && details.username == draft.username {
      return;
    }
    match try_get_password(old_name, &details.username) {
      Ok(Some(password)) => self.save_tested_password(&draft.name, &draft.username, &password),
      Ok(None) => {},
      Err(error) => log::error!("could not read connection password: {error:#}"),
    }
  }

  fn save_connection_draft(
    &mut self,
    original_name: Option<String>,
    draft: ConnectionDraft,
  ) -> Result<()> {
    match persist_db_connection(original_name.as_deref(), &draft) {
      Err(error) => {
        self.overlay_message(error);
        self.set_popup(Box::new(ConnectionForm::with_original(
          draft,
          original_name,
          self.profile_names(),
          self.state.connection_name.clone(),
        )));
      },
      Ok(_) => {
        self.copy_password_on_rename(original_name.as_deref(), &draft);
        self.config.apply_connection_draft(original_name.as_deref(), &draft);
        self.refresh_menu_config()?;
        self.focus_menu();
        self.components.menu.focus_connections(Some(&draft.name));
      },
    }
    Ok(())
  }

  fn delete_named_connection(&mut self, name: &str) -> Result<()> {
    if self.state.connection_name.as_deref() == Some(name) {
      self.overlay_message("Switch away before deleting this connection.");
      return Ok(());
    }
    match persist_db_delete(name) {
      Err(error) => self.overlay_message(error),
      Ok(_) => {
        self.config.remove_named_connection(name);
        self.refresh_menu_config()?;
        self.last_focused_component();
      },
    }
    Ok(())
  }

  async fn complete_connection_test(
    &mut self,
    driver: Driver,
    cli: Cli,
    name: String,
    persist: Option<(&str, &Password)>,
  ) -> Result<()> {
    let mut candidate = database_for_driver(driver);
    match candidate.init(cli).await {
      Err(error) => self.overlay_message(error),
      Ok(_) => {
        if let Some((username, password)) = persist {
          self.save_tested_password(&name, username, password);
        }
        self.overlay_message(format!("{CONNECTED_TO_PREFIX}{name}."));
      },
    }
    Ok(())
  }

  fn focus_named_connections(&mut self) {
    if self.config.db.is_empty() {
      self.open_new_connection();
      return;
    }
    self.focus_menu();
    self.components.menu.focus_connections(self.state.connection_name.as_deref());
  }

  fn report_switch_failure(&mut self, error: color_eyre::eyre::Report) {
    self.set_data_state(Some(Err(error)), None);
    self.set_focus(Focus::Menu);
  }

  fn save_switch_password(&self, name: &str, password: &Password) {
    let Some(conn) = self.config.db.get(name) else {
      return;
    };
    let ConnectionString::Structured { details } = &conn.connection else {
      return;
    };
    if let Err(error) = save_password(name, &details.username, password) {
      log::error!("could not save connection password: {error:#}");
    }
  }

  async fn complete_connection_switch(
    &mut self,
    database: &mut Box<dyn Database>,
    tui: &mut tui::Tui,
    action_tx: &mpsc::UnboundedSender<Action>,
    pending: PendingSwitch<'_>,
  ) -> Result<()> {
    let mut candidate = database_for_driver(pending.driver);
    match candidate.init(pending.cli).await {
      Err(error) => {
        self.report_switch_failure(error);
      },
      Ok(_) => {
        if let Some(password) = pending.persist_password {
          self.save_switch_password(&pending.name, password);
        }
        *database = candidate;
        self.apply_successful_switch(pending.driver, pending.name, database.builtin_functions());
        tui.set_title(format!("rainfrog({})", self.state.connection_label))?;
        action_tx.send(Action::LoadMenu)?;
      },
    }
    Ok(())
  }

  fn apply_successful_switch(&mut self, driver: Driver, name: String, builtins: &[&str]) {
    self.state.driver = driver;
    self.state.connection_name = Some(name.clone());
    self.state.connection_label = name.clone();
    self.completion.cancel_all();
    self.completion.set_builtin_functions(builtins);
    self.components.data.clear_result_tabs();
    self.state.execution_log.clear();
    self.set_focus(Focus::Menu);
    self.components.menu.focus_connections(Some(&name));
  }

  pub async fn run(&mut self, driver: Driver, args: Cli) -> Result<()> {
    self.state.driver = driver;
    let mut database: Box<dyn Database> = database_for_driver(driver);
    self.completion.set_builtin_functions(database.builtin_functions());
    let default_title = database.init(args.clone()).await?;
    let terminal_title = args.connection_name.clone().unwrap_or(default_title);
    self.state.connection_name = args.connection_name.clone();
    self.state.connection_label = terminal_title.clone();
    tracing::Span::current().record("conn", terminal_title.as_str());
    let (action_tx, mut action_rx) = mpsc::unbounded_channel();
    log::info!("driver: {driver:?}, connection: {terminal_title}");

    let mut tui = tui::Tui::new()?
      .mouse(self.mouse_mode_override.or(self.config.settings.mouse_mode))
      .title(Some(format!("rainfrog({})", terminal_title)));
    tui.enter()?;

    #[allow(unused_mut)]
    #[cfg(feature = "arboard")]
    let mut clipboard = Clipboard::new();

    self.components.menu.register_action_handler(action_tx.clone())?;
    self.components.editor.register_action_handler(action_tx.clone())?;
    self.components.history.register_action_handler(action_tx.clone())?;
    self.components.data.register_action_handler(action_tx.clone())?;
    self.components.favorites.register_action_handler(action_tx.clone())?;

    self.components.menu.register_config_handler(self.config.clone())?;
    self.components.editor.register_config_handler(self.config.clone())?;
    self.components.history.register_config_handler(self.config.clone())?;
    self.components.data.register_config_handler(self.config.clone())?;
    self.components.favorites.register_config_handler(self.config.clone())?;

    let size = tui.size()?;
    self.components.menu.init(Rect { width: size.width, height: size.height, x: 0, y: 0 })?;
    self.components.editor.init(Rect { width: size.width, height: size.height, x: 0, y: 0 })?;
    self.components.history.init(Rect { width: size.width, height: size.height, x: 0, y: 0 })?;
    self.components.data.init(Rect { width: size.width, height: size.height, x: 0, y: 0 })?;
    self.components.favorites.init(Rect { width: size.width, height: size.height, x: 0, y: 0 })?;

    action_tx.send(Action::LoadMenu)?;

    loop {
      self.completion.poll(
        std::time::Duration::from_millis(
          self.config.settings.autocomplete_debounce_ms.unwrap_or(100),
        ),
        self.config.settings.autocomplete_trigger_len.unwrap_or(1),
      );
      self.completion.start_missing_columns(database.as_ref())?;
      for event in self.completion.poll_database().await {
        match event {
          CompletionDatabaseEvent::MenuLoadFinished(result) => {
            self.components.menu.set_table_list(Some(result));
          },
        }
      }
      if self.popup.is_some() {
        self.set_focus(Focus::PopUp);
      }
      match database.get_query_results().await? {
        DbTaskResult::Finished(results) => {
          let statement_type = results.data_statement_type();
          let sql = self.last_submitted_sql.clone();
          self.append_log_entry(&sql, &results.results);
          self.set_data_state_from_sql(Some(results.results), statement_type, &sql);
          self.state.last_query_end = Some(chrono::Utc::now());
          self.state.query_task_running = false;
          self.state.script_progress = None;
          let _ = action_tx.send(Action::ShowDataResults);
        },
        DbTaskResult::ScriptProgress(progress) => {
          self.apply_script_progress(progress, &action_tx);
        },
        DbTaskResult::ConfirmTx(rows_affected, statement, display_statement) => {
          self.state.last_query_end = Some(chrono::Utc::now());
          self.set_popup(Box::new(ConfirmTx::new(rows_affected, statement, display_statement)));
          self.state.query_task_running = true;
        },
        DbTaskResult::Pending => {
          self.state.query_task_running = true;
        },
        DbTaskResult::NoTask => {
          self.state.query_task_running = false;
        },
      }
      if let Some(e) = tui.next().await {
        let mut event_consumed = false;
        match e {
          tui::Event::Quit => action_tx.send(Action::Quit)?,
          tui::Event::Tick => action_tx.send(Action::Tick)?,
          tui::Event::Render => action_tx.send(Action::Render)?,
          tui::Event::Resize(x, y) => action_tx.send(Action::Resize(x, y))?,
          tui::Event::Mouse(event) => self.last_frame_mouse_event = Some(event),
          tui::Event::Paste(ref text) => {
            if let Some(popup) = &mut self.popup {
              popup.handle_paste_events(text, &mut self.state)?;
              event_consumed = true;
            }
          },
          tui::Event::Key(key) => {
            if let Some(action) = self.keybinding_action(key).cloned() {
              if self.state.focus == Focus::Editor {
                self.components.editor.commit_search_keep_cursor();
              }
              log::info!("Got action: {action:?}");
              action_tx.send(action)?;
              event_consumed = true;
            } else if let Some(popup) = &mut self.popup
              && self.config.keybindings.contains_key(&self.state.focus)
            {
              // popup captures all inputs. Overlay leaves the popup open;
              // other payloads replace it or dismiss it.
              let payload = popup.handle_key_events(key, &mut self.state)?;
              match payload {
                Some(PopUpPayload::SetDataTable(result, statement)) => {
                  self.set_data_state(result, statement);
                  self.set_focus(Focus::Editor);
                },
                Some(PopUpPayload::ConfirmQuery(query)) => {
                  action_tx.send(Action::Query(vec![query], true, false))?;
                  self.set_focus(Focus::Editor);
                },
                Some(PopUpPayload::ConfirmBypass(query)) => {
                  action_tx.send(Action::Query(vec![query], true, true))?;
                  self.set_focus(Focus::Editor);
                },
                Some(PopUpPayload::SubmitQuery { query, bypass, buffer, wrap }) => {
                  if buffer && wrap.is_none() {
                    let dialect = database::get_dialect(self.state.driver);
                    let statements = match crate::sql_script::split_script(&query, dialect.as_ref())
                    {
                      Ok(stmts) if !stmts.is_empty() => {
                        stmts.into_iter().map(|stmt| stmt.source).collect()
                      },
                      _ => vec![query],
                    };
                    action_tx.send(crate::parameters::action_for_script(
                      statements,
                      bypass,
                      self.state.driver,
                    ))?;
                    self.set_focus(Focus::Editor);
                  } else {
                    match wrap {
                      None => {
                        action_tx.send(crate::parameters::action_for_single_query(
                          vec![query],
                          bypass,
                          self.state.driver,
                        ))?;
                      },
                      Some(mode) => match wrap_explain(
                        &query,
                        self.state.driver,
                        matches!(mode, ExplainWrapMode::Analyze),
                      ) {
                        ExplainWrap::Sql(sql) => {
                          action_tx.send(Action::Query(vec![sql], false, bypass))?;
                        },
                        ExplainWrap::Unsupported(reason) => {
                          self.log_explain_unsupported(&query, reason);
                          action_tx.send(Action::ShowDataOutput)?;
                        },
                      },
                    }
                    self.set_focus(Focus::Editor);
                  }
                },
                Some(PopUpPayload::SubmitParameters { statements, values, bypass, script }) => {
                  self.last_parameter_values.extend(values);
                  if script {
                    action_tx.send(Action::QueryScript { statements, confirmed: false, bypass })?;
                  } else {
                    action_tx.send(Action::Query(statements, false, bypass))?;
                  }
                  self.set_focus(Focus::Editor);
                },
                Some(PopUpPayload::ConfirmScript { statements, bypass }) => {
                  action_tx.send(Action::QueryScript { statements, confirmed: true, bypass })?;
                  self.set_focus(Focus::Editor);
                },
                Some(PopUpPayload::ChooseExport { format, row_count, headers }) => {
                  if crate::export::export_needs_confirm(row_count) {
                    self.set_popup(Box::new(ConfirmExport::new(row_count, format, headers)));
                  } else {
                    action_tx.send(Action::ExportData(format, headers))?;
                    self.set_popup(Box::new(Exporting::new()));
                  }
                },
                Some(PopUpPayload::ConfirmExport { confirmed, format, headers }) => {
                  if confirmed {
                    action_tx.send(Action::ExportData(format, headers))?;
                    self.set_popup(Box::new(Exporting::new()));
                  } else {
                    self.set_focus(Focus::Data);
                  }
                },
                Some(PopUpPayload::ConfirmYank(confirmed)) => {
                  if confirmed {
                    action_tx.send(Action::YankAll)?;
                  } else {
                    self.set_focus(Focus::Data);
                  }
                },
                Some(PopUpPayload::SwitchWithPassword { name, password, save }) => {
                  match connection_cli(&self.config, &name, Some(&password)) {
                    Err(error) => {
                      self.report_switch_failure(error);
                    },
                    Ok((driver, cli)) => {
                      self
                        .complete_connection_switch(
                          &mut database,
                          &mut tui,
                          &action_tx,
                          PendingSwitch {
                            driver,
                            cli,
                            name,
                            persist_password: save.then_some(&password),
                          },
                        )
                        .await?;
                    },
                  }
                },
                Some(PopUpPayload::TestWithPassword { name, password, save }) => {
                  let pending = self.pending_connection_test.clone();
                  let username =
                    pending.as_ref().map(|pending| pending.draft.username.clone()).or_else(|| {
                      self.config.db.get(&name).and_then(|conn| match &conn.connection {
                        ConnectionString::Structured { details } => Some(details.username.clone()),
                        ConnectionString::Raw { .. } => None,
                      })
                    });
                  let built = if let Some(ref pending) = pending {
                    connection_cli_from_draft(&pending.draft, Some(&password))
                  } else {
                    connection_cli(&self.config, &name, Some(&password))
                  };
                  match built {
                    Err(error) => self.overlay_message(error),
                    Ok((driver, cli)) => {
                      let persist_pair = if save {
                        username.as_deref().map(|username| (username, &password))
                      } else {
                        None
                      };
                      self.complete_connection_test(driver, cli, name, persist_pair).await?;
                    },
                  }
                  self.dismiss_password_prompt();
                },
                Some(PopUpPayload::Overlay(message)) => {
                  self.overlay_message(message);
                },
                Some(PopUpPayload::SaveConnection { original_name, draft }) => {
                  self.save_connection_draft(original_name, draft)?;
                },
                Some(PopUpPayload::TestConnectionForm { original_name, draft }) => {
                  match self.start_draft_test(original_name, draft) {
                    None => {},
                    Some(PreparedTest::NeedPassword { name, username }) => {
                      self.set_popup(Box::new(PasswordPrompt::for_test(name, username)));
                    },
                    Some(PreparedTest::Ready { driver, cli, name }) => {
                      self.complete_connection_test(driver, cli, name, None).await?;
                    },
                  }
                },
                Some(PopUpPayload::DeleteConnection { name }) => {
                  self.delete_named_connection(&name)?;
                },
                Some(PopUpPayload::Cancel) => {
                  self.dismiss_password_prompt();
                },
                Some(PopUpPayload::Dispatch(action)) => {
                  self.dispatch_from_palette(action, &action_tx)?;
                },
                Some(PopUpPayload::NamedFavorite(name, query_lines)) => {
                  self.state.favorites.add_entry(name, query_lines);
                  self.set_focus(Focus::Editor);
                },
                Some(PopUpPayload::SelectConsole(index)) => {
                  action_tx.send(Action::SelectConsole(index))?;
                  self.set_focus(Focus::Editor);
                },
                Some(PopUpPayload::NewConsole) => {
                  action_tx.send(Action::NewConsole)?;
                  self.set_focus(Focus::Editor);
                },
                Some(PopUpPayload::CloseConsole(index)) => {
                  action_tx.send(Action::CloseConsole(index))?;
                  self.set_focus(Focus::Editor);
                },
                Some(PopUpPayload::RenameConsole { index, current_name, names }) => {
                  self.set_popup(Box::new(RenameConsole::new(index, current_name, names)));
                },
                Some(PopUpPayload::RenamedConsole { index, name }) => {
                  action_tx.send(Action::RenameConsole { index, name })?;
                  self.set_focus(Focus::Editor);
                },
                Some(PopUpPayload::ConsoleCapReached) => {
                  self.log_console_cap(&action_tx);
                },
                Some(PopUpPayload::CommitTx) => {
                  let response = database.commit_tx().await?;
                  self.state.last_query_end = Some(chrono::Utc::now());
                  if let Some(results) = response {
                    let statement_type = results.data_statement_type();
                    let sql = self.last_submitted_sql.clone();
                    self.set_data_state_from_sql(Some(results.results), statement_type, &sql);
                    self.set_focus(Focus::Editor);
                  }
                },
                Some(PopUpPayload::RollbackTx) => {
                  database.rollback_tx().await?;
                  self.state.last_query_end = Some(chrono::Utc::now());
                  self.set_data_state(
                    Some(Ok(Rows { headers: vec![], rows: vec![], rows_affected: None })),
                    Some(Statement::Rollback { chain: false, savepoint: None }),
                  );
                  self.set_focus(Focus::Editor);
                },
                None => {},
              }
              event_consumed = true;
            }
          },
          _ => {},
        }
        if !event_consumed {
          for i in ComponentImpls::iter() {
            let action = match i {
              ComponentImpls::Menu => self.components.menu.handle_events(
                Some(e.clone()),
                self.last_tick_key_events.clone(),
                &self.state,
              )?,
              ComponentImpls::Editor => self.components.editor.handle_events(
                Some(e.clone()),
                self.last_tick_key_events.clone(),
                &self.state,
              )?,
              ComponentImpls::History => self.components.history.handle_events(
                Some(e.clone()),
                self.last_tick_key_events.clone(),
                &self.state,
              )?,
              ComponentImpls::Data => self.components.data.handle_events(
                Some(e.clone()),
                self.last_tick_key_events.clone(),
                &self.state,
              )?,
              ComponentImpls::Favorites => self.components.favorites.handle_events(
                Some(e.clone()),
                self.last_tick_key_events.clone(),
                &self.state,
              )?,
            };
            if let Some(action) = action {
              action_tx.send(action)?;
            }
          }
        }
      }

      while let Ok(action) = action_rx.try_recv() {
        if action != Action::Tick && action != Action::Render {
          log::debug!("{action:?}");
        }
        let action_consumed = false;
        match &action {
          Action::NoOp => {},
          Action::Tick => {
            self.last_tick_key_events.drain(..);
          },
          Action::Quit => self.should_quit = true,
          Action::Resize(w, h) => {
            tui.resize(Rect::new(0, 0, *w, *h))?;
            tui.draw(|f| {
              self.draw_layout(f, action_tx.clone()).expect("Couldn't draw layout");
            })?;
          },
          Action::Render => {
            tui.draw(|f| {
              self.draw_layout(f, action_tx.clone()).expect("Couldn't draw layout");
            })?;
            self.last_frame_mouse_event = None;
          },
          Action::FocusMenu => self.focus_menu(),
          Action::FocusEditor => self.set_focus(Focus::Editor),
          Action::FocusData => self.set_focus(Focus::Data),
          Action::FocusHistory => self.set_focus(Focus::History),
          Action::FocusFavorites => self.set_focus(Focus::Favorites),
          Action::FocusConnections => self.focus_named_connections(),
          Action::CycleFocusForwards => self.cycle_focus_forwards(),
          Action::CycleFocusBackwards => self.cycle_focus_backwards(),
          Action::IncreaseSectionSize => {
            self.resize_focused_section(SECTION_RESIZE_STEP);
          },
          Action::DecreaseSectionSize => {
            self.resize_focused_section(-SECTION_RESIZE_STEP);
          },
          Action::ToggleDataFullscreen => {
            self.toggle_data_fullscreen();
          },
          Action::ToggleSchema => self.toggle_schema(),
          Action::LoadMenu => {
            self.components.menu.set_table_list(None);
            self.completion.start_menu_load(database.as_ref())?;
          },
          Action::SwitchConnection(name) => match self.start_connection_switch(name) {
            None => {},
            Some(PreparedSwitch::NeedPassword { name, username }) => {
              self.set_popup(Box::new(PasswordPrompt::new(name, username)));
            },
            Some(PreparedSwitch::Ready { driver, cli }) => {
              self
                .complete_connection_switch(
                  &mut database,
                  &mut tui,
                  &action_tx,
                  PendingSwitch { driver, cli, name: name.clone(), persist_password: None },
                )
                .await?;
            },
          },
          Action::NewConnection => self.open_new_connection(),
          Action::EditConnection => self.open_edit_connection(),
          Action::TestConnection => {
            if let Some(name) = self.components.menu.focused_connection_name() {
              match self.start_named_test(&name) {
                None => {},
                Some(PreparedTest::NeedPassword { name, username }) => {
                  self.set_popup(Box::new(PasswordPrompt::for_test(name, username)));
                },
                Some(PreparedTest::Ready { driver, cli, name }) => {
                  self.complete_connection_test(driver, cli, name, None).await?;
                },
              }
            }
          },
          Action::RequestFormatQuery { lines, generation } => {
            self.format_generation = Some(*generation);
            let sql = lines.join("\n");
            let cfg = self.config.formatter.clone();
            let driver = self.state.driver;
            let generation = *generation;
            let tx = action_tx.clone();
            tokio::spawn(async move {
              match formatter::format_query(sql, cfg, driver).await {
                Ok(formatted) => {
                  let _ = tx.send(Action::ApplyFormattedQuery {
                    lines: formatter::query_lines(&formatted),
                    generation,
                  });
                },
                Err(error) => {
                  log::error!("format query failed: {error:#}");
                  let _ = tx
                    .send(Action::FormatQueryFailed { message: format!("{error:#}"), generation });
                },
              }
            });
          },
          Action::ApplyFormattedQuery { .. } => {
            // Do not clear format_generation here. Editor may emit
            // FormatQueryFailed in this same cycle on snapshot mismatch.
          },
          Action::FormatQueryFailed { message, generation }
            if self.format_generation == Some(*generation) =>
          {
            self.set_data_state(Some(Err(eyre!("Failed to format query: {message}"))), None);
            self.format_generation = None;
          },
          Action::QueryToEditor(_) => {
            self.format_generation = None;
          },
          Action::EditQueryExternally(lines) => {
            let query = lines.join("\n");
            tui.exit()?;
            let edit_result = external_editor::edit_query(query).await;
            let resume_result = tui.enter();
            resume_result?;

            match edit_result {
              Ok(edited) => {
                action_tx.send(Action::QueryToEditor(external_editor::query_lines(&edited)))?;
              },
              Err(error) => {
                self.set_data_state(
                  Some(Err(error.wrap_err("Failed to edit query externally"))),
                  None,
                );
              },
            }
          },
          Action::ConsoleCapReached => {
            self.log_console_cap(&action_tx);
          },
          Action::ShowExecuteChooser { options, bypass, wrap } => {
            self.set_popup(Box::new(ExecuteChooser::new(options.clone(), *bypass, *wrap)));
          },
          Action::ExplainUnsupported { sql, reason } => {
            self.log_explain_unsupported(sql, reason);
            action_tx.send(Action::ShowDataOutput)?;
          },
          Action::ShowParameters { sql, bypass, script } => {
            self.set_popup(Box::new(Parameters::new(
              sql.clone(),
              self.state.driver,
              *bypass,
              *script,
              &self.last_parameter_values,
            )));
          },
          Action::OpenConsoleChooser { names, selected } => {
            self.set_popup(Box::new(ConsoleChooser::new(names.clone(), *selected)));
          },
          Action::Help => {
            if self.help_open {
              self.last_focused_component();
            } else if self.popup.is_none() {
              self.help_open = true;
              self.set_popup(Box::new(Help::new(self.last_focused_component, &self.config)));
            }
          },
          Action::ShowCommandPalette => {
            if self.popup.is_none() {
              self.set_popup(Box::new(CommandPalette::new(&self.config)));
            }
          },
          Action::ShowDataOutput | Action::ShowDataResults => {},
          Action::ClearExecutionLog => {
            self.state.execution_log.clear();
          },
          Action::QueryScript { statements, confirmed, bypass } => 'script_action: {
            if self.state.query_task_running {
              break 'script_action;
            }
            if statements.is_empty() {
              break 'script_action;
            }
            self.add_to_history(statements.clone());
            action_tx.send(Action::RecordConsoleLastRun(statements.join("\n")))?;
            if *bypass && !confirmed {
              self.set_popup(Box::new(ConfirmScript::new(
                statements.clone(),
                vec!["parser bypass".to_owned()],
                true,
              )));
              break 'script_action;
            }
            if !bypass && !confirmed {
              match database::script_confirm_types(statements, self.state.driver) {
                Ok((true, types)) => {
                  self.set_popup(Box::new(ConfirmScript::new(statements.clone(), types, *bypass)));
                  break 'script_action;
                },
                Ok((false, _)) => {},
                Err(e) => {
                  self.set_data_state(Some(Err(e)), None);
                  break 'script_action;
                },
              }
            }
            match database::script_execs(statements.clone(), *bypass, self.state.driver) {
              Ok(execs) => {
                self.state.execution_log.push(ExecutionLogLine::Separator(format!(
                  "--- buffer ({} statements) ---",
                  execs.len()
                )));
                self.script_added_result_tab = false;
                self.set_data_loading();
                let _ = action_tx.send(Action::ShowDataOutput);
                self.state.script_progress = Some((1, execs.len()));
                database.start_script(execs).await?;
                self.completion.queue_columns_for_text(statements.join("\n"));
                self.state.last_query_start = Some(chrono::Utc::now());
                self.state.last_query_end = None;
                self.statement_started_at = Some(chrono::Utc::now());
              },
              Err(e) => {
                self.set_data_state(Some(Err(e.into())), None);
              },
            }
          },
          Action::Query(query_lines, confirmed, bypass) => 'query_action: {
            if self.state.query_task_running {
              break 'query_action;
            }
            let query_string = query_lines.clone().join(" \n");
            if query_string.is_empty() {
              break 'query_action;
            }
            self.last_submitted_sql = query_string.clone();
            action_tx.send(Action::RecordConsoleLastRun(query_string.clone()))?;
            self.add_to_history(query_lines.clone());
            if *bypass && !confirmed {
              log::warn!("Bypassing parser");
              self.set_popup(Box::new(ConfirmBypass::new(query_string.clone())));
              break 'query_action;
            }
            let execution_info = match *bypass && *confirmed {
              true => Ok((ExecutionType::Normal, None)),
              false => {
                database::get_execution_type(query_string.clone(), *confirmed, self.state.driver)
              },
            };
            match execution_info {
              Ok((ExecutionType::Transaction, _)) => {
                self.set_data_loading();
                database.start_tx(query_string.clone()).await?;
                self.completion.queue_columns_for_text(query_string);
                self.state.last_query_start = Some(chrono::Utc::now());
                self.state.last_query_end = None;
                self.state.script_progress = None;
                self.statement_started_at = Some(chrono::Utc::now());
              },
              Ok((ExecutionType::Confirm, Some(statement_type))) => {
                self.set_popup(Box::new(ConfirmQuery::new(query_string.clone(), statement_type)));
              },
              Ok((ExecutionType::Normal, _)) => {
                self.set_data_loading();
                database.start_query(query_string.clone(), *bypass).await?;
                self.completion.queue_columns_for_text(query_string);
                self.state.last_query_start = Some(chrono::Utc::now());
                self.state.last_query_end = None;
                self.state.script_progress = None;
                self.statement_started_at = Some(chrono::Utc::now());
              },
              Err(e) => {
                self.set_data_state(Some(Err(e)), None);
              },
              _ => {
                self
                  .set_data_state(Some(Err(eyre!("Missing statement type but not bypass"))), None);
              },
            }
          },
          Action::AbortQuery => match database.abort_query().await {
            Ok(true) => {
              self.set_data_cancelled();
              self.state.last_query_end = Some(chrono::Utc::now());
              self.state.script_progress = None;
            },
            Ok(false) => {},
            Err(e) => {
              self.set_data_state(Some(Err(e)), None);
            },
          },
          Action::MenuPreview(preview_type, target) => {
            let preview_query = menu_preview_sql(database.as_ref(), preview_type, target);
            for next in menu_preview_actions(preview_query) {
              action_tx.send(next)?;
            }
          },
          Action::NavigateToObject => {
            match self.components.editor.object_at_cursor(self.state.driver) {
              Some(object) if self.components.menu.select_object(&object) => {
                self.set_focus(Focus::Menu);
              },
              Some(object) => {
                self.set_data_state(
                  Some(Err(eyre!("No schema object named '{}'.", object.display()))),
                  None,
                );
              },
              None => {
                self.set_data_state(Some(Err(eyre!("No schema object under the caret."))), None);
              },
            }
          },

          Action::RequestSaveFavorite(query_lines) => {
            self.set_popup(Box::new(NameFavorite::new(
              self.state.favorites.iter().map(|f| f.get_name().to_string()).collect(),
              query_lines.clone(),
            )));
          },
          Action::DeleteFavorite(name) => {
            self.state.favorites.delete_entry(name.clone());
          },
          Action::ClearHistory => {
            self.clear_history();
          },
          Action::CopyData(data) => {
            #[cfg(feature = "arboard")]
            {
              clipboard.as_mut().map_or_else(
                |e| {
                  log::error!("{e:?}");
                },
                |clipboard| {
                  clipboard.set_text(data).unwrap_or_else(|e| {
                    log::error!("{e:?}");
                  })
                },
              );
            }
            self.last_focused_component();
          },
          Action::RequestExportData(row_count) => {
            self.set_popup(Box::new(ExportChooser::new(*row_count)));
          },
          Action::ExportDataFinished => {
            self.set_focus(Focus::Data);
          },
          Action::RequestYankAll(row_count) => {
            self.set_popup(Box::new(ConfirmYank::new(*row_count)));
          },
          _ => {},
        }
        if !action_consumed {
          for i in ComponentImpls::iter() {
            let action = match i {
              ComponentImpls::Menu => self.components.menu.update(action.clone(), &self.state)?,
              ComponentImpls::Editor => {
                self.components.editor.update(action.clone(), &self.state)?
              },
              ComponentImpls::History => {
                self.components.history.update(action.clone(), &self.state)?
              },
              ComponentImpls::Data => self.components.data.update(action.clone(), &self.state)?,
              ComponentImpls::Favorites => {
                self.components.favorites.update(action.clone(), &self.state)?
              },
            };
            if let Some(action) = action {
              log::info!("{action:?}");
              action_tx.send(action)?;
            }
          }
        }
      }

      if self.last_frame_mouse_event.is_some() {
        tui.draw(|f| {
          self.draw_layout(f, action_tx.clone()).expect("Couldn't draw layout");
        })?;
      }
      if self.should_quit {
        self.completion.cancel_all();
        database.abort_query().await?;
        tui.stop()?;
        break;
      }
    }
    tui.exit()?;
    Ok(())
  }

  fn draw_layout(&mut self, f: &mut Frame, action_tx: mpsc::UnboundedSender<Action>) -> Result<()> {
    let hints_layout = Layout::default()
      .direction(Direction::Vertical)
      .constraints([Constraint::Fill(1), Constraint::Length(1)])
      .split(f.area());
    let content = hints_layout[0];
    let (menu_area, right_area) = if self.schema_hidden {
      (Rect::new(content.x, content.y, 0, content.height), content)
    } else {
      let root_layout = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
          Constraint::Percentage(self.menu_width_percent),
          Constraint::Percentage(100 - self.menu_width_percent),
        ])
        .split(content);
      (root_layout[0], root_layout[1])
    };
    let right_layout = Layout::default()
      .direction(Direction::Vertical)
      .constraints([
        Constraint::Percentage(self.tabs_height_percent),
        Constraint::Percentage(100 - self.tabs_height_percent),
      ])
      .split(right_area);
    let tabs_layout = Layout::default()
      .direction(Direction::Vertical)
      .constraints([Constraint::Length(1), Constraint::Fill(1)])
      .split(right_layout[0]);

    if let Some(event) = self.last_frame_mouse_event
      && self.popup.is_none()
      && event.kind != MouseEventKind::Moved
      && !matches!(event.kind, MouseEventKind::Down(_))
    {
      let position = Position::new(event.column, event.row);
      let menu_target = menu_area;
      let tabs_target = tabs_layout[0];
      let tab_content_target = tabs_layout[1];
      let data_target = right_layout[1];
      if !self.schema_hidden && menu_target.contains(position) {
        self.set_focus(Focus::Menu);
      } else if data_target.contains(position) {
        self.set_focus(Focus::Data);
      } else if tab_content_target.contains(position) {
        self.last_focused_tab();
      } else if tabs_target.contains(position) {
        if matches!(event.kind, MouseEventKind::Up(_)) {
          let titles = self.query_tab_titles();
          if let Some(tab) = query_tab_at(tabs_target, &titles, event.column) {
            self.set_focus(tab);
          }
        }
        self.last_frame_mouse_event = None;
      }
    }
    let tabs = Tabs::new(self.query_tab_titles())
      .highlight_style(Style::new().fg(self.state.focus.tab_color(&self.state.theme)).reversed())
      .select(self.last_focused_tab.tab_index())
      .padding(QUERY_TAB_PADDING_LEFT, QUERY_TAB_PADDING_RIGHT)
      .divider(QUERY_TAB_DIVIDER);

    let state = &self.state;

    f.render_widget(tabs, tabs_layout[0]);
    f.render_widget(Clear, tabs_layout[1]);

    match self.last_focused_tab {
      Focus::Editor => {
        self.components.editor.draw(f, tabs_layout[1], state).unwrap();
      },
      Focus::History => {
        self.components.history.draw(f, tabs_layout[1], state).unwrap();
      },
      Focus::Favorites => {
        self.components.favorites.draw(f, tabs_layout[1], state).unwrap();
      },
      Focus::Menu | Focus::Data | Focus::PopUp => (),
    };

    if !self.schema_hidden {
      self.components.menu.draw(f, menu_area, state).unwrap();
    }
    self.components.data.draw(f, right_layout[1], state).unwrap();
    self.render_hints(f, hints_layout[1]);

    if let Some(popup) = &self.popup {
      self.render_popup(f, popup.as_ref());
    }
    Ok(())
  }

  fn render_hints(&self, frame: &mut Frame, area: Rect) {
    let status = match self.state.focus {
      Focus::Editor => self.components.editor.footer_status(&self.state),
      Focus::Menu => self.components.menu.footer_status(&self.state),
      Focus::History => self.components.history.footer_status(&self.state),
      Focus::Data => self.components.data.footer_status(&self.state),
      Focus::Favorites => self.components.favorites.footer_status(&self.state),
      Focus::PopUp => None,
    };
    let duration = finished_query_duration(&self.state).map(format_duration);
    let left = compose_left(&self.state.connection_label, status.as_deref(), duration.as_deref());
    let result_tab_count =
      if self.state.focus == Focus::Data { self.components.data.result_tab_count() } else { 0 };
    let search_prompt = if self.state.focus == Focus::Editor {
      self.components.editor.search_prompt_text()
    } else {
      None
    };
    let (_, actions) = footer_help_parts(
      &self.config,
      self.state.focus,
      self.state.query_task_running,
      &self.state.connection_label,
      status.as_deref(),
      result_tab_count,
      search_prompt,
    );
    let (show_left, actions, fallback) = fit_footer(&left, actions, area.width as usize);
    let mut spans = Vec::new();
    if show_left {
      spans.extend(footer_left_spans(
        &self.state.connection_label,
        status.as_deref(),
        duration.as_deref(),
        self.state.focus,
        &self.state.theme,
      ));
      if !spans.is_empty() && !actions.is_empty() {
        spans.push(Span::raw(" │ "));
      }
    }
    if fallback.ends_with('…') && actions.len() <= 1 && !show_left {
      spans = vec![Span::raw(fallback)];
    } else {
      spans.extend(footer_action_spans(&actions, &self.state.theme));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
  }

  fn render_popup(&self, frame: &mut Frame, popup: &dyn PopUp) {
    let (width, _) = popup.area_percent();
    let area = center(frame.area(), Constraint::Percentage(width), popup.area_height());
    let block = Block::default()
      .borders(Borders::ALL)
      .border_style(popup.border_style(&self.state.theme))
      .style(Style::default().bg(self.state.theme.popup))
      .title(Line::from(popup.get_title()).centered())
      .padding(Padding::uniform(1));
    let cta_percent = popup.cta_percent();
    let layout = Layout::default()
      .constraints([Constraint::Percentage(cta_percent), Constraint::Percentage(100 - cta_percent)])
      .direction(Direction::Vertical)
      .split(block.inner(area));

    let popup_cta = Paragraph::new(popup.get_cta(&self.state))
      .wrap(Wrap { trim: false })
      .scroll((popup.scroll_offset(), 0));
    let popup_actions = Paragraph::new(Line::from(popup.get_actions_text(&self.state)).centered());
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    frame.render_widget(popup_cta, layout[0]);
    frame.render_widget(
      popup_actions,
      center(layout[1], Constraint::Fill(1), Constraint::Percentage(50)),
    );
  }
}

fn menu_preview_sql(
  database: &dyn Database,
  preview_type: &MenuPreview,
  target: &MenuTarget,
) -> String {
  match preview_type {
    MenuPreview::Rows => match target.kind {
      MenuItemKind::Function => {
        "select 'Row preview is not available for functions' as message".to_owned()
      },
      _ => database.preview_rows_query(target.schema.as_str(), target.name.as_str()),
    },
    MenuPreview::Columns => {
      database.preview_columns_query(target.schema.as_str(), target.name.as_str())
    },
    MenuPreview::Constraints => {
      database.preview_constraints_query(target.schema.as_str(), target.name.as_str())
    },
    MenuPreview::Indexes => {
      database.preview_indexes_query(target.schema.as_str(), target.name.as_str())
    },
    MenuPreview::Policies => {
      database.preview_policies_query(target.schema.as_str(), target.name.as_str())
    },
    MenuPreview::Definition => match target.kind {
      MenuItemKind::View { materialized } => database.preview_view_definition_query(
        target.schema.as_str(),
        target.name.as_str(),
        materialized,
      ),
      MenuItemKind::Function => {
        database.preview_function_definition_query(target.schema.as_str(), target.name.as_str())
      },
      MenuItemKind::Table => {
        database.preview_table_definition_query(target.schema.as_str(), target.name.as_str())
      },
    },
  }
}

/// Schema inspect runs into Results and stays on the menu. It must not replace
/// the query editor (`QueryToEditor` / `FocusEditor`).
fn menu_preview_actions(sql: String) -> Vec<Action> {
  vec![Action::FocusMenu, Action::Query(vec![sql], false, false)]
}

#[cfg(test)]
mod tests {
  use pretty_assertions::assert_eq;

  use super::*;
  use crate::components::app_state_with_focus;
  use crate::config::default_config_contents;
  use crate::database::{QueryResultsWithMetadata, ScriptProgress};
  use crossterm::event::KeyCode;

  fn test_app(focus: Focus) -> App {
    let (completion, completion_client) = CompletionCoordinator::new();
    App {
      components: Components {
        menu: Box::new(Menu::new()),
        editor: Box::new(Editor::with_completion_channels(completion_client)),
        history: Box::new(History::new()),
        data: Box::new(Data::new()),
        favorites: Box::new(Favorites::new()),
      },
      should_quit: false,
      mouse_mode_override: None,
      config: Config::default(),
      last_tick_key_events: Vec::new(),
      last_frame_mouse_event: None,
      state: app_state_with_focus(focus),
      last_focused_tab: Focus::Editor,
      last_focused_component: focus,
      popup: None,
      completion,
      menu_width_percent: DEFAULT_MENU_WIDTH_PERCENT,
      schema_hidden: false,
      tabs_height_percent: DEFAULT_TABS_HEIGHT_PERCENT,
      data_fullscreen_restore: None,
      format_generation: None,
      statement_started_at: None,
      last_submitted_sql: String::new(),
      help_open: false,
      script_added_result_tab: false,
      last_parameter_values: HashMap::new(),
      pending_connection_test: None,
    }
  }

  #[test]
  fn menu_preview_does_not_replace_the_query_editor() {
    let target =
      MenuTarget { schema: "public".into(), name: "users".into(), kind: MenuItemKind::Table };
    let sql = menu_preview_sql(&database::PostgresDriver::new(), &MenuPreview::Rows, &target);
    let actions = menu_preview_actions(sql.clone());
    assert!(actions.iter().all(|action| !matches!(action, Action::QueryToEditor(_))));
    assert!(!actions.iter().any(|action| matches!(action, Action::FocusEditor)));
    assert_eq!(actions, vec![Action::FocusMenu, Action::Query(vec![sql], false, false)]);

    let definition =
      menu_preview_sql(&database::PostgresDriver::new(), &MenuPreview::Definition, &target);
    assert!(definition.to_ascii_lowercase().contains("create table"));
    assert!(!definition.contains("only available for views"));
  }

  #[test]
  fn schema_search_gets_printable_keys_before_shortcuts() {
    assert_search_key_routing(Focus::Menu, "queue", '5', Action::FocusFavorites);
  }

  #[test]
  fn favorites_search_gets_printable_keys_before_shortcuts() {
    assert_search_key_routing(Focus::Favorites, "query", '1', Action::FocusMenu);
  }

  fn assert_search_key_routing(focus: Focus, text: &str, switch_key: char, switch: Action) {
    use crossterm::event::{KeyCode, KeyModifiers};
    use ratatui::{Terminal, backend::TestBackend};

    let mut app = test_app(focus);
    app.set_focus(focus);
    app.config = toml::from_str(default_config_contents()).unwrap();
    app.components.menu.set_table_list(Some(Ok(Rows {
      headers: vec![],
      rows: vec![vec!["main".into(), "queue".into(), "table".into()]],
      rows_affected: None,
    })));
    let abort = KeyEvent::from(KeyCode::Char('q'));
    assert_eq!(app.keybinding_action(abort), Some(&Action::AbortQuery));

    for c in std::iter::once('/').chain(text.chars()) {
      let key = KeyEvent::from(KeyCode::Char(c));
      assert_eq!(app.keybinding_action(key), None);
      match focus {
        Focus::Menu => app.components.menu.handle_key_events(key, &app.state).unwrap(),
        Focus::Favorites => app.components.favorites.handle_key_events(key, &app.state).unwrap(),
        _ => unreachable!(),
      };
    }
    assert_eq!(
      app.keybinding_action(KeyEvent::new(KeyCode::Char(switch_key), KeyModifiers::ALT)),
      Some(&switch)
    );

    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    terminal.draw(|f| app.draw_layout(f, tx).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains(&format!("/ {text}")));

    let enter = KeyEvent::from(KeyCode::Enter);
    match focus {
      Focus::Menu => app.components.menu.handle_key_events(enter, &app.state).unwrap(),
      Focus::Favorites => app.components.favorites.handle_key_events(enter, &app.state).unwrap(),
      _ => unreachable!(),
    };
    assert_eq!(app.keybinding_action(abort), Some(&Action::AbortQuery));
  }

  #[test]
  fn test_fullscreen_keeps_minimum_panes_and_restores_both_splits() {
    use ratatui::{Terminal, backend::TestBackend};

    let (tx, _rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Data);
    let mut terminal = Terminal::new(TestBackend::new(100, 42)).unwrap();

    for (menu_width, tabs_height) in [
      (DEFAULT_MENU_WIDTH_PERCENT, DEFAULT_TABS_HEIGHT_PERCENT),
      (40, 70),
      (MIN_SECTION_PERCENT, 70),
      (40, MIN_SECTION_PERCENT),
    ] {
      app.menu_width_percent = menu_width;
      app.tabs_height_percent = tabs_height;
      terminal.draw(|f| app.draw_layout(f, tx.clone()).unwrap()).unwrap();
      let before = terminal.backend().buffer().clone();

      app.toggle_data_fullscreen();
      terminal.draw(|f| app.draw_layout(f, tx.clone()).unwrap()).unwrap();
      let fullscreen = terminal.backend().buffer();
      // The menu retains 10 columns, and tabs retain 4 of the 41-row main area.
      for (x, y, symbol) in
        [(10, 1, "┌"), (99, 3, "┘"), (10, 4, "┌"), (99, 4, "┐"), (10, 40, "└"), (99, 40, "┘")]
      {
        assert_eq!(fullscreen.cell(Position::new(x, y)).unwrap().symbol(), symbol);
      }

      app.toggle_data_fullscreen();
      terminal.draw(|f| app.draw_layout(f, tx.clone()).unwrap()).unwrap();
      assert_eq!(terminal.backend().buffer(), &before);
      assert_eq!((app.menu_width_percent, app.tabs_height_percent), (menu_width, tabs_height));
    }
  }

  #[test]
  fn test_fullscreen_after_manual_resizing_restores_latest_split() {
    let mut app = test_app(Focus::Data);
    app.menu_width_percent = 40;
    app.tabs_height_percent = 70;
    app.toggle_data_fullscreen();
    app.set_focus(Focus::Menu);
    app.resize_focused_section(SECTION_RESIZE_STEP);
    app.set_focus(Focus::Data);
    app.resize_focused_section(-SECTION_RESIZE_STEP);
    assert_eq!((app.menu_width_percent, app.tabs_height_percent), (15, 15));
    app.toggle_data_fullscreen();
    assert_eq!((app.menu_width_percent, app.tabs_height_percent), (10, 10));
    app.toggle_data_fullscreen();
    assert_eq!((app.menu_width_percent, app.tabs_height_percent), (15, 15));
  }

  #[test]
  fn test_manually_maximized_data_restores_default_without_saved_split() {
    let mut app = test_app(Focus::Data);
    app.menu_width_percent = MIN_SECTION_PERCENT;
    app.tabs_height_percent = MIN_SECTION_PERCENT;
    app.toggle_data_fullscreen();
    assert_eq!(app.menu_width_percent, DEFAULT_MENU_WIDTH_PERCENT);
    assert_eq!(app.tabs_height_percent, DEFAULT_TABS_HEIGHT_PERCENT);
  }

  #[test]
  fn test_draw_layout_applies_resized_percentages() {
    use ratatui::{Terminal, backend::TestBackend};

    // returns (right region start column, data block top row): the tab-content
    // block's top-left corner marks the menu width, and the first corner below
    // it marks where the results section begins
    fn markers(
      app: &mut App,
      terminal: &mut Terminal<TestBackend>,
      tx: &mpsc::UnboundedSender<Action>,
    ) -> (u16, u16) {
      terminal.draw(|f| app.draw_layout(f, tx.clone()).unwrap()).unwrap();
      let buf = terminal.backend().buffer();
      let right_start = (0u16..100)
        .find(|&x| buf.cell(Position::new(x, 1)).unwrap().symbol() == "┌")
        .expect("tab content block top border not found");
      let data_top = (2u16..42)
        .find(|&y| buf.cell(Position::new(right_start, y)).unwrap().symbol() == "┌")
        .expect("data block top border not found");
      (right_start, data_top)
    }

    let (tx, _rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Menu);
    // 100x42: each width percent is one column. The footer is one row, so the
    // 41-row main area is used for percentage splits.
    let mut terminal = Terminal::new(TestBackend::new(100, 42)).unwrap();

    assert_eq!(markers(&mut app, &mut terminal, &tx), (25, 18));

    app.resize_focused_section(SECTION_RESIZE_STEP);
    app.resize_focused_section(SECTION_RESIZE_STEP);
    app.resize_focused_section(SECTION_RESIZE_STEP);
    assert_eq!(markers(&mut app, &mut terminal, &tx), (40, 18));

    for focus in [Focus::Editor, Focus::History, Focus::Favorites] {
      app.set_focus(focus);
      app.resize_focused_section(SECTION_RESIZE_STEP);
      assert_eq!(markers(&mut app, &mut terminal, &tx), (40, 21));
      app.resize_focused_section(-SECTION_RESIZE_STEP);
    }

    app.set_focus(Focus::Data);
    app.resize_focused_section(SECTION_RESIZE_STEP);
    app.resize_focused_section(SECTION_RESIZE_STEP);
    assert_eq!(markers(&mut app, &mut terminal, &tx), (40, 14));

    // Repeated resizing stays within the usable layout, and a popup cannot
    // resize the panes behind it.
    for (delta, expected) in [(SECTION_RESIZE_STEP, (90, 4)), (-SECTION_RESIZE_STEP, (10, 37))] {
      app.set_focus(Focus::Menu);
      for _ in 0..30 {
        app.resize_focused_section(delta);
      }
      app.set_focus(Focus::Data);
      for _ in 0..30 {
        app.resize_focused_section(delta);
      }
      assert_eq!(markers(&mut app, &mut terminal, &tx), expected);
      app.set_focus(Focus::PopUp);
      app.resize_focused_section(-delta);
      assert_eq!(markers(&mut app, &mut terminal, &tx), expected);
    }
  }

  fn query_pane_start(
    app: &mut App,
    terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>,
    tx: &mpsc::UnboundedSender<Action>,
  ) -> u16 {
    terminal.draw(|f| app.draw_layout(f, tx.clone()).unwrap()).unwrap();
    let buf = terminal.backend().buffer();
    (0u16..100)
      .find(|&x| buf.cell(Position::new(x, 1)).unwrap().symbol() == "┌")
      .expect("query pane top border not found")
  }

  fn layout_text(
    app: &mut App,
    terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>,
    tx: &mpsc::UnboundedSender<Action>,
  ) -> String {
    terminal.draw(|f| app.draw_layout(f, tx.clone()).unwrap()).unwrap();
    terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect()
  }

  #[test]
  fn hiding_schema_gives_query_the_full_width() {
    use ratatui::{Terminal, backend::TestBackend};

    let (tx, _rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Editor);
    let mut terminal = Terminal::new(TestBackend::new(100, 42)).unwrap();
    assert_eq!(query_pane_start(&mut app, &mut terminal, &tx), DEFAULT_MENU_WIDTH_PERCENT);
    let shown = layout_text(&mut app, &mut terminal, &tx);
    assert!(shown.contains("Tables"), "{shown}");

    app.toggle_schema();
    assert_eq!(app.state.focus, Focus::Editor);
    assert_eq!(query_pane_start(&mut app, &mut terminal, &tx), 0);
    let hidden = layout_text(&mut app, &mut terminal, &tx);
    assert!(!hidden.contains("Tables"), "hidden Schema must not draw Tables: {hidden}");
    assert_eq!(app.menu_width_percent, DEFAULT_MENU_WIDTH_PERCENT);
  }

  #[test]
  fn focus_menu_after_hide_restores_schema_column() {
    use ratatui::{Terminal, backend::TestBackend};

    let (tx, _rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Editor);
    let mut terminal = Terminal::new(TestBackend::new(100, 42)).unwrap();
    app.toggle_schema();
    assert_eq!(query_pane_start(&mut app, &mut terminal, &tx), 0);

    app.focus_menu();
    assert_eq!(app.state.focus, Focus::Menu);
    assert!(!app.schema_hidden);
    assert_eq!(query_pane_start(&mut app, &mut terminal, &tx), DEFAULT_MENU_WIDTH_PERCENT);
    let shown = layout_text(&mut app, &mut terminal, &tx);
    assert!(shown.contains("Tables"), "{shown}");
  }

  #[test]
  fn tab_from_favorites_skips_hidden_schema() {
    let mut app = test_app(Focus::Favorites);
    app.toggle_schema();
    assert_eq!(app.state.focus, Focus::Favorites);
    app.cycle_focus_forwards();
    assert_eq!(app.state.focus, Focus::Editor);
    app.cycle_focus_backwards();
    assert_eq!(app.state.focus, Focus::Favorites);
  }

  #[test]
  fn toggle_schema_from_menu_returns_to_last_query_tab() {
    let mut app = test_app(Focus::History);
    app.set_focus(Focus::History);
    app.set_focus(Focus::Menu);
    app.toggle_schema();
    assert!(app.schema_hidden);
    assert_eq!(app.state.focus, Focus::History);
  }

  #[test]
  fn data_fullscreen_does_not_unhide_schema() {
    use ratatui::{Terminal, backend::TestBackend};

    let (tx, _rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Data);
    let mut terminal = Terminal::new(TestBackend::new(100, 42)).unwrap();
    app.toggle_schema();
    app.toggle_data_fullscreen();
    assert!(app.schema_hidden);
    assert_eq!(query_pane_start(&mut app, &mut terminal, &tx), 0);
    app.toggle_data_fullscreen();
    assert!(app.schema_hidden);
    assert_eq!(query_pane_start(&mut app, &mut terminal, &tx), 0);
  }

  #[test]
  fn custom_theme_focus_changes_focused_border() {
    use ratatui::{Terminal, backend::TestBackend};

    let (tx, _rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Menu);
    app.config = toml::from_str("[theme]\nfocus = \"cyan\"\n").unwrap();
    app.state.theme = app.config.theme;
    let mut terminal = Terminal::new(TestBackend::new(100, 42)).unwrap();
    terminal.draw(|f| app.draw_layout(f, tx).unwrap()).unwrap();
    let buf = terminal.backend().buffer();
    assert_eq!(buf.cell(Position::new(0, 0)).unwrap().fg, ratatui::style::Color::Cyan);
    assert_ne!(buf.cell(Position::new(0, 0)).unwrap().fg, ratatui::style::Color::Green);
  }

  #[test]
  fn default_config_preserves_editor_footer_hints() {
    let config: Config = toml::from_str(default_config_contents()).unwrap();

    let text = footer_help_text(&config, Focus::Editor, false, "", Some("NORMAL"));
    assert!(text.contains("Current"));
    assert!(text.contains("F5"));
    assert!(!text.contains("f5"));
    assert!(text.contains("CTRL + ENTER"));
    assert!(!text.contains("ctrl + enter"));
    assert!(!text.contains("ALT + ENTER"));
    assert!(text.contains("F9"));
    assert!(!text.contains("ALT + SHIFT + ENTER"));
    assert!(text.contains("F6"));
    assert!(!text.contains("ALT + E"));
    assert!(text.contains("Buffer"));
    assert!(!text.contains("F10"));
    assert!(text.contains("Help"));
    assert!(!text.contains("Commands"), "compact footer must not grow the palette");
    assert!(!text.contains("F11"), "compact footer must not grow Toggle Schema");
    assert!(!text.contains("F3"));
    let abort = footer_help_text(&config, Focus::Editor, true, "", Some("NORMAL"));
    assert!(abort.contains("Abort"));
    assert!(!abort.contains("Abort") || abort.matches("Abort").count() == 1);
    let menu = footer_help_text(&config, Focus::Menu, false, "", None);
    assert!(menu.contains("Preview"));
    assert!(menu.contains("DDL"));
    assert!(menu.contains("ENTER"));
    assert!(menu.contains("F4"));
    assert!(menu.contains("Connections"));
    assert!(!menu.contains("F3"));
    let results = footer_help_text(&config, Focus::Data, false, "", Some("Results"));
    assert!(results.contains("Output"));
    assert!(results.contains("P Export"));
    assert!(!results.contains("JSON"));
    let output = footer_help_text(&config, Focus::Data, false, "", Some("Output"));
    assert!(output.contains("Results"));
    assert!(output.contains("Clear"));
    let search =
      footer_help_text_with_search(&config, Focus::Editor, false, "", Some("/foo"), Some("foo"));
    assert!(search.contains("/foo"));
    assert!(search.contains("Search"));
    assert!(search.contains("ESC"));
    assert!(search.contains("Cancel"));
    assert!(search.contains("F1"));
    assert!(!search.contains("Current"));
    assert!(!search.contains("? Help"));
  }

  #[test]
  fn export_skips_hang_confirm_under_ten_thousand_rows() {
    assert!(!crate::export::export_needs_confirm(1));
    assert!(!crate::export::export_needs_confirm(9_999));
    assert!(crate::export::export_needs_confirm(10_000));
  }

  #[test]
  fn format_footer_key_hint_uppercases_named_keys() {
    assert_eq!(format_footer_key_hint("<f5>"), "F5");
    assert_eq!(format_footer_key_hint("<alt+enter>"), "ALT + ENTER");
    assert_eq!(format_footer_key_hint("<ctrl+enter>"), "CTRL + ENTER");
    assert_eq!(format_footer_key_hint("<ctrl+c>"), "CTRL + C");
    assert_eq!(format_footer_key_hint("<shift+tab>"), "SHIFT + TAB");
    assert_eq!(format_footer_key_hint("?"), "?");
    assert_eq!(format_footer_key_hint("x"), "X");
  }

  #[test]
  fn format_duration_uses_compact_units() {
    assert_eq!(format_duration(chrono::Duration::milliseconds(131)), "131ms");
    assert_eq!(format_duration(chrono::Duration::milliseconds(1300)), "1.3s");
    assert_eq!(format_duration(chrono::Duration::milliseconds(1000)), "1s");
    assert_eq!(format_duration(chrono::Duration::milliseconds(62_000)), "1m 02s");
  }

  #[test]
  fn footer_uses_configured_action_hints_and_keeps_component_hints_static() {
    let config: Config = toml::from_str(
      r#"
        [keybindings.Editor]
        "<Alt-q>" = ""
        "z" = "AbortQuery"
        "<F5>" = ""
        "<Ctrl-enter>" = ""
        "<Alt-enter>" = "SubmitEditorQuery"
        "x" = "SubmitEditorQuery"
        "<Alt-e>" = ""
        "<F6>" = ""
        "<F2>" = "RequestExternalEditor"
      "#,
    )
    .unwrap();

    let text = footer_help_text(&config, Focus::Editor, false, "", None);
    assert!(text.contains("X") && text.contains("Current"));
    assert!(text.contains("F2"));
    assert!(!text.contains("f2"));
    let abort = footer_help_text(&config, Focus::Editor, true, "", None);
    assert!(abort.contains("Z") && abort.contains("Abort"));
  }

  #[test]
  fn command_palette_enter_on_format_dispatches_to_app() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Editor);
    app.config = toml::from_str(default_config_contents()).unwrap();
    let mut palette = CommandPalette::new(&app.config);
    app.set_popup(Box::new(CommandPalette::new(&app.config)));
    let mut state = app_state_with_focus(Focus::PopUp);
    for c in ['f', 'o', 'r', 'm', 'a', 't'] {
      palette.handle_key_events(KeyEvent::from(KeyCode::Char(c)), &mut state).unwrap();
    }
    let payload = palette.handle_key_events(KeyEvent::from(KeyCode::Enter), &mut state).unwrap();
    let Some(PopUpPayload::Dispatch(action)) = payload else {
      panic!("expected FormatQuery dispatch");
    };
    assert_eq!(action, Action::FormatQuery);
    app.dispatch_from_palette(action, &tx).unwrap();
    assert!(app.popup.is_none());
    assert_eq!(app.state.focus, Focus::Editor);
    assert_eq!(rx.try_recv(), Ok(Action::FormatQuery));
  }

  #[test]
  fn popup_fill_is_opaque_black() {
    use ratatui::{Terminal, backend::TestBackend};

    let mut app = test_app(Focus::Editor);
    app.state.theme.popup = ratatui::style::Color::Cyan;
    app.set_popup(Box::new(Parameters::new(
      vec!["select $1".into()],
      Driver::Postgres,
      false,
      false,
      &HashMap::new(),
    )));
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    terminal.draw(|f| app.draw_layout(f, tx).unwrap()).unwrap();
    let buf = terminal.backend().buffer();
    let rendered: String = buf.content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("ENTER needs a value"));
    assert!(rendered.contains("SQL fragments"));

    let popup = app.popup.as_ref().expect("parameters overlay");
    let area = center(
      Rect::new(0, 0, 100, 24),
      Constraint::Percentage(popup.area_percent().0),
      popup.area_height(),
    );
    let inner = Block::default()
      .borders(Borders::ALL)
      .padding(ratatui::widgets::Padding::uniform(1))
      .inner(area);
    // Skip hint + field rows; the next CTA row is empty fill.
    let hole = Position::new(inner.x + inner.width / 2, inner.y + 2);
    let cell = buf.cell(hole).unwrap();
    assert_eq!(cell.symbol(), " ");
    assert_eq!(cell.bg, ratatui::style::Color::Cyan);
  }

  #[test]
  fn help_action_opens_and_closes_without_sending_query() {
    let mut app = test_app(Focus::Editor);
    app.config = toml::from_str(default_config_contents()).unwrap();
    assert!(app.popup.is_none());
    // Help is handled in the run loop; the popup constructor is the overlay.
    app.help_open = true;
    app.set_popup(Box::new(Help::new(Focus::Editor, &app.config)));
    assert!(app.popup.is_some());
    app.last_focused_component();
    assert!(app.popup.is_none());
    assert!(!app.help_open);
  }

  #[test]
  fn tabs_footer_and_duration_use_the_chrome_copy() {
    use ratatui::{Terminal, backend::TestBackend};

    let (tx, _rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Editor);
    app.config = toml::from_str(default_config_contents()).unwrap();
    let end = chrono::Utc::now();
    app.state.last_query_start = Some(end - chrono::Duration::milliseconds(131));
    app.state.last_query_end = Some(end);
    let mut terminal = Terminal::new(TestBackend::new(100, 42)).unwrap();
    terminal.draw(|f| app.draw_layout(f, tx.clone()).unwrap()).unwrap();
    let buf = terminal.backend().buffer();
    let rendered: String = buf.content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("Query"), "{rendered}");
    assert!(rendered.contains("History"));
    assert!(rendered.contains("Favorites"));
    assert!(rendered.contains("F5"));
    assert!(rendered.contains("131ms"), "duration missing: {rendered}");
    assert!(!rendered.contains("00:"));
    let footer_y = 41;
    let colors: std::collections::HashSet<_> = (0..100).map(|x| buf[(x, footer_y)].fg).collect();
    assert!(colors.len() > 1, "footer should style keys and labels separately");
  }

  fn find_label_column(buf: &ratatui::buffer::Buffer, row: u16, label: &str) -> u16 {
    let width = buf.area.width;
    let needle: Vec<String> = label.chars().map(|c| c.to_string()).collect();
    let max_start = width.saturating_sub(needle.len() as u16);
    for start in 0..=max_start {
      if needle.iter().enumerate().all(|(i, ch)| {
        buf.cell(Position::new(start + i as u16, row)).is_some_and(|cell| cell.symbol() == ch)
      }) {
        return start;
      }
    }
    let rendered: String = (0..width).map(|x| buf[(x, row)].symbol()).collect();
    panic!("label {label:?} not found in row {row}: {rendered}");
  }

  fn mouse_up(column: u16, row: u16) -> MouseEvent {
    MouseEvent {
      kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
      column,
      row,
      modifiers: crossterm::event::KeyModifiers::NONE,
    }
  }

  #[test]
  fn query_tab_at_uses_click_column_not_cycle_order() {
    let titles = ["Query", "History", "Favorites"];
    let area = Rect::new(10, 2, 40, 1);
    // " Query  History  Favorites" starting at column 10.
    assert_eq!(query_tab_at(area, &titles, 11), Some(Focus::Editor));
    assert_eq!(query_tab_at(area, &titles, 18), Some(Focus::History));
    assert_eq!(query_tab_at(area, &titles, 28), Some(Focus::Favorites));
    assert_eq!(query_tab_at(area, &titles, 9), None);
    assert_eq!(query_tab_at(area, &titles, 50), None);
  }

  #[test]
  fn query_tab_at_matches_rendered_tab_labels() {
    use ratatui::{buffer::Buffer, widgets::Widget};

    let titles = ["Query", "History", "Favorites"];
    let area = Rect::new(5, 0, 50, 1);
    let mut buf = Buffer::empty(area);
    Tabs::new(titles)
      .padding(QUERY_TAB_PADDING_LEFT, QUERY_TAB_PADDING_RIGHT)
      .divider(QUERY_TAB_DIVIDER)
      .render(area, &mut buf);
    assert_eq!(
      query_tab_at(area, &titles, find_label_column(&buf, 0, "Query")),
      Some(Focus::Editor)
    );
    assert_eq!(
      query_tab_at(area, &titles, find_label_column(&buf, 0, "History")),
      Some(Focus::History)
    );
    assert_eq!(
      query_tab_at(area, &titles, find_label_column(&buf, 0, "Favorites")),
      Some(Focus::Favorites)
    );
  }

  #[test]
  fn clicking_query_tabs_focuses_the_clicked_tab() {
    use ratatui::{Terminal, backend::TestBackend};

    let (tx, _rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Editor);
    app.config = toml::from_str(default_config_contents()).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
    terminal.draw(|f| app.draw_layout(f, tx.clone()).unwrap()).unwrap();
    assert_eq!(app.state.focus, Focus::Editor);

    let click = |app: &mut App, terminal: &mut Terminal<TestBackend>, label: &str| {
      let column = find_label_column(terminal.backend().buffer(), 0, label);
      app.last_frame_mouse_event = Some(mouse_up(column, 0));
      terminal.draw(|f| app.draw_layout(f, tx.clone()).unwrap()).unwrap();
    };

    click(&mut app, &mut terminal, "Favorites");
    assert_eq!(app.state.focus, Focus::Favorites, "Query -> Favorites should not cycle");

    click(&mut app, &mut terminal, "Query");
    assert_eq!(app.state.focus, Focus::Editor, "Favorites -> Query should not cycle");

    click(&mut app, &mut terminal, "History");
    assert_eq!(app.state.focus, Focus::History);

    click(&mut app, &mut terminal, "Query");
    assert_eq!(app.state.focus, Focus::Editor, "clicking Query while on Query stays");

    app.set_focus(Focus::Data);
    click(&mut app, &mut terminal, "Favorites");
    assert_eq!(app.state.focus, Focus::Favorites);
  }

  fn sample_grid(value: &str) -> Rows {
    Rows {
      headers: vec![
        crate::database::Header { name: "n".into(), type_name: "int".into() },
        crate::database::Header { name: "v".into(), type_name: "text".into() },
      ],
      rows: vec![vec!["1".into(), value.into()]],
      rows_affected: None,
    }
  }

  fn grid_progress(
    sql: &str,
    value: &str,
    index: usize,
    total: usize,
    done: bool,
  ) -> ScriptProgress {
    ScriptProgress {
      result: QueryResultsWithMetadata::new(Ok(sample_grid(value)), None),
      sql: sql.to_owned(),
      index,
      total,
      done,
    }
  }

  fn dml_progress(
    sql: &str,
    affected: u64,
    index: usize,
    total: usize,
    done: bool,
  ) -> ScriptProgress {
    ScriptProgress {
      result: QueryResultsWithMetadata::new(
        Ok(Rows { headers: vec![], rows: vec![], rows_affected: Some(affected) }),
        None,
      ),
      sql: sql.to_owned(),
      index,
      total,
      done,
    }
  }

  fn err_progress(
    sql: &str,
    message: &str,
    index: usize,
    total: usize,
    done: bool,
  ) -> ScriptProgress {
    ScriptProgress {
      result: QueryResultsWithMetadata::new(Err(eyre!(message.to_owned())), None),
      sql: sql.to_owned(),
      index,
      total,
      done,
    }
  }

  fn drain_actions(rx: &mut mpsc::UnboundedReceiver<Action>) -> Vec<Action> {
    let mut actions = Vec::new();
    while let Ok(action) = rx.try_recv() {
      actions.push(action);
    }
    actions
  }

  #[test]
  fn script_progress_appends_a_tab_per_select() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Editor);
    app.apply_script_progress(grid_progress("select 1", "one", 0, 2, false), &tx);
    assert_eq!(app.components.data.result_tab_count(), 1);
    assert!(!drain_actions(&mut rx).contains(&Action::ShowDataResults));

    app.apply_script_progress(grid_progress("select 2", "two", 1, 2, true), &tx);
    assert_eq!(app.components.data.result_tab_count(), 2);
    assert!(drain_actions(&mut rx).contains(&Action::ShowDataResults));
    let log: String = app
      .state
      .execution_log
      .iter()
      .map(|line| match line {
        ExecutionLogLine::Separator(text) => text.clone(),
        ExecutionLogLine::Entry(entry) => entry.sql_preview.clone(),
      })
      .collect::<Vec<_>>()
      .join("\n");
    assert!(log.contains("select 1"));
    assert!(log.contains("select 2"));
    assert!(log.contains("done 2/2"));
  }

  #[test]
  fn script_error_keeps_earlier_select_tabs() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Editor);
    app.apply_script_progress(grid_progress("select 1", "one", 0, 2, false), &tx);
    app.apply_script_progress(
      err_progress("select bad", "relation does not exist", 1, 2, true),
      &tx,
    );
    assert_eq!(app.components.data.result_tab_count(), 1);
    assert!(drain_actions(&mut rx).contains(&Action::ShowDataResults));
    let has_error = app.state.execution_log.iter().any(|line| match line {
      ExecutionLogLine::Entry(entry) => matches!(entry.status, LogStatus::Error(_)),
      ExecutionLogLine::Separator(text) => text.contains("stopped at 2/2"),
    });
    assert!(has_error, "error should be in Output");
  }

  #[test]
  fn dml_only_script_does_not_add_tabs_or_leave_output() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Editor);
    app.set_data_state(Some(Ok(sample_grid("keep"))), None);
    assert_eq!(app.components.data.result_tab_count(), 1);

    app.apply_script_progress(dml_progress("insert into t values (1)", 1, 0, 1, true), &tx);
    assert_eq!(app.components.data.result_tab_count(), 1);
    assert!(!drain_actions(&mut rx).contains(&Action::ShowDataResults));
  }

  #[test]
  fn zero_row_select_in_a_script_still_switches_to_results() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Editor);
    app.apply_script_progress(
      ScriptProgress {
        result: QueryResultsWithMetadata::new(
          Ok(Rows { headers: vec![], rows: vec![], rows_affected: None }),
          None,
        ),
        sql: "select 1 where false".into(),
        index: 0,
        total: 1,
        done: true,
      },
      &tx,
    );
    assert_eq!(app.components.data.result_tab_count(), 1);
    assert!(drain_actions(&mut rx).contains(&Action::ShowDataResults));
  }

  #[test]
  fn script_progress_at_cap_still_switches_to_results() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut app = test_app(Focus::Editor);
    for i in 0..10 {
      app.set_data_state(Some(Ok(sample_grid(&format!("{i}")))), None);
    }
    assert_eq!(app.components.data.result_tab_count(), 10);
    let _ = drain_actions(&mut rx);

    app.apply_script_progress(grid_progress("select 11", "eleven", 0, 1, true), &tx);
    assert_eq!(app.components.data.result_tab_count(), 10);
    assert!(drain_actions(&mut rx).contains(&Action::ShowDataResults));
  }

  fn named_db() -> crate::config::DatabaseConnection {
    crate::config::DatabaseConnection {
      driver: Driver::Sqlite,
      connection: ConnectionString::Raw {
        connection_string: "sqlite:///tmp/app.sqlite".to_owned(),
      },
      default: false,
      enable_cleartext_plugin: None,
    }
  }

  #[test]
  fn switch_preflight_same_name_is_noop_even_when_busy() {
    let mut app = test_app(Focus::Menu);
    app.state.connection_name = Some("alpha".to_owned());
    app.state.query_task_running = true;
    assert_eq!(app.switch_preflight("alpha"), SwitchPreflight::NoOp);
    assert_eq!(app.switch_preflight("zeta"), SwitchPreflight::Busy);
    app.state.query_task_running = false;
    assert_eq!(app.switch_preflight("zeta"), SwitchPreflight::Ready);
  }

  #[test]
  fn successful_switch_clears_results_and_output_keeps_history() {
    let mut app = test_app(Focus::Data);
    app.config.db.insert("other".to_owned(), named_db());
    app.set_data_state(Some(Ok(sample_grid("one"))), None);
    app.state.execution_log.push(ExecutionLogLine::Separator("---".to_owned()));
    app.add_to_history(vec!["select 1".to_owned()]);
    app.apply_successful_switch(Driver::Sqlite, "other".to_owned(), &[]);
    assert_eq!(app.components.data.result_tab_count(), 0);
    assert!(app.state.execution_log.is_empty());
    assert_eq!(app.state.history.len(), 1);
    assert_eq!(app.state.connection_name.as_deref(), Some("other"));
    assert_eq!(app.state.connection_label, "other");
    assert_eq!(app.state.focus, Focus::Menu);
    assert_eq!(app.state.driver, Driver::Sqlite);
  }

  fn rendered_results(app: &mut App) -> String {
    use ratatui::{Terminal, backend::TestBackend};

    let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
    terminal.draw(|f| app.components.data.draw(f, f.area(), &app.state).unwrap()).unwrap();
    terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect()
  }

  fn structured_db() -> crate::config::DatabaseConnection {
    crate::config::DatabaseConnection {
      driver: Driver::Postgres,
      connection: ConnectionString::Structured {
        details: crate::config::StructuredConnection {
          host: "localhost".to_owned(),
          port: 5432,
          database: "rainfrog".to_owned(),
          username: "tester".to_owned(),
        },
      },
      default: false,
      enable_cleartext_plugin: None,
    }
  }

  #[test]
  fn busy_switch_overlays_abort_first_without_opening_a_password_prompt() {
    let mut app = test_app(Focus::Menu);
    app.state.connection_name = Some("alpha".to_owned());
    app.state.query_task_running = true;
    assert!(app.start_connection_switch("zeta").is_none());
    assert!(app.popup.is_none());
    let rendered = rendered_results(&mut app);
    assert!(rendered.contains(BUSY_SWITCH_MESSAGE), "busy overlay missing: {rendered}");
  }

  #[test]
  fn missing_profile_overlays_unknown_connection() {
    let mut app = test_app(Focus::Menu);
    assert!(app.start_connection_switch("ghost").is_none());
    assert!(app.popup.is_none());
    let rendered = rendered_results(&mut app);
    assert!(
      rendered.contains("Unknown connection 'ghost'"),
      "missing-profile overlay missing: {rendered}"
    );
  }

  #[test]
  fn keychain_miss_returns_need_password_instead_of_overlaying() {
    let mut app = test_app(Focus::Menu);
    app.config.db.insert("rf-pr2-no-keychain".to_owned(), structured_db());
    match app.start_connection_switch("rf-pr2-no-keychain") {
      Some(PreparedSwitch::NeedPassword { name, username }) => {
        assert_eq!(name, "rf-pr2-no-keychain");
        assert_eq!(username, "tester");
      },
      Some(PreparedSwitch::Ready { .. }) => {
        panic!("expected NeedPassword; keychain unexpectedly had rf-pr2-no-keychain")
      },
      None => panic!("expected NeedPassword; switch was refused or overlayed"),
    }
    assert!(app.popup.is_none());
    let rendered = rendered_results(&mut app);
    assert!(
      !rendered.contains("Password not in keychain"),
      "keychain miss must open a TUI prompt, not overlay: {rendered}"
    );
  }

  #[test]
  fn failed_switch_after_password_prompt_dismisses_the_popup() {
    let mut app = test_app(Focus::Editor);
    app.set_popup(Box::new(PasswordPrompt::new("zeta".to_owned(), "tester".to_owned())));
    assert!(app.popup.is_some());
    app.report_switch_failure(eyre!("connection refused"));
    assert!(app.popup.is_none());
    assert_eq!(app.state.focus, Focus::Menu);
    let rendered = rendered_results(&mut app);
    assert!(rendered.contains("connection refused"), "init-error overlay missing: {rendered}");
  }

  #[test]
  fn f4_with_no_profiles_opens_new_connection() {
    let mut app = test_app(Focus::Editor);
    app.focus_named_connections();
    assert_eq!(app.state.focus, Focus::PopUp);
    assert_eq!(app.popup.as_ref().map(|popup| popup.get_title()), Some(" Connection "));
  }

  #[test]
  fn edit_raw_connection_overlays_rainfrog_edit() {
    let mut app = test_app(Focus::Menu);
    app.config.db.insert("alpha".to_owned(), named_db());
    app.components.menu.register_config_handler(app.config.clone()).unwrap();
    app.components.menu.focus_connections(Some("alpha"));
    app.open_edit_connection();
    assert!(app.popup.is_none());
    let rendered = rendered_results(&mut app);
    assert!(rendered.contains(RAW_CONNECTION_MESSAGE), "raw edit overlay missing: {rendered}");
  }

  #[test]
  fn overlay_message_does_not_clear_result_tabs() {
    let mut app = test_app(Focus::Data);
    app.set_data_state(Some(Ok(sample_grid("one"))), None);
    assert_eq!(app.components.data.result_tab_count(), 1);
    app.overlay_message(format!("{CONNECTED_TO_PREFIX}alpha."));
    assert_eq!(app.components.data.result_tab_count(), 1);
    let rendered = rendered_results(&mut app);
    assert!(rendered.contains("Connected to alpha."), "test overlay missing: {rendered}");
  }

  #[test]
  fn f4_with_profiles_focuses_menu_connections() {
    use crossterm::event::{KeyCode, KeyEvent};

    let mut app = test_app(Focus::Editor);
    app.config = toml::from_str(default_config_contents()).unwrap();
    app.config.db.insert("alpha".to_owned(), named_db());
    app.components.menu.register_config_handler(app.config.clone()).unwrap();
    app.set_focus(Focus::Editor);
    assert_eq!(
      app.keybinding_action(KeyEvent::from(KeyCode::F(4))),
      Some(&Action::FocusConnections)
    );
    app.focus_named_connections();
    assert_eq!(app.state.focus, Focus::Menu);
    assert!(app.components.menu.connections_focused(), "F4 should land on the Connections list");

    app.toggle_schema();
    assert!(app.schema_hidden);
    app.focus_named_connections();
    assert!(!app.schema_hidden, "F4 must unhide Schema so Connections is visible");
    assert_eq!(app.state.focus, Focus::Menu);
    assert!(app.components.menu.connections_focused());
  }

  fn pending_form_draft(name: &str) -> ConnectionDraft {
    ConnectionDraft {
      name: name.to_owned(),
      driver: Driver::Postgres,
      host: "localhost".to_owned(),
      port: 5432,
      database: "rainfrog".to_owned(),
      username: "doug".to_owned(),
      default: false,
    }
  }

  #[test]
  fn start_draft_test_stores_the_form_when_keychain_misses() {
    let mut app = test_app(Focus::Menu);
    let draft = pending_form_draft("rf-pr2-form-no-keychain");
    match app.start_draft_test(Some("alpha".to_owned()), draft.clone()) {
      Some(PreparedTest::NeedPassword { name, username }) => {
        assert_eq!(name, "rf-pr2-form-no-keychain");
        assert_eq!(username, "doug");
      },
      Some(PreparedTest::Ready { .. }) => {
        panic!("expected NeedPassword; keychain unexpectedly had rf-pr2-form-no-keychain")
      },
      None => panic!("expected NeedPassword; test was refused or overlayed"),
    }
    let pending = app.pending_connection_test.as_ref().expect("pending form");
    assert_eq!(pending.original_name.as_deref(), Some("alpha"));
    assert_eq!(pending.draft, draft);
  }

  #[test]
  fn password_esc_restores_the_connection_form() {
    let mut app = test_app(Focus::Menu);
    app.pending_connection_test =
      Some(PendingConnectionForm { draft: pending_form_draft("beta"), original_name: None });
    app.set_popup(Box::new(PasswordPrompt::for_test("beta".to_owned(), "doug".to_owned())));
    app.dismiss_password_prompt();
    assert_eq!(app.state.focus, Focus::PopUp);
    assert_eq!(app.popup.as_ref().map(|popup| popup.get_title()), Some(" Connection "));
    assert!(app.pending_connection_test.is_none());
  }

  #[test]
  fn password_esc_without_a_pending_form_returns_to_menu() {
    let mut app = test_app(Focus::Menu);
    app.set_popup(Box::new(PasswordPrompt::for_test("alpha".to_owned(), "tester".to_owned())));
    app.dismiss_password_prompt();
    assert_eq!(app.state.focus, Focus::Menu);
    assert!(app.popup.is_none());
  }

  #[test]
  fn password_test_restores_the_connection_form() {
    let mut app = test_app(Focus::Menu);
    app.pending_connection_test = Some(PendingConnectionForm {
      draft: pending_form_draft("beta"),
      original_name: Some("alpha".to_owned()),
    });
    app.set_popup(Box::new(PasswordPrompt::for_test("beta".to_owned(), "doug".to_owned())));
    app.dismiss_password_prompt();
    assert_eq!(app.state.focus, Focus::PopUp);
    assert_eq!(app.popup.as_ref().map(|popup| popup.get_title()), Some(" Connection "));
    assert!(app.pending_connection_test.is_none());
  }
}
