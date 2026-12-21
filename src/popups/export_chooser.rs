use crossterm::event::KeyCode;
use ratatui::{
  style::Style,
  text::{Line, Span, Text},
};

use super::{PopUp, PopUpKind, PopUpPayload};
use crate::action::ExportFormat;

const OPTIONS: [ExportFormat; 2] = [ExportFormat::CSV, ExportFormat::JSON];

#[derive(Debug)]
pub struct ExportChooser {
  row_count: i64,
  selected: usize,
  headers: bool,
}

impl ExportChooser {
  pub fn new(row_count: i64) -> Self {
    Self { row_count, selected: 0, headers: true }
  }

  fn selected_format(&self) -> ExportFormat {
    OPTIONS[self.selected]
  }
}

impl PopUp for ExportChooser {
  fn handle_key_events(
    &mut self,
    key: crossterm::event::KeyEvent,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Char('j') | KeyCode::Down => {
        self.selected = (self.selected + 1) % OPTIONS.len();
        Ok(None)
      },
      KeyCode::Char('k') | KeyCode::Up => {
        self.selected = self.selected.checked_sub(1).unwrap_or(OPTIONS.len() - 1);
        Ok(None)
      },
      KeyCode::Char('h') | KeyCode::Char('H') => {
        self.headers = !self.headers;
        Ok(None)
      },
      KeyCode::Enter => Ok(Some(PopUpPayload::ChooseExport {
        format: self.selected_format(),
        row_count: self.row_count,
        headers: self.headers,
      })),
      KeyCode::Esc => Ok(Some(PopUpPayload::Cancel)),
      _ => Ok(None),
    }
  }

  fn get_cta_text(&self, _app_state: &crate::app::AppState) -> String {
    let mut lines = vec!["Export".to_owned()];
    for (index, format) in OPTIONS.iter().enumerate() {
      let marker = if index == self.selected { '>' } else { ' ' };
      lines.push(format!("{marker} {format}"));
    }
    lines.join("\n")
  }

  fn get_cta(&self, _app_state: &crate::app::AppState) -> Text<'static> {
    let mut lines = vec![Line::from("Export")];
    for (index, format) in OPTIONS.iter().enumerate() {
      let marker = if index == self.selected { '>' } else { ' ' };
      let style = if index == self.selected { Style::default() } else { Style::new().dim() };
      lines.push(Line::from(Span::styled(format!("{marker} {format}"), style)));
    }
    Text::from(lines)
  }

  fn get_actions_text(&self, _app_state: &crate::app::AppState) -> String {
    let headers = if self.headers { "on" } else { "off" };
    format!("H headers {headers}  J/K move  ENTER export  ESC cancel")
  }

  fn get_title(&self) -> &'static str {
    " Export "
  }

  fn kind(&self) -> PopUpKind {
    PopUpKind::List
  }

  fn area_percent(&self) -> (u16, u16) {
    (50, 45)
  }

  fn cta_percent(&self) -> u16 {
    70
  }
}

#[cfg(test)]
mod tests {
  use crossterm::event::{KeyCode, KeyEvent};

  use super::*;
  use crate::components::app_state_with_focus;
  use crate::focus::Focus;

  #[test]
  fn enter_emits_csv_by_default() {
    let mut chooser = ExportChooser::new(3);
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload = chooser.handle_key_events(KeyEvent::from(KeyCode::Enter), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::ChooseExport {
        format: ExportFormat::CSV,
        row_count: 3,
        headers: true,
      }) => {},
      Some(PopUpPayload::ChooseExport { .. }) => panic!("expected CSV export with headers on"),
      Some(_) => panic!("expected ChooseExport"),
      None => panic!("expected a payload"),
    }
  }

  #[test]
  fn j_then_enter_emits_json() {
    let mut chooser = ExportChooser::new(8);
    let mut state = app_state_with_focus(Focus::PopUp);
    chooser.handle_key_events(KeyEvent::from(KeyCode::Char('j')), &mut state).unwrap();
    let payload = chooser.handle_key_events(KeyEvent::from(KeyCode::Enter), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::ChooseExport {
        format: ExportFormat::JSON,
        row_count: 8,
        headers: true,
      }) => {},
      Some(PopUpPayload::ChooseExport { .. }) => panic!("expected JSON export with headers on"),
      Some(_) => panic!("expected ChooseExport"),
      None => panic!("expected a payload"),
    }
  }

  #[test]
  fn esc_cancels() {
    let mut chooser = ExportChooser::new(1);
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload = chooser.handle_key_events(KeyEvent::from(KeyCode::Esc), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::Cancel)));
  }

  #[test]
  fn title_is_export() {
    assert_eq!(ExportChooser::new(1).get_title(), " Export ");
  }

  #[test]
  fn h_toggles_headers_off() {
    let mut chooser = ExportChooser::new(2);
    let mut state = app_state_with_focus(Focus::PopUp);
    assert!(chooser.get_actions_text(&state).contains("headers on"));
    chooser.handle_key_events(KeyEvent::from(KeyCode::Char('h')), &mut state).unwrap();
    assert!(chooser.get_actions_text(&state).contains("headers off"));
    let payload = chooser.handle_key_events(KeyEvent::from(KeyCode::Enter), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::ChooseExport { headers: false, format: ExportFormat::CSV, .. }) => {},
      Some(PopUpPayload::ChooseExport { .. }) => panic!("expected headers off"),
      Some(_) => panic!("expected ChooseExport"),
      None => panic!("expected a payload"),
    }
  }
}
