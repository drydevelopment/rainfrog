use crossterm::event::KeyCode;
use ratatui::text::Text;

use super::{PopUp, PopUpKind, PopUpPayload};

#[derive(Debug)]
pub struct ConsoleChooser {
  names: Vec<String>,
  selected: usize,
}

impl ConsoleChooser {
  pub fn new(names: Vec<String>, selected: usize) -> Self {
    let selected = selected.min(names.len().saturating_sub(1));
    Self { names, selected }
  }
}

impl PopUp for ConsoleChooser {
  fn handle_key_events(
    &mut self,
    key: crossterm::event::KeyEvent,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Char('j') | KeyCode::Down => {
        if !self.names.is_empty() {
          self.selected = (self.selected + 1) % self.names.len();
        }
        Ok(None)
      },
      KeyCode::Char('k') | KeyCode::Up => {
        if !self.names.is_empty() {
          self.selected = self.selected.checked_sub(1).unwrap_or(self.names.len() - 1);
        }
        Ok(None)
      },
      KeyCode::Enter => {
        if self.names.is_empty() {
          return Ok(Some(PopUpPayload::Cancel));
        }
        Ok(Some(PopUpPayload::SelectConsole(self.selected)))
      },
      KeyCode::Char('n') => Ok(Some(PopUpPayload::NewConsole)),
      KeyCode::Char('x') => {
        if self.names.len() <= 1 {
          return Ok(None);
        }
        Ok(Some(PopUpPayload::CloseConsole(self.selected)))
      },
      KeyCode::Esc => Ok(Some(PopUpPayload::Cancel)),
      _ => Ok(None),
    }
  }

  fn get_cta_text(&self, _app_state: &crate::app::AppState) -> String {
    if self.names.is_empty() {
      return "Consoles".to_owned();
    }
    let mut lines = vec!["Consoles".to_owned()];
    for (index, name) in self.names.iter().enumerate() {
      let marker = if index == self.selected { '>' } else { ' ' };
      lines.push(format!("{marker} {name}"));
    }
    lines.join("\n")
  }

  fn get_actions_text(&self, _app_state: &crate::app::AppState) -> String {
    "N new  X close  ENTER select  ESC cancel".to_owned()
  }

  fn get_cta(&self, app_state: &crate::app::AppState) -> Text<'static> {
    Text::from(self.get_cta_text(app_state))
  }

  fn get_title(&self) -> &'static str {
    " Consoles "
  }

  fn kind(&self) -> PopUpKind {
    PopUpKind::List
  }

  fn area_percent(&self) -> (u16, u16) {
    (50, 55)
  }

  fn cta_percent(&self) -> u16 {
    75
  }
}

#[cfg(test)]
mod tests {
  use crossterm::event::{KeyCode, KeyEvent};

  use super::*;
  use crate::components::app_state_with_focus;
  use crate::focus::Focus;

  fn chooser() -> ConsoleChooser {
    ConsoleChooser::new(vec!["Scratch 1".into(), "Scratch 2".into()], 0)
  }

  #[test]
  fn enter_selects_the_highlighted_console() {
    let mut chooser = chooser();
    let mut state = app_state_with_focus(Focus::PopUp);
    chooser.handle_key_events(KeyEvent::from(KeyCode::Char('j')), &mut state).unwrap();
    let payload = chooser.handle_key_events(KeyEvent::from(KeyCode::Enter), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::SelectConsole(1))));
  }

  #[test]
  fn n_requests_a_new_console() {
    let mut chooser = chooser();
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload =
      chooser.handle_key_events(KeyEvent::from(KeyCode::Char('n')), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::NewConsole)));
  }

  #[test]
  fn x_does_not_close_the_last_console() {
    let mut chooser = ConsoleChooser::new(vec!["Scratch 1".into()], 0);
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload =
      chooser.handle_key_events(KeyEvent::from(KeyCode::Char('x')), &mut state).unwrap();
    assert!(payload.is_none());
  }

  #[test]
  fn x_closes_the_highlighted_console() {
    let mut chooser = chooser();
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload =
      chooser.handle_key_events(KeyEvent::from(KeyCode::Char('x')), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::CloseConsole(0))));
  }
}
