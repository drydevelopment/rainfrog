use std::collections::HashMap;

use color_eyre::eyre::Result;
use crossterm::event::KeyEvent;
use ratatui::{layout::Constraint, style::Style, text::Text};
use sqlparser::ast::Statement;

use crate::{
  app::AppState, config::ConnectionDraft, database::Rows, keyring::Password, theme::Theme,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopUpKind {
  Confirm,
  Danger,
  List,
  Help,
}

pub mod command_palette;
pub mod confirm_bypass;
pub mod confirm_export;
pub mod confirm_query;
pub mod confirm_script;
pub mod confirm_tx;
pub mod confirm_yank;
pub mod connection;
pub mod consoles;
pub mod execute_chooser;
pub mod export_chooser;
pub mod exporting;
pub mod help;
pub mod name_favorite;
pub mod parameters;
pub mod password;
pub mod rename_console;

// since popups are meant to overlay the entire app and capture
// all input, we have a payload representing when a popup is exited
// and some action by the main thread is desired. easier than making
// it work with Actions for now.
#[allow(clippy::large_enum_variant)]
pub enum PopUpPayload {
  Cancel, // does nothing and closes the popup
  SetDataTable(Option<Result<Rows>>, Option<Statement>),
  CommitTx,
  RollbackTx,
  ConfirmQuery(String),
  ConfirmBypass(String),
  ConfirmExport {
    confirmed: bool,
    format: crate::action::ExportFormat,
    headers: bool,
  },
  ConfirmYank(bool),
  NamedFavorite(String, Vec<String>),
  SubmitQuery {
    query: String,
    bypass: bool,
    buffer: bool,
    wrap: Option<crate::action::ExplainWrapMode>,
  },
  ConfirmScript {
    statements: Vec<String>,
    bypass: bool,
  },
  SubmitParameters {
    statements: Vec<String>,
    values: HashMap<String, String>,
    bypass: bool,
    script: bool,
  },
  ChooseExport {
    format: crate::action::ExportFormat,
    row_count: i64,
    headers: bool,
  },
  SelectConsole(usize),
  NewConsole,
  CloseConsole(usize),
  RenameConsole {
    index: usize,
    current_name: String,
    names: Vec<String>,
  },
  RenamedConsole {
    index: usize,
    name: String,
  },
  ConsoleCapReached,
  SwitchWithPassword {
    name: String,
    password: Password,
    save: bool,
  },
  TestWithPassword {
    name: String,
    password: Password,
    save: bool,
  },
  Overlay(String),
  SaveConnection {
    original_name: Option<String>,
    draft: ConnectionDraft,
  },
  TestConnectionForm {
    original_name: Option<String>,
    draft: ConnectionDraft,
  },
  DeleteConnection {
    name: String,
  },
  Dispatch(crate::action::Action),
}

pub trait PopUp {
  #[allow(unused_variables)]
  /// Give text input priority over configured shortcuts while this popup is open.
  fn captures_key(&self, _key: KeyEvent) -> bool {
    false
  }

  fn handle_key_events(
    &mut self,
    key: KeyEvent,
    app_state: &mut AppState,
  ) -> Result<Option<PopUpPayload>>;

  #[allow(unused_variables)]
  fn handle_paste_events(&mut self, text: &str, app_state: &mut AppState) -> Result<()> {
    Ok(())
  }

  #[allow(unused_variables)]
  fn get_cta_text(&self, app_state: &AppState) -> String {
    "".to_string()
  }

  #[allow(unused_variables)]
  fn get_actions_text(&self, app_state: &AppState) -> String {
    "".to_string()
  }

  fn get_title(&self) -> &'static str {
    " Confirm "
  }

  fn kind(&self) -> PopUpKind {
    PopUpKind::Confirm
  }

  fn border_style(&self, theme: &Theme) -> Style {
    match self.kind() {
      PopUpKind::Confirm => Style::default().fg(theme.warn),
      PopUpKind::Danger => Style::default().fg(theme.error),
      PopUpKind::List => Style::default().fg(theme.list),
      PopUpKind::Help => Style::default().fg(theme.help),
    }
  }

  fn get_cta(&self, app_state: &AppState) -> Text<'static> {
    Text::from(self.get_cta_text(app_state))
  }

  fn scroll_offset(&self) -> u16 {
    0
  }

  fn area_percent(&self) -> (u16, u16) {
    (50, 50)
  }

  fn area_height(&self) -> Constraint {
    Constraint::Percentage(self.area_percent().1)
  }

  fn cta_percent(&self) -> u16 {
    50
  }
}
