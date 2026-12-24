use serde::{Deserialize, Serialize};
use strum::Display;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Display, Deserialize)]
pub enum MenuPreview {
  Rows,
  Columns,
  Constraints,
  Indexes,
  Policies,
  Definition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MenuItemKind {
  Table,
  View { materialized: bool },
  Function,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuTarget {
  pub schema: String,
  pub name: String,
  pub kind: MenuItemKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Display, Deserialize)]
pub enum ExportFormat {
  CSV,
  JSON,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExplainWrapMode {
  Plan,
  Analyze,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Display, Deserialize)]
pub enum Action {
  // An explicitly disabled keybinding. The empty serde name lets it act as a
  // tombstone while user bindings are merged with the defaults.
  #[serde(rename = "")]
  NoOp,
  Tick,
  Render,
  Resize(u16, u16),
  Resume,
  Quit,
  Refresh,
  Error(String),
  Help,
  ShowCommandPalette,
  SubmitEditorQuery,
  SubmitEditorQueryBypassParser,
  SubmitEditorBuffer,
  SubmitHistoryQuery,
  ExplainEditorQuery,
  ExplainAnalyzeEditorQuery,
  ShowExecuteChooser {
    options: Vec<crate::sql_script::ExecuteChoice>,
    bypass: bool,
    wrap: Option<ExplainWrapMode>,
  },
  ExplainUnsupported {
    sql: String,
    reason: String,
  },
  ShowParameters {
    sql: Vec<String>,
    bypass: bool,
    script: bool,
  },
  ShowConsoleChooser, // keybinding unit action (TOML: "ShowConsoleChooser")
  OpenConsoleChooser {
    names: Vec<String>,
    selected: usize,
  }, // Editor → App (not bindable)
  SelectConsole(usize),
  NewConsole,
  CloseConsole(usize),
  RenameConsole {
    index: usize,
    name: String,
  }, // App → Editor (not bindable)
  RecordConsoleLastRun(String), // App → Editor (not bindable)
  ConsoleCapReached,            // Editor → App (not bindable)
  QueryScript {
    statements: Vec<String>,
    confirmed: bool,
    bypass: bool,
  },
  ShowDataOutput,
  ShowDataResults,
  PrevResultTab,
  NextResultTab,
  CloseResultTab,
  ClearExecutionLog,
  TriggerCompletion,
  NavigateToObject, // keybinding unit action (TOML: "NavigateToObject")
  RequestExternalEditor,
  EditQueryExternally(Vec<String>),
  FormatQuery, // keybinding unit action (TOML: "FormatQuery")
  RequestFormatQuery {
    lines: Vec<String>,
    generation: u64,
  }, // Editor → App (not bindable)
  ApplyFormattedQuery {
    lines: Vec<String>,
    generation: u64,
  }, // App → Editor
  FormatQueryFailed {
    message: String,
    generation: u64,
  }, // App + Editor
  Query(Vec<String>, bool, bool), // (query_lines, execution_confirmed, bypass_parser)
  MenuPreview(MenuPreview, MenuTarget), // (preview, target)
  QueryToEditor(Vec<String>),
  ClearHistory,
  AbortQuery,
  FocusMenu,
  FocusEditor,
  FocusHistory,
  FocusData,
  FocusFavorites,
  FocusConnections,
  CycleFocusForwards,
  CycleFocusBackwards,
  IncreaseSectionSize,
  DecreaseSectionSize,
  ToggleDataFullscreen,
  ToggleSchema,
  LoadMenu,
  SwitchConnection(String),
  NewConnection,
  EditConnection,
  TestConnection,
  CopyData(String),
  RequestExportData(i64),
  ExportData(ExportFormat, bool), // (format, headers)
  ExportDataFinished,
  RequestYankAll(i64),
  YankAll,
  RequestSaveFavorite(Vec<String>),
  SaveFavorite(String, Vec<String>),
  DeleteFavorite(String),
}

impl Action {
  fn human_label(&self) -> Option<&'static str> {
    Some(match self {
      Action::SubmitEditorQuery => "Run current",
      Action::SubmitEditorQueryBypassParser => "Run without parser",
      Action::SubmitEditorBuffer => "Run buffer",
      Action::SubmitHistoryQuery => "Run selected",
      Action::ExplainEditorQuery => "Explain plan",
      Action::ExplainAnalyzeEditorQuery => "Explain analyze",
      Action::FormatQuery => "Format",
      Action::AbortQuery => "Abort",
      Action::Help => "Help",
      Action::ShowCommandPalette => "Commands",
      Action::FocusMenu => "Focus Schema",
      Action::FocusEditor => "Focus Query",
      Action::FocusData => "Focus Results",
      Action::FocusHistory => "Focus History",
      Action::FocusFavorites => "Focus Favorites",
      Action::FocusConnections => "Connections",
      Action::NewConnection => "New Connection",
      Action::EditConnection => "Edit Connection",
      Action::TestConnection => "Test Connection",
      Action::CycleFocusForwards => "Next pane",
      Action::CycleFocusBackwards => "Previous pane",
      Action::ToggleDataFullscreen => "Toggle fullscreen",
      Action::ToggleSchema => "Toggle Schema",
      Action::IncreaseSectionSize => "Widen pane",
      Action::DecreaseSectionSize => "Narrow pane",
      Action::ShowDataOutput => "Show Output",
      Action::ShowDataResults => "Show Results",
      Action::PrevResultTab => "Previous result",
      Action::NextResultTab => "Next result",
      Action::CloseResultTab => "Close result",
      Action::ClearExecutionLog => "Clear Output",
      Action::RequestExternalEditor => "External editor",
      Action::ShowConsoleChooser => "Consoles",
      Action::Quit => "Quit",
      Action::LoadMenu => "Reload Schema",
      Action::TriggerCompletion => "Complete",
      Action::NavigateToObject => "Go to Object",
      _ => return None,
    })
  }

  pub fn help_label(&self) -> String {
    self.human_label().map(str::to_owned).unwrap_or_else(|| self.to_string())
  }

  /// Bindable user-facing actions, excluding the palette itself.
  pub fn palette_eligible(&self) -> bool {
    !matches!(self, Action::ShowCommandPalette) && self.human_label().is_some()
  }
}
