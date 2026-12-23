use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{PopUp, PopUpKind, PopUpPayload};
use crate::keyring::Password;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PasswordPhase {
  Enter,
  Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PasswordPurpose {
  Switch,
  Test,
}

pub struct PasswordPrompt {
  name: String,
  username: String,
  password: String,
  phase: PasswordPhase,
  purpose: PasswordPurpose,
}

impl PasswordPrompt {
  pub fn new(name: String, username: String) -> Self {
    Self {
      name,
      username,
      password: String::new(),
      phase: PasswordPhase::Enter,
      purpose: PasswordPurpose::Switch,
    }
  }

  pub fn for_test(name: String, username: String) -> Self {
    Self {
      name,
      username,
      password: String::new(),
      phase: PasswordPhase::Enter,
      purpose: PasswordPurpose::Test,
    }
  }

  fn masked(&self) -> String {
    "*".repeat(self.password.chars().count())
  }

  fn push_char(&mut self, c: char) {
    if self.phase == PasswordPhase::Enter && !c.is_control() {
      self.password.push(c);
    }
  }

  fn password_payload(&self, save: bool) -> PopUpPayload {
    let name = self.name.clone();
    let password = Password::new(self.password.clone());
    match self.purpose {
      PasswordPurpose::Switch => PopUpPayload::SwitchWithPassword { name, password, save },
      PasswordPurpose::Test => PopUpPayload::TestWithPassword { name, password, save },
    }
  }
}

impl PopUp for PasswordPrompt {
  fn captures_key(&self, key: KeyEvent) -> bool {
    !matches!(key.code, KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL))
  }

  fn handle_key_events(
    &mut self,
    key: KeyEvent,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match (self.phase, key.code) {
      (_, KeyCode::Esc) => Ok(Some(PopUpPayload::Cancel)),
      (PasswordPhase::Enter, KeyCode::Char(c)) => {
        self.push_char(c);
        Ok(None)
      },
      (PasswordPhase::Enter, KeyCode::Backspace) => {
        self.password.pop();
        Ok(None)
      },
      (PasswordPhase::Enter, KeyCode::Enter) => {
        if self.password.is_empty() {
          return Ok(None);
        }
        self.phase = PasswordPhase::Save;
        Ok(None)
      },
      (PasswordPhase::Save, KeyCode::Char('Y') | KeyCode::Char('y') | KeyCode::Enter) => {
        Ok(Some(self.password_payload(true)))
      },
      (PasswordPhase::Save, KeyCode::Char('N') | KeyCode::Char('n')) => {
        Ok(Some(self.password_payload(false)))
      },
      _ => Ok(None),
    }
  }

  fn handle_paste_events(
    &mut self,
    text: &str,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<()> {
    if self.phase == PasswordPhase::Enter {
      for c in text.chars() {
        self.push_char(c);
      }
    }
    Ok(())
  }

  fn get_title(&self) -> &'static str {
    " Password "
  }

  fn kind(&self) -> PopUpKind {
    PopUpKind::Confirm
  }

  fn get_cta_text(&self, _app_state: &crate::app::AppState) -> String {
    match self.phase {
      PasswordPhase::Enter => {
        format!("Enter the password for {}@{}.", self.username, self.name)
      },
      PasswordPhase::Save => "Save password (Y/n)".to_owned(),
    }
  }

  fn get_actions_text(&self, _app_state: &crate::app::AppState) -> String {
    match self.phase {
      PasswordPhase::Enter => self.masked(),
      PasswordPhase::Save => "[Y]es to save | [N]o for this session | [Esc] to cancel".to_owned(),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{components::app_state_with_focus, focus::Focus};

  fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
  }

  #[test]
  fn esc_from_password_entry_cancels_without_a_switch_payload() {
    let mut popup = PasswordPrompt::new("alpha".to_owned(), "doug".to_owned());
    let mut state = app_state_with_focus(Focus::PopUp);
    popup.handle_key_events(key(KeyCode::Char('s')), &mut state).unwrap();
    let payload = popup.handle_key_events(key(KeyCode::Esc), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::Cancel)));
  }

  #[test]
  fn empty_enter_stays_on_the_password_field() {
    let mut popup = PasswordPrompt::new("alpha".to_owned(), "doug".to_owned());
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload = popup.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    assert!(payload.is_none());
    assert_eq!(popup.phase, PasswordPhase::Enter);
  }

  #[test]
  fn enter_then_y_submits_password_to_save() {
    let mut popup = PasswordPrompt::new("alpha".to_owned(), "doug".to_owned());
    let mut state = app_state_with_focus(Focus::PopUp);
    popup.handle_key_events(key(KeyCode::Char('s')), &mut state).unwrap();
    popup.handle_key_events(key(KeyCode::Char('3')), &mut state).unwrap();
    popup.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    let payload = popup.handle_key_events(key(KeyCode::Char('Y')), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::SwitchWithPassword { name, password, save }) => {
        assert_eq!(name, "alpha");
        assert_eq!(password.as_ref(), "s3");
        assert!(save);
      },
      _ => panic!("expected SwitchWithPassword with save"),
    }
  }

  #[test]
  fn enter_then_n_skips_save() {
    let mut popup = PasswordPrompt::new("alpha".to_owned(), "doug".to_owned());
    let mut state = app_state_with_focus(Focus::PopUp);
    popup.handle_key_events(key(KeyCode::Char('x')), &mut state).unwrap();
    popup.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    let payload = popup.handle_key_events(key(KeyCode::Char('n')), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::SwitchWithPassword { password, save, .. }) => {
        assert_eq!(password.as_ref(), "x");
        assert!(!save);
      },
      _ => panic!("expected SwitchWithPassword without save"),
    }
  }

  #[test]
  fn save_confirm_enter_defaults_to_yes() {
    let mut popup = PasswordPrompt::new("alpha".to_owned(), "doug".to_owned());
    let mut state = app_state_with_focus(Focus::PopUp);
    popup.handle_key_events(key(KeyCode::Char('p')), &mut state).unwrap();
    popup.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    let payload = popup.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::SwitchWithPassword { save: true, .. })));
  }

  #[test]
  fn esc_from_save_confirm_cancels() {
    let mut popup = PasswordPrompt::new("alpha".to_owned(), "doug".to_owned());
    let mut state = app_state_with_focus(Focus::PopUp);
    popup.handle_key_events(key(KeyCode::Char('p')), &mut state).unwrap();
    popup.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    let payload = popup.handle_key_events(key(KeyCode::Esc), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::Cancel)));
  }

  #[test]
  fn actions_text_masks_the_secret() {
    let mut popup = PasswordPrompt::new("alpha".to_owned(), "doug".to_owned());
    let state = app_state_with_focus(Focus::PopUp);
    popup.password = "secret".to_owned();
    let actions = popup.get_actions_text(&state);
    assert_eq!(actions, "******");
    assert!(!actions.contains("secret"));
    assert!(popup.get_cta_text(&state).contains("doug@alpha"));
  }

  #[test]
  fn for_test_emits_test_with_password() {
    let mut popup = PasswordPrompt::for_test("alpha".to_owned(), "doug".to_owned());
    let mut state = app_state_with_focus(Focus::PopUp);
    popup.handle_key_events(key(KeyCode::Char('s')), &mut state).unwrap();
    popup.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    let payload = popup.handle_key_events(key(KeyCode::Char('N')), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::TestWithPassword { name, save, .. }) => {
        assert_eq!(name, "alpha");
        assert!(!save);
      },
      _ => panic!("expected TestWithPassword"),
    }
  }

  #[test]
  fn question_mark_is_captured_as_a_password_character() {
    let popup = PasswordPrompt::new("alpha".to_owned(), "doug".to_owned());
    assert!(popup.captures_key(key(KeyCode::Char('?'))));
    assert!(popup.captures_key(KeyEvent::from(KeyCode::F(1))));
    assert!(popup.captures_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE)));
    assert!(!popup.captures_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
  }
}
