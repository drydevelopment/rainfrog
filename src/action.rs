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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Display, Deserialize)]
pub enum ExportFormat {
  CSV,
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
  ShowExecuteChooser {
    options: Vec<crate::sql_script::ExecuteChoice>,
    bypass: bool,
  },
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
  CycleFocusForwards,
  CycleFocusBackwards,
  IncreaseSectionSize,
  DecreaseSectionSize,
  ToggleDataFullscreen,
  LoadMenu,
  CopyData(String),
  RequestExportData(i64),
  ExportData(ExportFormat),
  ExportDataFinished,
  RequestYankAll(i64),
  YankAll,
  RequestSaveFavorite(Vec<String>),
  SaveFavorite(String, Vec<String>),
  DeleteFavorite(String),
}

impl Action {
  pub fn help_label(&self) -> String {
    match self {
      Action::SubmitEditorQuery => "Run current".to_owned(),
      Action::SubmitEditorQueryBypassParser => "Run without parser".to_owned(),
      Action::SubmitEditorBuffer => "Run buffer".to_owned(),
      Action::FormatQuery => "Format".to_owned(),
      Action::AbortQuery => "Abort".to_owned(),
      Action::Help => "Help".to_owned(),
      Action::ShowCommandPalette => "Commands".to_owned(),
      Action::FocusMenu => "Focus Schema".to_owned(),
      Action::FocusEditor => "Focus Query".to_owned(),
      Action::FocusData => "Focus Results".to_owned(),
      Action::FocusHistory => "Focus History".to_owned(),
      Action::FocusFavorites => "Focus Favorites".to_owned(),
      Action::CycleFocusForwards => "Next pane".to_owned(),
      Action::CycleFocusBackwards => "Previous pane".to_owned(),
      Action::ToggleDataFullscreen => "Toggle fullscreen".to_owned(),
      Action::IncreaseSectionSize => "Widen pane".to_owned(),
      Action::DecreaseSectionSize => "Narrow pane".to_owned(),
      Action::ShowDataOutput => "Show Output".to_owned(),
      Action::ShowDataResults => "Show Results".to_owned(),
      Action::PrevResultTab => "Previous result".to_owned(),
      Action::NextResultTab => "Next result".to_owned(),
      Action::CloseResultTab => "Close result".to_owned(),
      Action::ClearExecutionLog => "Clear Output".to_owned(),
      Action::RequestExternalEditor => "External editor".to_owned(),
      Action::Quit => "Quit".to_owned(),
      Action::LoadMenu => "Reload Schema".to_owned(),
      Action::TriggerCompletion => "Complete".to_owned(),
      other => other.to_string(),
    }
  }

  /// Bindable user-facing actions, excluding the palette itself.
  pub fn palette_eligible(&self) -> bool {
    matches!(
      self,
      Action::SubmitEditorQuery
        | Action::SubmitEditorQueryBypassParser
        | Action::SubmitEditorBuffer
        | Action::FormatQuery
        | Action::AbortQuery
        | Action::Help
        | Action::FocusMenu
        | Action::FocusEditor
        | Action::FocusHistory
        | Action::FocusData
        | Action::FocusFavorites
        | Action::CycleFocusForwards
        | Action::CycleFocusBackwards
        | Action::ToggleDataFullscreen
        | Action::IncreaseSectionSize
        | Action::DecreaseSectionSize
        | Action::ShowDataOutput
        | Action::ShowDataResults
        | Action::PrevResultTab
        | Action::NextResultTab
        | Action::CloseResultTab
        | Action::ClearExecutionLog
        | Action::RequestExternalEditor
        | Action::Quit
        | Action::LoadMenu
        | Action::TriggerCompletion
    )
  }
}
