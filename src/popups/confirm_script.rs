use crossterm::event::KeyCode;

use super::{PopUp, PopUpKind, PopUpPayload};

#[derive(Debug)]
pub struct ConfirmScript {
  statements: Vec<String>,
  types: Vec<String>,
  bypass: bool,
}

impl ConfirmScript {
  pub fn new(statements: Vec<String>, types: Vec<String>, bypass: bool) -> Self {
    Self { statements, types, bypass }
  }
}

impl PopUp for ConfirmScript {
  fn handle_key_events(
    &mut self,
    key: crossterm::event::KeyEvent,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Char('Y') => Ok(Some(PopUpPayload::ConfirmScript {
        statements: self.statements.clone(),
        bypass: self.bypass,
      })),
      KeyCode::Char('N') | KeyCode::Esc => Ok(Some(PopUpPayload::Cancel)),
      _ => Ok(None),
    }
  }

  fn get_cta_text(&self, _app_state: &crate::app::AppState) -> String {
    let types =
      if self.types.is_empty() { "dangerous statements".to_owned() } else { self.types.join(", ") };
    format!("This script includes {}. Run all {} statements?", types, self.statements.len())
  }

  fn get_actions_text(&self, _app_state: &crate::app::AppState) -> String {
    "[Y]es to run all | [N]o to cancel".to_owned()
  }

  fn kind(&self) -> PopUpKind {
    PopUpKind::Danger
  }
}

#[cfg(test)]
mod tests {
  use ratatui::style::Color;

  use super::*;
  use crate::popups::PopUp;

  #[test]
  fn confirm_script_uses_a_red_border() {
    let popup = ConfirmScript::new(vec!["drop t;".into()], vec!["DROP".into()], false);
    assert_eq!(popup.kind(), PopUpKind::Danger);
    assert_eq!(popup.border_style(&crate::theme::Theme::default()).fg, Some(Color::Red));
  }
}
