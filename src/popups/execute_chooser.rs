use crossterm::event::KeyCode;
use ratatui::{
  style::Style,
  text::{Line, Span, Text},
};

use super::{PopUp, PopUpKind, PopUpPayload};
use crate::action::ExplainWrapMode;
use crate::sql_script::ExecuteChoice;

#[derive(Debug)]
pub struct ExecuteChooser {
  options: Vec<ExecuteChoice>,
  selected: usize,
  bypass: bool,
  wrap: Option<ExplainWrapMode>,
}

impl ExecuteChooser {
  pub fn new(options: Vec<ExecuteChoice>, bypass: bool, wrap: Option<ExplainWrapMode>) -> Self {
    let selected = options.iter().position(|choice| choice.current).unwrap_or(0);
    Self { options, selected, bypass, wrap }
  }

  fn heading(&self) -> &'static str {
    if self.wrap.is_some() { "Explain" } else { "Execute" }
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
          wrap: self.wrap,
        }))
      },
      KeyCode::Esc => Ok(Some(PopUpPayload::Cancel)),
      _ => Ok(None),
    }
  }

  fn get_cta_text(&self, _app_state: &crate::app::AppState) -> String {
    if self.options.is_empty() {
      return self.heading().to_owned();
    }
    let mut lines = vec![self.heading().to_owned()];
    for (index, choice) in self.options.iter().enumerate() {
      let marker = if index == self.selected { '>' } else { ' ' };
      lines.push(format!("{marker} {}", choice.label));
    }
    lines.join("\n")
  }

  fn get_cta(&self, _app_state: &crate::app::AppState) -> Text<'static> {
    if self.options.is_empty() {
      return Text::from(self.heading());
    }
    let mut lines = vec![Line::from(self.heading())];
    for (index, choice) in self.options.iter().enumerate() {
      let marker = if index == self.selected { '>' } else { ' ' };
      let content = format!("{marker} {}", choice.label);
      let style = if choice.buffer { Style::new().dim() } else { Style::default() };
      lines.push(Line::from(Span::styled(content, style)));
    }
    Text::from(lines)
  }

  fn get_actions_text(&self, _app_state: &crate::app::AppState) -> String {
    if self.wrap.is_some() {
      "J/K move  ENTER explain  ESC cancel".to_owned()
    } else {
      "J/K move  ENTER run  ESC cancel".to_owned()
    }
  }

  fn get_title(&self) -> &'static str {
    if self.wrap.is_some() { " Explain " } else { " Execute " }
  }

  fn kind(&self) -> PopUpKind {
    PopUpKind::List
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
        label: "Entire Buffer".into(),
        query: "select 1;\nselect 2;".into(),
        current: false,
        buffer: true,
      },
    ];
    let mut chooser = ExecuteChooser::new(options, false, None);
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

  #[test]
  fn explain_chooser_uses_explain_title() {
    let options = vec![ExecuteChoice {
      label: "select 1".into(),
      query: "select 1;".into(),
      current: true,
      buffer: false,
    }];
    let chooser = ExecuteChooser::new(options, false, Some(ExplainWrapMode::Plan));
    assert_eq!(chooser.get_title(), " Explain ");
    assert!(chooser.get_cta_text(&app_state_with_focus(Focus::PopUp)).starts_with("Explain"));
  }
}
