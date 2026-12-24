use crossterm::event::KeyCode;
use ratatui::text::{Line, Text};

use super::{PopUp, PopUpKind, PopUpPayload};
use crate::{
  action::Action,
  app::{AppState, format_footer_key_hint},
  config::Config,
  focus::Focus,
};

pub struct Help {
  lines: Vec<String>,
  offset: u16,
}

impl Help {
  pub fn new(focus: Focus, config: &Config) -> Self {
    Self { lines: help_lines(focus, config), offset: 0 }
  }

  fn max_offset(&self) -> u16 {
    self.lines.len().saturating_sub(1) as u16
  }

  fn scroll_by(&mut self, delta: i16) {
    let next = i32::from(self.offset) + i32::from(delta);
    self.offset = next.clamp(0, i32::from(self.max_offset())) as u16;
  }
}

impl PopUp for Help {
  fn handle_key_events(
    &mut self,
    key: crossterm::event::KeyEvent,
    _app_state: &mut AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Esc | KeyCode::Char('?') | KeyCode::F(1) => Ok(Some(PopUpPayload::Cancel)),
      KeyCode::Char('j') | KeyCode::Char('J') | KeyCode::Down => {
        self.scroll_by(1);
        Ok(None)
      },
      KeyCode::Char('k') | KeyCode::Char('K') | KeyCode::Up => {
        self.scroll_by(-1);
        Ok(None)
      },
      KeyCode::PageDown => {
        self.scroll_by(8);
        Ok(None)
      },
      KeyCode::PageUp => {
        self.scroll_by(-8);
        Ok(None)
      },
      KeyCode::Home | KeyCode::Char('g') => {
        self.offset = 0;
        Ok(None)
      },
      KeyCode::End | KeyCode::Char('G') => {
        self.offset = self.max_offset();
        Ok(None)
      },
      _ => Ok(None),
    }
  }

  fn get_cta_text(&self, _app_state: &AppState) -> String {
    self.lines.join("\n")
  }

  fn get_cta(&self, _app_state: &AppState) -> Text<'static> {
    Text::from(self.lines.clone().into_iter().map(Line::from).collect::<Vec<_>>())
  }

  fn get_actions_text(&self, _app_state: &AppState) -> String {
    "J/K scroll  PGUP/PGDN page  ESC close".to_owned()
  }

  fn get_title(&self) -> &'static str {
    " Help "
  }

  fn kind(&self) -> PopUpKind {
    PopUpKind::Help
  }

  fn scroll_offset(&self) -> u16 {
    self.offset
  }

  fn area_percent(&self) -> (u16, u16) {
    (80, 80)
  }

  fn cta_percent(&self) -> u16 {
    85
  }
}

fn help_heading(focus: Focus) -> &'static str {
  match focus {
    Focus::Editor => "Query editor",
    Focus::Menu => "Schema",
    Focus::Data => "Results",
    Focus::History => "History",
    Focus::Favorites => "Favorites",
    Focus::PopUp => "Popup",
  }
}

fn help_group(action: &Action) -> &'static str {
  match action {
    Action::FocusMenu
    | Action::FocusEditor
    | Action::FocusData
    | Action::FocusHistory
    | Action::FocusFavorites
    | Action::FocusConnections
    | Action::CycleFocusForwards
    | Action::CycleFocusBackwards
    | Action::ToggleDataFullscreen
    | Action::ToggleSchema
    | Action::IncreaseSectionSize
    | Action::DecreaseSectionSize
    | Action::ShowCommandPalette => "Focus / layout",
    Action::SubmitEditorQuery
    | Action::SubmitEditorQueryBypassParser
    | Action::SubmitEditorBuffer
    | Action::SubmitHistoryQuery
    | Action::ExplainEditorQuery
    | Action::ExplainAnalyzeEditorQuery
    | Action::AbortQuery
    | Action::FormatQuery
    | Action::Help
    | Action::Query(..)
    | Action::QueryScript { .. }
    | Action::ShowParameters { .. } => "Run",
    Action::ShowDataOutput
    | Action::ShowDataResults
    | Action::PrevResultTab
    | Action::NextResultTab
    | Action::CloseResultTab
    | Action::ClearExecutionLog => "Results",
    Action::NavigateToObject => "Schema",
    _ => "Pane",
  }
}

fn ensure_section(lines: &mut Vec<String>, heading: &str) {
  if !lines.iter().any(|line| line == heading) {
    lines.push(String::new());
    lines.push(heading.to_owned());
  }
}

fn help_lines(focus: Focus, config: &Config) -> Vec<String> {
  let mut lines = vec![help_heading(focus).to_owned()];
  let mut pairs = config.keybindings.listed_bindings(focus);
  pairs.sort_by(|left, right| {
    help_group(&left.1)
      .cmp(help_group(&right.1))
      .then(left.1.help_label().cmp(&right.1.help_label()))
      .then(left.0.cmp(&right.0))
  });
  if !pairs.is_empty() {
    let mut current_group = "";
    for (hint, action) in pairs {
      if matches!(action, Action::NoOp) {
        continue;
      }
      let group = help_group(&action);
      if group != current_group {
        current_group = group;
        lines.push(String::new());
        lines.push(group.to_owned());
      }
      lines.push(format!("  {}  {}", format_footer_key_hint(&hint), action.help_label()));
    }
  }
  if focus == Focus::Menu {
    lines.push(String::new());
    lines.push("Connections".to_owned());
    lines.push("  F4  Jump to the Connections list".to_owned());
    lines.push("  H L  Move between Connections, Schema, and objects".to_owned());
    lines.push("  ENTER  Switch to the selected profile (current name is a no-op)".to_owned());
    lines.push("  n  New Connection".to_owned());
    lines.push("  e  Edit the selected profile".to_owned());
    lines.push("  t  Test the selected profile (does not switch)".to_owned());
    lines.push("  Y  Copy the focused profile name".to_owned());
    lines.push("  R  Reload the catalog, not the connection".to_owned());
    lines.push("  /  Filter tables (ignored from Connections)".to_owned());
  }
  if focus == Focus::Editor {
    ensure_section(&mut lines, "Schema");
    lines.push("  Menu / filters Schema; it is not editor search.".to_owned());
    lines.push(String::new());
    lines.push("Parameters".to_owned());
    lines.push(
      "  F5 / F9 / F7 open Parameters when the SQL has $n, ?, or :name placeholders.".to_owned(),
    );
    lines.push(
      "  Values are SQL fragments ('text', 42, NULL, now()). Last values stay in memory this session."
        .to_owned(),
    );
    lines.push("  TAB / arrows move fields; j/k insert. ESC cancels.".to_owned());
    lines.push(String::new());
    lines.push("Consoles".to_owned());
    lines.push(
      "  F2  list to switch, create, close, or rename. Click the strip when more than one is open."
        .to_owned(),
    );
    lines.push(
      "  History and Favorites are shared. Consoles die with the process (no session restore)."
        .to_owned(),
    );
    lines.push(String::new());
    lines.push("Vim".to_owned());
    lines.push("  h j k l  motions; w/b/e words; V visual-line; yy/dd/p yank/cut/put".to_owned());
    lines.push("  j/k move by line; J joins; p pastes after, P before".to_owned());
    lines.push("  / n N  literal search (smartcase); * next ident. ? is Help.".to_owned());
    lines.push("  Insert: ESC normal. F1 opens Help (`?` inserts a question mark).".to_owned());
    lines.push("  Insert `:` types a colon (`::int`, `:id`).".to_owned());
  }
  if focus == Focus::Menu {
    ensure_section(&mut lines, "Preview");
    lines.push("  ENTER  Rows (functions: Schema Definition)".to_owned());
    lines.push("  1  Columns".to_owned());
    lines.push("  2  Constraints (views: Schema Definition)".to_owned());
    lines.push("  3  Indexes".to_owned());
    lines.push("  4  RLS Policies".to_owned());
    lines.push("  D  DDL".to_owned());
    lines.push("  Y  Copy Name".to_owned());
    lines.push("  /  Filter".to_owned());
  }
  if focus == Focus::History {
    lines.push(String::new());
    lines.push("Preview".to_owned());
    lines.push("  ENTER / F5  Run the selected query (write confirms still apply).".to_owned());
    lines.push(
      "  Right pane is a sqlformat preview. y / I / Run use that text, not the stored one-liner."
        .to_owned(),
    );
  }
  if focus == Focus::Data {
    lines.push(String::new());
    lines.push("Grid".to_owned());
    lines.push("  Click a cell to select it; click # to select the row. y copies.".to_owned());
    lines.push("  The # column is a row number and is not exported.".to_owned());
    lines.push(String::new());
    lines.push("Export".to_owned());
    lines
      .push("  P  CSV or JSON of the selected grid; h in the chooser toggles headers".to_owned());
    lines.push("  Hang confirm only at 10,000+ rows. y/Y still copy to the clipboard.".to_owned());
  }
  lines.push(String::new());
  lines.push("Theme".to_owned());
  lines.push("  Colors live in `[theme]` in rainfrog_config.toml.".to_owned());
  lines.push(String::new());
  lines.push("Config".to_owned());
  lines.push(
    "  RAINFROG_CONFIG, then existing ~/.config/rainfrog/rainfrog_config.toml, else the platform directory."
      .to_owned(),
  );
  lines.push("  rainfrog --version prints the resolved dirs and Binary path.".to_owned());
  lines
}

#[cfg(test)]
mod tests {
  use crossterm::event::{KeyCode, KeyEvent};

  use super::*;
  use crate::components::app_state_with_focus;
  use crate::config::default_config_contents;

  #[test]
  fn help_uses_human_labels_and_uppercase_keys() {
    let config: Config = toml::from_str(default_config_contents()).unwrap();
    let help = Help::new(Focus::Editor, &config);
    let body = help.lines.join("\n");
    assert!(body.contains("Query editor"));
    assert!(body.contains("Run current"));
    assert!(body.contains("F5"));
    assert!(body.contains("F4"));
    assert!(body.contains("Connections"));
    assert!(body.contains("CTRL + ENTER"));
    assert!(body.contains("Parameters"));
    assert!(body.contains("$n"));
    assert!(body.contains("SQL fragments"));
    assert!(body.contains("Explain plan"));
    assert!(body.contains("Explain analyze"));
    assert!(body.contains("F10"));
    assert!(body.contains("SHIFT + F10"));
    assert!(body.contains("Consoles"));
    assert!(body.contains("F2"));
    assert!(body.contains("no session restore"));
    assert!(!body.contains("SubmitEditorQuery"));
    assert!(!body.contains("ShowCommandPalette"));
    assert!(body.contains("Commands"));
    assert!(body.contains("F11"));
    assert!(body.contains("Toggle Schema"));
    assert!(body.contains("[theme]"));
    assert!(body.contains("Insert `:` types a colon"));
    assert!(body.contains("~/.config/rainfrog"));
    assert!(body.contains("Binary path"));
    assert!(!body.contains("SwitchConnection"));
    assert!(!body.contains("NewConnection"));
    assert!(!body.contains("ExplainEditorQuery"));
    assert!(!body.contains("ExplainAnalyzeEditorQuery"));
    assert!(!body.contains("src/vim.rs"));
    assert!(body.contains("  h j k l"));
    assert!(body.contains("Go to Object"));
    assert!(body.contains("F3"));
    assert!(body.contains("Menu / filters Schema"));
    assert!(!body.contains("NavigateToObject"));
  }

  #[test]
  fn help_schema_lists_preview_keys() {
    let config: Config = toml::from_str(default_config_contents()).unwrap();
    let help = Help::new(Focus::Menu, &config);
    let body = help.lines.join("\n");
    assert!(body.contains("Schema"));
    assert!(body.contains("DDL"));
    assert!(body.contains("  D  DDL"));
    assert!(body.contains("  1  Columns"));
    assert!(body.contains("  4  RLS Policies"));
    assert!(body.contains("  Y  Copy Name"));
    assert!(body.contains("  /  Filter"));
    assert!(!body.contains("NavigateToObject"));
    assert!(!body.contains("Go to Object"));
  }

  #[test]
  fn help_history_lists_run_and_preview() {
    let config: Config = toml::from_str(default_config_contents()).unwrap();
    let help = Help::new(Focus::History, &config);
    let body = help.lines.join("\n");
    assert!(body.contains("History"));
    assert!(body.contains("Run selected"));
    assert!(body.contains("ENTER"));
    assert!(body.contains("F5"));
    assert!(body.contains("sqlformat preview"));
    assert!(!body.contains("SubmitHistoryQuery"));
  }

  #[test]
  fn results_help_documents_csv_json_export() {
    let config: Config = toml::from_str(default_config_contents()).unwrap();
    let help = Help::new(Focus::Data, &config);
    let body = help.lines.join("\n");
    assert!(body.contains("Results"));
    assert!(body.contains("Grid"));
    assert!(body.contains("Click a cell"));
    assert!(body.contains("Export"));
    assert!(body.contains("  P  CSV or JSON"));
    assert!(body.contains("headers"));
    assert!(body.contains("10,000"));
  }

  #[test]
  fn help_schema_lists_connections_keys() {
    let config: Config = toml::from_str(default_config_contents()).unwrap();
    let help = Help::new(Focus::Menu, &config);
    let body = help.lines.join("\n");
    assert!(body.contains("Schema"));
    assert!(body.contains("Connections"));
    assert!(body.contains("F4"));
    assert!(body.contains("Jump to the Connections list"));
    assert!(body.contains("H L"));
    assert!(body.contains("ENTER"));
    assert!(body.contains("  n  New"));
    assert!(body.contains("  e  Edit"));
    assert!(body.contains("  t  Test"));
    assert!(!body.contains("SwitchConnection"));
    assert!(!body.contains("FocusConnections"));
    assert!(!body.contains("NewConnection"));
  }

  #[test]
  fn help_documents_query_editor_search() {
    let config: Config = toml::from_str(default_config_contents()).unwrap();
    let help = Help::new(Focus::Editor, &config);
    let body = help.lines.join("\n");
    assert!(body.contains("/ n N"));
    assert!(body.contains("literal search (smartcase)"));
    assert!(body.contains("F1 opens Help"));
    assert!(body.contains("`?` inserts a question mark"));
    assert!(!body.contains("set_search_pattern"));
    assert!(!body.contains("NavigateToObject"));
  }

  #[test]
  fn help_j_k_change_scroll_offset_and_esc_cancels() {
    let config: Config = toml::from_str(default_config_contents()).unwrap();
    let mut help = Help::new(Focus::Editor, &config);
    let mut state = app_state_with_focus(Focus::PopUp);
    help.handle_key_events(KeyEvent::from(KeyCode::Char('j')), &mut state).unwrap();
    assert_eq!(help.offset, 1);
    help.handle_key_events(KeyEvent::from(KeyCode::Char('k')), &mut state).unwrap();
    assert_eq!(help.offset, 0);
    let payload = help.handle_key_events(KeyEvent::from(KeyCode::Esc), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::Cancel)));
  }
}
