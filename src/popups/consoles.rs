use crossterm::event::KeyCode;
use ratatui::text::Text;

use super::{PopUp, PopUpKind, PopUpPayload};
use crate::components::editor::MAX_CONSOLES;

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
      KeyCode::Char('n') => {
        if self.names.len() >= MAX_CONSOLES {
          return Ok(Some(PopUpPayload::ConsoleCapReached));
        }
        Ok(Some(PopUpPayload::NewConsole))
      },
      KeyCode::Char('x') => {
        if self.names.len() <= 1 {
          return Ok(None);
        }
        Ok(Some(PopUpPayload::CloseConsole(self.selected)))
      },
      KeyCode::Char('r') => {
        let Some(current_name) = self.names.get(self.selected).cloned() else {
          return Ok(None);
        };
        Ok(Some(PopUpPayload::RenameConsole {
          index: self.selected,
          current_name,
          names: self.names.clone(),
        }))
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
    "N new  X close  R rename  ENTER select  ESC cancel".to_owned()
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

  #[test]
  fn r_starts_rename_for_the_highlighted_console() {
    let mut chooser = chooser();
    let mut state = app_state_with_focus(Focus::PopUp);
    chooser.handle_key_events(KeyEvent::from(KeyCode::Char('j')), &mut state).unwrap();
    let payload =
      chooser.handle_key_events(KeyEvent::from(KeyCode::Char('r')), &mut state).unwrap();
    assert!(matches!(
      payload,
      Some(PopUpPayload::RenameConsole { index: 1, current_name, .. })
        if current_name == "Scratch 2"
    ));
  }

  #[test]
  fn n_at_the_cap_does_not_create() {
    let names: Vec<String> = (1..=MAX_CONSOLES).map(|n| format!("Scratch {n}")).collect();
    let mut chooser = ConsoleChooser::new(names, 0);
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload =
      chooser.handle_key_events(KeyEvent::from(KeyCode::Char('n')), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::ConsoleCapReached)));
  }
}
