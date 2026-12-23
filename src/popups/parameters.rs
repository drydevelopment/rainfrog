use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
  layout::Constraint,
  style::{Modifier, Style},
  text::{Line, Span, Text},
};

use super::{PopUp, PopUpKind, PopUpPayload};
use crate::{
  cli::Driver,
  parameters::{Placeholder, script_parameter_plan, substitute_script},
};

#[derive(Debug)]
pub struct Parameters {
  statements: Vec<String>,
  per_statement_placeholders: Vec<Vec<Placeholder>>,
  fields: Vec<String>,
  values: Vec<String>,
  focused: usize,
  bypass: bool,
  script: bool,
}

impl Parameters {
  pub fn new(
    sql: Vec<String>,
    driver: Driver,
    bypass: bool,
    script: bool,
    last_values: &HashMap<String, String>,
  ) -> Self {
    let statements = if script { sql } else { vec![sql.join("\n")] };
    let plan = script_parameter_plan(&statements, driver);
    let values =
      plan.fields.iter().map(|field| last_values.get(field).cloned().unwrap_or_default()).collect();
    Self {
      statements,
      per_statement_placeholders: plan.per_statement,
      fields: plan.fields,
      values,
      focused: 0,
      bypass,
      script,
    }
  }

  fn focused_value_mut(&mut self) -> Option<&mut String> {
    self.values.get_mut(self.focused)
  }

  fn move_focus(&mut self, delta: isize) {
    if self.fields.is_empty() {
      return;
    }
    let len = self.fields.len() as isize;
    let next = (self.focused as isize + delta).rem_euclid(len);
    self.focused = next as usize;
  }

  fn insert_char(&mut self, ch: char) {
    if let Some(value) = self.focused_value_mut() {
      value.push(ch);
    }
  }

  fn insert_str(&mut self, text: &str) {
    if let Some(value) = self.focused_value_mut() {
      value.push_str(text);
    }
  }

  fn backspace(&mut self) {
    if let Some(value) = self.focused_value_mut() {
      value.pop();
    }
  }

  fn all_filled(&self) -> bool {
    !self.fields.is_empty() && self.values.iter().all(|value| !value.trim().is_empty())
  }

  fn values_by_label(&self) -> HashMap<String, String> {
    self.fields.iter().cloned().zip(self.values.iter().cloned()).collect()
  }

  fn label_width(&self) -> usize {
    self.fields.iter().map(String::len).max().unwrap_or(0)
  }

  fn field_prefix(&self, index: usize) -> String {
    let marker = if index == self.focused { '>' } else { ' ' };
    let field = self.fields.get(index).map(String::as_str).unwrap_or("");
    let value = self.values.get(index).map(String::as_str).unwrap_or("");
    format!("{marker} {:<width$}  {value}", field, width = self.label_width())
  }
}

const FRAGMENT_HINT: &str = "SQL fragments: 'text', 42, NULL, now()";

impl PopUp for Parameters {
  fn handle_key_events(
    &mut self,
    key: crossterm::event::KeyEvent,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Tab => {
        self.move_focus(1);
        Ok(None)
      },
      KeyCode::BackTab => {
        self.move_focus(-1);
        Ok(None)
      },
      KeyCode::Down => {
        self.move_focus(1);
        Ok(None)
      },
      KeyCode::Up => {
        self.move_focus(-1);
        Ok(None)
      },
      KeyCode::Enter => {
        if !self.all_filled() {
          return Ok(None);
        }
        let values = self.values_by_label();
        let statements =
          substitute_script(&self.statements, &self.per_statement_placeholders, &values);
        Ok(Some(PopUpPayload::SubmitParameters {
          statements,
          values,
          bypass: self.bypass,
          script: self.script,
        }))
      },
      KeyCode::Esc => Ok(Some(PopUpPayload::Cancel)),
      KeyCode::Backspace => {
        self.backspace();
        Ok(None)
      },
      KeyCode::Char(ch)
        if !key
          .modifiers
          .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) =>
      {
        self.insert_char(ch);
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
    self.insert_str(text);
    Ok(())
  }

  fn get_cta_text(&self, _app_state: &crate::app::AppState) -> String {
    let mut lines = vec![FRAGMENT_HINT.to_owned()];
    for index in 0..self.fields.len() {
      let mut line = self.field_prefix(index);
      if index == self.focused {
        line.push('|');
      }
      lines.push(line);
    }
    lines.join("\n")
  }

  fn get_cta(&self, app_state: &crate::app::AppState) -> Text<'static> {
    let mut lines =
      vec![Line::from(Span::styled(FRAGMENT_HINT, Style::default().fg(app_state.theme.muted)))];
    for index in 0..self.fields.len() {
      let style = if index == self.focused { Style::default() } else { Style::new().dim() };
      let mut spans = vec![Span::styled(self.field_prefix(index), style)];
      if index == self.focused {
        spans.push(Span::styled(" ", Style::default().add_modifier(Modifier::REVERSED)));
      }
      lines.push(Line::from(spans));
    }
    Text::from(lines)
  }

  fn get_actions_text(&self, _app_state: &crate::app::AppState) -> String {
    if self.all_filled() {
      "TAB next  ENTER run  ESC cancel".to_owned()
    } else {
      "TAB next  ENTER needs a value  ESC cancel".to_owned()
    }
  }

  fn get_title(&self) -> &'static str {
    " Parameters "
  }

  fn kind(&self) -> PopUpKind {
    PopUpKind::List
  }

  fn area_percent(&self) -> (u16, u16) {
    (50, 55)
  }

  fn area_height(&self) -> Constraint {
    Constraint::Length(8 + self.fields.len() as u16)
  }

  fn cta_percent(&self) -> u16 {
    80
  }
}

#[cfg(test)]
mod tests {
  use crossterm::event::{KeyCode, KeyEvent};

  use super::*;
  use crate::{cli::Driver, components::app_state_with_focus, focus::Focus};

  fn popup() -> Parameters {
    Parameters::new(vec!["select $1, :id".into()], Driver::Postgres, false, false, &HashMap::new())
  }

  fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::from(code)
  }

  #[test]
  fn title_is_parameters() {
    assert_eq!(popup().get_title(), " Parameters ");
  }

  #[test]
  fn enter_is_blocked_while_empty() {
    let mut parameters = popup();
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload = parameters.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    assert!(payload.is_none());
  }

  #[test]
  fn enter_is_blocked_for_whitespace_only() {
    let mut parameters = popup();
    let mut state = app_state_with_focus(Focus::PopUp);
    parameters.handle_key_events(key(KeyCode::Char(' ')), &mut state).unwrap();
    parameters.handle_key_events(key(KeyCode::Tab), &mut state).unwrap();
    parameters.handle_key_events(key(KeyCode::Char(' ')), &mut state).unwrap();
    let payload = parameters.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    assert!(payload.is_none());
  }

  #[test]
  fn tab_moves_and_jk_insert() {
    let mut parameters = popup();
    let mut state = app_state_with_focus(Focus::PopUp);
    parameters.handle_key_events(key(KeyCode::Char('1')), &mut state).unwrap();
    parameters.handle_key_events(key(KeyCode::Tab), &mut state).unwrap();
    parameters.handle_key_events(key(KeyCode::Char('j')), &mut state).unwrap();
    parameters.handle_key_events(key(KeyCode::Char('k')), &mut state).unwrap();
    assert_eq!(parameters.values, ["1", "jk"]);
  }

  #[test]
  fn q_inserts() {
    let mut parameters = popup();
    let mut state = app_state_with_focus(Focus::PopUp);
    parameters.handle_key_events(key(KeyCode::Char('q')), &mut state).unwrap();
    assert_eq!(parameters.values[0], "q");
  }

  #[test]
  fn enter_emits_filled_sql() {
    let mut parameters = popup();
    let mut state = app_state_with_focus(Focus::PopUp);
    parameters.handle_key_events(key(KeyCode::Char('1')), &mut state).unwrap();
    parameters.handle_key_events(key(KeyCode::Tab), &mut state).unwrap();
    parameters.handle_key_events(key(KeyCode::Char('2')), &mut state).unwrap();
    let payload = parameters.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::SubmitParameters { statements, bypass: false, script: false, values }) => {
        assert_eq!(statements, ["select 1, 2"]);
        assert_eq!(values.get("$1").map(String::as_str), Some("1"));
        assert_eq!(values.get(":id").map(String::as_str), Some("2"));
      },
      Some(_) => panic!("expected filled SubmitParameters"),
      None => panic!("expected a payload"),
    }
  }

  #[test]
  fn last_values_prefill_and_enter() {
    let last = HashMap::from([("$1".into(), "42".into()), (":id".into(), "NULL".into())]);
    let mut parameters =
      Parameters::new(vec!["select $1, :id".into()], Driver::Postgres, false, false, &last);
    let mut state = app_state_with_focus(Focus::PopUp);
    assert_eq!(parameters.values, ["42", "NULL"]);
    let payload = parameters.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::SubmitParameters { statements, .. }) => {
        assert_eq!(statements, ["select 42, NULL"]);
      },
      Some(_) => panic!("expected filled SubmitParameters"),
      None => panic!("expected a payload"),
    }
  }

  #[test]
  fn script_union_is_one_field_for_shared_dollar() {
    let parameters = Parameters::new(
      vec!["select $1;".into(), "select $1;".into()],
      Driver::Postgres,
      false,
      true,
      &HashMap::new(),
    );
    assert_eq!(parameters.fields, ["$1"]);
    assert_eq!(parameters.statements.len(), 2);
  }

  #[test]
  fn script_enter_substitutes_each_statement() {
    let mut parameters = Parameters::new(
      vec!["select $1;".into(), "select $1;".into()],
      Driver::Postgres,
      false,
      true,
      &HashMap::from([("$1".into(), "7".into())]),
    );
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload = parameters.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::SubmitParameters { statements, script: true, .. }) => {
        assert_eq!(statements, ["select 7;", "select 7;"]);
      },
      Some(_) => panic!("expected script SubmitParameters"),
      None => panic!("expected a payload"),
    }
  }

  #[test]
  fn esc_cancels() {
    let mut parameters = popup();
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload = parameters.handle_key_events(key(KeyCode::Esc), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::Cancel)));
  }

  #[test]
  fn paste_is_not_sanitized() {
    let mut parameters = popup();
    let mut state = app_state_with_focus(Focus::PopUp);
    parameters.handle_paste_events("'text'", &mut state).unwrap();
    assert_eq!(parameters.values[0], "'text'");
  }

  #[test]
  fn up_down_move_fields() {
    let mut parameters = popup();
    let mut state = app_state_with_focus(Focus::PopUp);
    parameters.handle_key_events(key(KeyCode::Down), &mut state).unwrap();
    parameters.handle_key_events(key(KeyCode::Char('x')), &mut state).unwrap();
    assert_eq!(parameters.values, ["", "x"]);
    parameters.handle_key_events(key(KeyCode::Up), &mut state).unwrap();
    parameters.handle_key_events(key(KeyCode::Char('y')), &mut state).unwrap();
    assert_eq!(parameters.values, ["y", "x"]);
  }

  #[test]
  fn hint_is_not_a_field_row() {
    let parameters = popup();
    let state = app_state_with_focus(Focus::PopUp);
    let text = parameters.get_cta_text(&state);
    let mut lines = text.lines();
    let hint = lines.next().unwrap();
    assert!(hint.starts_with("SQL fragments:"));
    assert!(hint.contains("'text', 42, NULL, now()"));
    assert!(!hint.contains('>'));
    assert!(lines.next().unwrap().starts_with("> $1"));
  }

  #[test]
  fn focused_row_has_caret_and_tab_moves_it() {
    let mut parameters = popup();
    let mut state = app_state_with_focus(Focus::PopUp);
    let text = parameters.get_cta_text(&state);
    let mut lines = text.lines();
    lines.next();
    assert!(lines.next().unwrap().ends_with('|'));
    assert!(!lines.next().unwrap().contains('|'));

    parameters.handle_key_events(key(KeyCode::Tab), &mut state).unwrap();
    let text = parameters.get_cta_text(&state);
    let mut lines = text.lines();
    lines.next();
    assert!(!lines.next().unwrap().contains('|'));
    assert!(lines.next().unwrap().ends_with('|'));

    let cta = parameters.get_cta(&state);
    let focused = &cta.lines[2];
    assert!(
      focused.spans.iter().any(|span| span.style.add_modifier.contains(Modifier::REVERSED)),
      "focused field should show a reversed caret"
    );
    let unfocused = &cta.lines[1];
    assert!(
      !unfocused.spans.iter().any(|span| span.style.add_modifier.contains(Modifier::REVERSED))
    );
  }

  #[test]
  fn empty_actions_need_a_value() {
    let parameters = popup();
    let state = app_state_with_focus(Focus::PopUp);
    let actions = parameters.get_actions_text(&state);
    assert!(actions.contains("needs a value"));
    assert!(!actions.contains("ENTER run"));
  }

  #[test]
  fn filled_actions_say_run() {
    let last = HashMap::from([("$1".into(), "42".into()), (":id".into(), "NULL".into())]);
    let parameters =
      Parameters::new(vec!["select $1, :id".into()], Driver::Postgres, false, false, &last);
    let state = app_state_with_focus(Focus::PopUp);
    assert!(parameters.get_actions_text(&state).contains("ENTER run"));
  }

  #[test]
  fn area_height_is_compact_for_one_field() {
    let parameters =
      Parameters::new(vec!["select $1;".into()], Driver::Postgres, false, false, &HashMap::new());
    assert_eq!(parameters.fields.len(), 1);
    assert_eq!(parameters.area_percent().0, 50);
    match parameters.area_height() {
      Constraint::Length(rows) => assert_eq!(rows, 9),
      other => panic!("expected Length(9), got {other:?}"),
    }
  }
}
