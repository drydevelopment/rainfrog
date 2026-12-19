use crossterm::event::KeyCode;

use super::{PopUp, PopUpPayload};
use crate::sql_script::ExecuteChoice;

#[derive(Debug)]
pub struct ExecuteChooser {
  options: Vec<ExecuteChoice>,
  selected: usize,
  bypass: bool,
}

impl ExecuteChooser {
  pub fn new(options: Vec<ExecuteChoice>, bypass: bool) -> Self {
    let selected = options.iter().position(|choice| choice.current).unwrap_or(0);
    Self { options, selected, bypass }
  }
}

impl PopUp for ExecuteChooser {
  fn handle_key_events(
    &mut self,
    key: crossterm::event::KeyEvent,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Char('j') | KeyCode::Down => {
        if !self.options.is_empty() {
          self.selected = (self.selected + 1) % self.options.len();
        }
        Ok(None)
      },
      KeyCode::Char('k') | KeyCode::Up => {
        if !self.options.is_empty() {
          self.selected = self.selected.checked_sub(1).unwrap_or(self.options.len() - 1);
        }
        Ok(None)
      },
      KeyCode::Enter => {
        let Some(choice) = self.options.get(self.selected) else {
          return Ok(Some(PopUpPayload::Cancel));
        };
        Ok(Some(PopUpPayload::SubmitQuery {
          query: choice.query.clone(),
          bypass: self.bypass,
          buffer: choice.buffer,
        }))
      },
      KeyCode::Esc => Ok(Some(PopUpPayload::Cancel)),
      _ => Ok(None),
    }
  }

  fn get_cta_text(&self, _app_state: &crate::app::AppState) -> String {
    if self.options.is_empty() {
      return "Execute".to_owned();
    }
    let mut lines = vec!["Execute".to_owned()];
    for (index, choice) in self.options.iter().enumerate() {
      let marker = if index == self.selected { '>' } else { ' ' };
      lines.push(format!("{marker} {}", choice.label));
    }
    lines.join("\n")
  }

  fn get_actions_text(&self, _app_state: &crate::app::AppState) -> String {
    "[j/k] move | [Enter] run | [Esc] cancel".to_owned()
  }

  fn get_title(&self) -> &'static str {
    " Execute "
  }

  fn area_percent(&self) -> (u16, u16) {
    (60, 55)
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

  #[test]
  fn enter_on_buffer_choice_marks_buffer() {
    let options = vec![
      ExecuteChoice {
        label: "select 1".into(),
        query: "select 1;".into(),
        current: true,
        buffer: false,
      },
      ExecuteChoice {
        label: "entire buffer".into(),
        query: "select 1;\nselect 2;".into(),
        current: false,
        buffer: true,
      },
    ];
    let mut chooser = ExecuteChooser::new(options, false);
    let mut state = app_state_with_focus(Focus::PopUp);
    chooser.handle_key_events(KeyEvent::from(KeyCode::Char('j')), &mut state).unwrap();
    let payload = chooser.handle_key_events(KeyEvent::from(KeyCode::Enter), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::SubmitQuery { buffer: true, query, .. }) => {
        assert!(query.contains("select 2"));
      },
      Some(PopUpPayload::SubmitQuery { buffer: false, .. }) => {
        panic!("expected buffer submit, got a single-statement submit");
      },
      Some(_) => panic!("expected buffer submit"),
      None => panic!("expected a payload"),
    }
  }
}
