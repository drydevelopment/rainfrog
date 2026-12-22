use crossterm::event::KeyCode;

use super::{PopUp, PopUpPayload};
use crate::action::ExportFormat;

#[derive(Debug)]
pub struct ConfirmExport {
  row_count: i64,
  format: ExportFormat,
  headers: bool,
}

impl ConfirmExport {
  pub fn new(row_count: i64, format: ExportFormat, headers: bool) -> Self {
    Self { row_count, format, headers }
  }
}

impl PopUp for ConfirmExport {
  fn handle_key_events(
    &mut self,
    key: crossterm::event::KeyEvent,
    app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Char('Y') => Ok(Some(PopUpPayload::ConfirmExport {
        confirmed: true,
        format: self.format,
        headers: self.headers,
      })),
      KeyCode::Char('N') | KeyCode::Esc => Ok(Some(PopUpPayload::ConfirmExport {
        confirmed: false,
        format: self.format,
        headers: self.headers,
      })),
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

#[cfg(test)]
mod tests {
  use crossterm::event::{KeyCode, KeyEvent};

  use super::*;
  use crate::components::app_state_with_focus;
  use crate::focus::Focus;

  #[test]
  fn yes_keeps_format_and_headers() {
    let mut confirm = ConfirmExport::new(10_000, ExportFormat::JSON, false);
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload =
      confirm.handle_key_events(KeyEvent::from(KeyCode::Char('Y')), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::ConfirmExport {
        confirmed: true,
        format: ExportFormat::JSON,
        headers: false,
      }) => {},
      Some(PopUpPayload::ConfirmExport { .. }) => panic!("expected JSON without headers"),
      Some(_) => panic!("expected ConfirmExport"),
      None => panic!("expected a payload"),
    }
  }
}
