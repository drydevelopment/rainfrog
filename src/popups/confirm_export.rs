use crossterm::event::KeyCode;

use super::{PopUp, PopUpPayload};
use crate::action::ExportFormat;

#[derive(Debug)]
pub struct ConfirmExport {
  row_count: i64,
  format: ExportFormat,
}

impl ConfirmExport {
  pub fn new(row_count: i64, format: ExportFormat) -> Self {
    Self { row_count, format }
  }
}

impl PopUp for ConfirmExport {
  fn handle_key_events(
    &mut self,
    key: crossterm::event::KeyEvent,
    app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Char('Y') => {
        Ok(Some(PopUpPayload::ConfirmExport { confirmed: true, format: self.format }))
      },
      KeyCode::Char('N') | KeyCode::Esc => {
        Ok(Some(PopUpPayload::ConfirmExport { confirmed: false, format: self.format }))
      },
      _ => Ok(None),
    }
  }

  fn get_cta_text(&self, app_state: &crate::app::AppState) -> String {
    format!(
      "Are you sure you want to export {} rows? Exporting too many rows may cause the app to hang.",
      self.row_count,
    )
  }

  fn get_actions_text(&self, app_state: &crate::app::AppState) -> String {
    "[Y]es to confirm | [N]o to cancel".to_string()
  }
}
