use crossterm::event::KeyCode;

use super::{PopUp, PopUpPayload};

#[derive(Debug)]
pub struct RenameConsole {
  index: usize,
  name: String,
  existing_names: Vec<String>,
}

impl RenameConsole {
  pub fn new(index: usize, current_name: String, existing_names: Vec<String>) -> Self {
    Self { index, name: current_name, existing_names }
  }

  fn push_char(&mut self, c: char) {
    // Same rules as NameFavorite: letters (including unicode), digits, `_`, `-`.
    if c.is_whitespace()
      || c.is_ascii_whitespace()
      || (c.is_ascii_punctuation() && c != '_' && c != '-')
    {
      return;
    }
    self.name.push(c);
  }

  fn push_input(&mut self, input: &str) {
    for c in input.chars() {
      self.push_char(c);
    }
  }

  fn collision(&self) -> bool {
    let name = self.name.trim();
    self
      .existing_names
      .iter()
      .enumerate()
      .any(|(i, existing)| i != self.index && existing.as_str().trim() == name)
  }
}

impl PopUp for RenameConsole {
  fn handle_key_events(
    &mut self,
    key: crossterm::event::KeyEvent,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Char(c) => {
        self.push_char(c);
        Ok(None)
      },
      KeyCode::Enter => {
        let name = self.name.trim();
        if name.is_empty() || self.collision() {
          return Ok(None);
        }
        Ok(Some(PopUpPayload::RenamedConsole { index: self.index, name: name.to_string() }))
      },
      KeyCode::Esc => Ok(Some(PopUpPayload::Cancel)),
      KeyCode::Backspace => {
        if !self.name.is_empty() {
          self.name.pop();
        }
        Ok(None)
      },
      _ => Ok(None),
    }
  }

  fn handle_paste_events(
    &mut self,
    text: &str,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<()> {
    self.push_input(text);
    Ok(())
  }

  fn get_cta_text(&self, _app_state: &crate::app::AppState) -> String {
    "Input a name for the console and then press [Enter]; press [Esc] to cancel. No spaces or special characters allowed.".to_string()
  }

  fn get_actions_text(&self, _app_state: &crate::app::AppState) -> String {
    format!(
      "{}{}",
      self.name,
      if self.collision() { " (a console with this name already exists)" } else { "" }
    )
  }

  fn get_title(&self) -> &'static str {
    " Rename "
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{components::app_state_with_focus, focus::Focus};

  fn popup() -> RenameConsole {
    RenameConsole::new(1, "Scratch 2".into(), vec!["Scratch 1".into(), "Scratch 2".into()])
  }

  #[test]
  fn enter_keeps_the_current_name() {
    let mut popup = popup();
    let mut app_state = app_state_with_focus(Focus::PopUp);
    let key = crossterm::event::KeyEvent::from(KeyCode::Enter);
    let payload = popup.handle_key_events(key, &mut app_state).unwrap();
    assert!(matches!(
      payload,
      Some(PopUpPayload::RenamedConsole { index: 1, name }) if name == "Scratch 2"
    ));
  }

  #[test]
  fn collision_is_rejected() {
    let mut popup =
      RenameConsole::new(1, "Scratch 2".into(), vec!["users".into(), "Scratch 2".into()]);
    let mut app_state = app_state_with_focus(Focus::PopUp);
    while !popup.name.is_empty() {
      popup
        .handle_key_events(crossterm::event::KeyEvent::from(KeyCode::Backspace), &mut app_state)
        .unwrap();
    }
    popup.handle_paste_events("users", &mut app_state).unwrap();
    let payload = popup
      .handle_key_events(crossterm::event::KeyEvent::from(KeyCode::Enter), &mut app_state)
      .unwrap();
    assert!(payload.is_none());
    assert!(popup.get_actions_text(&app_state).contains("already exists"));
  }

  #[test]
  fn pasted_name_is_sanitized() {
    let mut popup = RenameConsole::new(0, String::new(), vec![String::new()]);
    let mut app_state = app_state_with_focus(Focus::PopUp);
    popup.handle_paste_events("my console!?_v2-東京\n", &mut app_state).unwrap();
    let Some(PopUpPayload::RenamedConsole { name, .. }) = popup
      .handle_key_events(crossterm::event::KeyEvent::from(KeyCode::Enter), &mut app_state)
      .unwrap()
    else {
      panic!("expected a renamed console");
    };
    assert_eq!(name, "myconsole_v2-東京");
  }

  #[test]
  fn empty_enter_is_a_noop() {
    let mut popup = RenameConsole::new(0, String::new(), vec!["Scratch 1".into()]);
    let mut app_state = app_state_with_focus(Focus::PopUp);
    let payload = popup
      .handle_key_events(crossterm::event::KeyEvent::from(KeyCode::Enter), &mut app_state)
      .unwrap();
    assert!(payload.is_none());
  }
}
