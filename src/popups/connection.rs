use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
  style::Style,
  text::{Line, Span, Text},
};

use super::{PopUp, PopUpKind, PopUpPayload};
use crate::{cli::Driver, config::ConnectionDraft};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
  Name,
  Driver,
  Host,
  Port,
  Database,
  Username,
  Default,
}

const FIELDS: [Field; 7] = [
  Field::Name,
  Field::Driver,
  Field::Host,
  Field::Port,
  Field::Database,
  Field::Username,
  Field::Default,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormPhase {
  Fields,
  ConfirmDelete,
}

#[derive(Debug)]
pub struct ConnectionForm {
  name: String,
  driver: Driver,
  host: String,
  port: String,
  database: String,
  username: String,
  default: bool,
  original_name: Option<String>,
  existing_names: Vec<String>,
  live_name: Option<String>,
  focused: usize,
  phase: FormPhase,
}

impl ConnectionForm {
  pub fn new(existing_names: Vec<String>, live_name: Option<String>) -> Self {
    Self::from_draft(ConnectionDraft::new_postgres(), None, existing_names, live_name)
  }

  pub fn edit(
    draft: ConnectionDraft,
    existing_names: Vec<String>,
    live_name: Option<String>,
  ) -> Self {
    let original = Some(draft.name.clone());
    Self::from_draft(draft, original, existing_names, live_name)
  }

  pub fn with_original(
    draft: ConnectionDraft,
    original_name: Option<String>,
    existing_names: Vec<String>,
    live_name: Option<String>,
  ) -> Self {
    Self::from_draft(draft, original_name, existing_names, live_name)
  }

  fn from_draft(
    draft: ConnectionDraft,
    original_name: Option<String>,
    existing_names: Vec<String>,
    live_name: Option<String>,
  ) -> Self {
    Self {
      name: draft.name,
      driver: draft.driver,
      host: draft.host,
      port: draft.port.to_string(),
      database: draft.database,
      username: draft.username,
      default: draft.default,
      original_name,
      existing_names,
      live_name,
      focused: 0,
      phase: FormPhase::Fields,
    }
  }

  fn field(&self) -> Field {
    FIELDS[self.focused]
  }

  fn is_edit(&self) -> bool {
    self.original_name.is_some()
  }

  fn is_toggle_field(&self) -> bool {
    matches!(self.field(), Field::Driver | Field::Default)
  }

  fn move_focus(&mut self, delta: isize) {
    let len = FIELDS.len() as isize;
    self.focused = (self.focused as isize + delta).rem_euclid(len) as usize;
  }

  fn focused_text_mut(&mut self) -> Option<&mut String> {
    match self.field() {
      Field::Name => Some(&mut self.name),
      Field::Host => Some(&mut self.host),
      Field::Port => Some(&mut self.port),
      Field::Database => Some(&mut self.database),
      Field::Username => Some(&mut self.username),
      Field::Driver | Field::Default => None,
    }
  }

  fn push_char(&mut self, c: char) {
    match self.field() {
      Field::Name => {
        if allowed_name_char(c) {
          self.name.push(c);
        }
      },
      Field::Host | Field::Database | Field::Username => {
        if !c.is_control() {
          self.focused_text_mut().expect("text field").push(c);
        }
      },
      Field::Port => {
        if c.is_ascii_digit() {
          self.port.push(c);
        }
      },
      Field::Driver => {},
      Field::Default => match c {
        'Y' | 'y' => self.default = true,
        'N' | 'n' => self.default = false,
        _ => {},
      },
    }
  }

  fn push_input(&mut self, text: &str) {
    for c in text.chars() {
      self.push_char(c);
    }
  }

  fn backspace(&mut self) {
    if let Some(value) = self.focused_text_mut() {
      value.pop();
    }
  }

  fn cycle_driver(&mut self, delta: isize) {
    if self.field() != Field::Driver {
      return;
    }
    let drivers = form_drivers();
    let current = drivers.iter().position(|driver| *driver == self.driver).unwrap_or(0) as isize;
    let next = (current + delta).rem_euclid(drivers.len() as isize) as usize;
    self.driver = drivers[next];
  }

  fn draft(&self) -> Result<ConnectionDraft, String> {
    let name = self.name.trim();
    if name.is_empty() {
      return Err("Name is required.".to_owned());
    }
    let taken = self.existing_names.iter().any(|existing| {
      existing != self.original_name.as_deref().unwrap_or("") && existing.as_str() == name
    });
    if taken {
      return Err(format!("A connection named '{name}' already exists."));
    }
    if self.host.trim().is_empty() {
      return Err("Host is required.".to_owned());
    }
    if self.database.trim().is_empty() {
      return Err("Database is required.".to_owned());
    }
    if self.username.trim().is_empty() {
      return Err("Username is required.".to_owned());
    }
    let port: u32 = self.port.trim().parse().map_err(|_| "Port must be a number.".to_owned())?;
    Ok(ConnectionDraft {
      name: name.to_owned(),
      driver: self.driver,
      host: self.host.trim().to_owned(),
      port,
      database: self.database.trim().to_owned(),
      username: self.username.trim().to_owned(),
      default: self.default,
    })
  }

  fn field_value(&self, field: Field) -> String {
    match field {
      Field::Name => self.name.clone(),
      Field::Driver => driver_label(self.driver).to_owned(),
      Field::Host => self.host.clone(),
      Field::Port => self.port.clone(),
      Field::Database => self.database.clone(),
      Field::Username => self.username.clone(),
      Field::Default => if self.default { "Y" } else { "n" }.to_owned(),
    }
  }
}

fn allowed_name_char(c: char) -> bool {
  !(c.is_whitespace()
    || c.is_ascii_whitespace()
    || (c.is_ascii_punctuation() && c != '_' && c != '-'))
}

fn form_drivers() -> Vec<Driver> {
  let mut drivers = vec![Driver::Postgres, Driver::MySql];
  #[cfg(feature = "oracle")]
  drivers.push(Driver::Oracle);
  drivers
}

fn driver_label(driver: Driver) -> &'static str {
  match driver {
    Driver::Postgres => "Postgres",
    Driver::MySql => "MySql",
    Driver::Sqlite => "Sqlite",
    #[cfg(feature = "oracle")]
    Driver::Oracle => "Oracle",
    #[cfg(feature = "duckdb")]
    Driver::DuckDb => "DuckDb",
  }
}

fn field_label(field: Field) -> &'static str {
  match field {
    Field::Name => "Name",
    Field::Driver => "Driver",
    Field::Host => "Host",
    Field::Port => "Port",
    Field::Database => "Database",
    Field::Username => "Username",
    Field::Default => "Default",
  }
}

impl PopUp for ConnectionForm {
  fn handle_key_events(
    &mut self,
    key: KeyEvent,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    if self.phase == FormPhase::ConfirmDelete {
      return match key.code {
        KeyCode::Char('Y') => {
          let name = self.original_name.clone().unwrap_or_else(|| self.name.trim().to_owned());
          if self.live_name.as_deref() == Some(name.as_str()) {
            return Ok(Some(PopUpPayload::Overlay(
              "Switch away before deleting this connection.".to_owned(),
            )));
          }
          Ok(Some(PopUpPayload::DeleteConnection { name }))
        },
        KeyCode::Char('N') | KeyCode::Esc => {
          self.phase = FormPhase::Fields;
          Ok(None)
        },
        _ => Ok(None),
      };
    }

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
      KeyCode::Left | KeyCode::Char('h')
        if self.field() == Field::Driver
          && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
      {
        self.cycle_driver(-1);
        Ok(None)
      },
      KeyCode::Right | KeyCode::Char('l')
        if self.field() == Field::Driver
          && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
      {
        self.cycle_driver(1);
        Ok(None)
      },
      KeyCode::Enter => match self.draft() {
        Ok(draft) => Ok(Some(PopUpPayload::SaveConnection {
          original_name: self.original_name.clone(),
          draft,
        })),
        Err(message) => Ok(Some(PopUpPayload::Overlay(message))),
      },
      KeyCode::Esc => Ok(Some(PopUpPayload::Cancel)),
      KeyCode::Backspace => {
        self.backspace();
        Ok(None)
      },
      KeyCode::Char('t') if self.is_toggle_field() => match self.draft() {
        Ok(draft) => Ok(Some(PopUpPayload::TestConnectionForm {
          original_name: self.original_name.clone(),
          draft,
        })),
        Err(message) => Ok(Some(PopUpPayload::Overlay(message))),
      },
      KeyCode::Char('D') if self.is_edit() && self.is_toggle_field() => {
        self.phase = FormPhase::ConfirmDelete;
        Ok(None)
      },
      KeyCode::Char(ch)
        if !key
          .modifiers
          .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) =>
      {
        self.push_char(ch);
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
    if self.phase == FormPhase::Fields {
      self.push_input(text);
    }
    Ok(())
  }

  fn get_title(&self) -> &'static str {
    " Connection "
  }

  fn kind(&self) -> PopUpKind {
    match self.phase {
      FormPhase::Fields => PopUpKind::List,
      FormPhase::ConfirmDelete => PopUpKind::Danger,
    }
  }

  fn get_cta_text(&self, _app_state: &crate::app::AppState) -> String {
    match self.phase {
      FormPhase::ConfirmDelete => {
        let name = self.original_name.as_deref().unwrap_or(self.name.trim());
        format!("Delete {name}?")
      },
      FormPhase::Fields => {
        let mut lines = Vec::new();
        for (index, field) in FIELDS.iter().enumerate() {
          let marker = if index == self.focused { '>' } else { ' ' };
          lines.push(format!("{marker} {}  {}", field_label(*field), self.field_value(*field)));
        }
        lines.join("\n")
      },
    }
  }

  fn get_cta(&self, _app_state: &crate::app::AppState) -> Text<'static> {
    match self.phase {
      FormPhase::ConfirmDelete => Text::from(self.get_cta_text(_app_state)),
      FormPhase::Fields => {
        let mut lines = Vec::new();
        for (index, field) in FIELDS.iter().enumerate() {
          let marker = if index == self.focused { '>' } else { ' ' };
          let content = format!("{marker} {}  {}", field_label(*field), self.field_value(*field));
          let style = if index == self.focused { Style::default() } else { Style::new().dim() };
          lines.push(Line::from(Span::styled(content, style)));
        }
        Text::from(lines)
      },
    }
  }

  fn get_actions_text(&self, _app_state: &crate::app::AppState) -> String {
    match self.phase {
      FormPhase::ConfirmDelete => "[Y]es to delete | [N]o to cancel".to_owned(),
      FormPhase::Fields if self.is_edit() => {
        "TAB next  ENTER save  t test  D delete  ESC cancel".to_owned()
      },
      FormPhase::Fields => "TAB next  ENTER save  t test  ESC cancel".to_owned(),
    }
  }

  fn area_percent(&self) -> (u16, u16) {
    (60, 60)
  }

  fn cta_percent(&self) -> u16 {
    80
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{components::app_state_with_focus, focus::Focus};

  fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::from(code)
  }

  fn new_form() -> ConnectionForm {
    ConnectionForm::new(vec!["alpha".into()], None)
  }

  fn filled(form: &mut ConnectionForm) {
    let mut state = app_state_with_focus(Focus::PopUp);
    form.handle_paste_events("beta", &mut state).unwrap();
    form.handle_key_events(key(KeyCode::Tab), &mut state).unwrap(); // Driver
    form.handle_key_events(key(KeyCode::Tab), &mut state).unwrap(); // Host (localhost)
    form.handle_key_events(key(KeyCode::Tab), &mut state).unwrap(); // Port
    form.handle_key_events(key(KeyCode::Tab), &mut state).unwrap(); // Database
    form.handle_paste_events("rainfrog", &mut state).unwrap();
    form.handle_key_events(key(KeyCode::Tab), &mut state).unwrap(); // Username
    form.handle_paste_events("doug", &mut state).unwrap();
  }

  #[test]
  fn title_is_connection() {
    assert_eq!(new_form().get_title(), " Connection ");
  }

  #[test]
  fn enter_overlays_when_name_is_empty() {
    let mut form = new_form();
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload = form.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::Overlay(message)) => assert!(message.contains("Name is required")),
      _ => panic!("expected overlay"),
    }
  }

  #[test]
  fn unique_name_is_rejected() {
    let mut form = ConnectionForm::new(vec!["beta".into()], None);
    let mut state = app_state_with_focus(Focus::PopUp);
    filled(&mut form);
    let payload = form.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::Overlay(message)) => {
        assert!(message.contains("already exists"), "{message}")
      },
      _ => panic!("expected overlay"),
    }
  }

  #[test]
  fn enter_saves_a_filled_form() {
    let mut form = new_form();
    let mut state = app_state_with_focus(Focus::PopUp);
    filled(&mut form);
    let payload = form.handle_key_events(key(KeyCode::Enter), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::SaveConnection { original_name: None, draft }) => {
        assert_eq!(draft.name, "beta");
        assert_eq!(draft.host, "localhost");
        assert_eq!(draft.port, 5432);
        assert_eq!(draft.database, "rainfrog");
        assert_eq!(draft.username, "doug");
        assert_eq!(draft.driver, Driver::Postgres);
        assert!(!draft.default);
      },
      _ => panic!("expected save"),
    }
  }

  #[test]
  fn tab_moves_and_jk_insert() {
    let mut form = new_form();
    let mut state = app_state_with_focus(Focus::PopUp);
    form.handle_key_events(key(KeyCode::Char('j')), &mut state).unwrap();
    form.handle_key_events(key(KeyCode::Char('k')), &mut state).unwrap();
    assert_eq!(form.name, "jk");
  }

  #[test]
  fn t_on_driver_tests_on_screen_values() {
    let mut form = new_form();
    let mut state = app_state_with_focus(Focus::PopUp);
    filled(&mut form);
    form.handle_key_events(key(KeyCode::Tab), &mut state).unwrap();
    assert_eq!(form.field(), Field::Default);
    let payload = form.handle_key_events(key(KeyCode::Char('t')), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::TestConnectionForm { original_name: None, draft }) => {
        assert_eq!(draft.name, "beta")
      },
      _ => panic!("expected test"),
    }
  }

  #[test]
  fn t_on_edit_keeps_original_name() {
    let draft = ConnectionDraft {
      name: "alpha".into(),
      driver: Driver::Postgres,
      host: "localhost".into(),
      port: 5432,
      database: "db".into(),
      username: "u".into(),
      default: false,
    };
    let mut form = ConnectionForm::edit(draft, vec!["alpha".into()], None);
    let mut state = app_state_with_focus(Focus::PopUp);
    form.handle_key_events(key(KeyCode::Tab), &mut state).unwrap(); // Driver
    let payload = form.handle_key_events(key(KeyCode::Char('t')), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::TestConnectionForm { original_name, draft }) => {
        assert_eq!(original_name.as_deref(), Some("alpha"));
        assert_eq!(draft.name, "alpha");
      },
      _ => panic!("expected test"),
    }
  }

  #[test]
  fn t_on_name_inserts() {
    let mut form = new_form();
    let mut state = app_state_with_focus(Focus::PopUp);
    form.handle_key_events(key(KeyCode::Char('t')), &mut state).unwrap();
    assert_eq!(form.name, "t");
  }

  #[test]
  fn shift_d_confirms_delete_on_edit() {
    let draft = ConnectionDraft {
      name: "alpha".into(),
      driver: Driver::Postgres,
      host: "localhost".into(),
      port: 5432,
      database: "db".into(),
      username: "u".into(),
      default: false,
    };
    let mut form = ConnectionForm::edit(draft, vec!["alpha".into()], None);
    let mut state = app_state_with_focus(Focus::PopUp);
    form.handle_key_events(key(KeyCode::Tab), &mut state).unwrap(); // Driver
    form.handle_key_events(key(KeyCode::Char('D')), &mut state).unwrap();
    assert_eq!(form.phase, FormPhase::ConfirmDelete);
    let payload = form.handle_key_events(key(KeyCode::Char('Y')), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::DeleteConnection { name }) => assert_eq!(name, "alpha"),
      _ => panic!("expected delete"),
    }
  }

  #[test]
  fn delete_of_live_connection_overlays() {
    let draft = ConnectionDraft {
      name: "alpha".into(),
      driver: Driver::Postgres,
      host: "localhost".into(),
      port: 5432,
      database: "db".into(),
      username: "u".into(),
      default: false,
    };
    let mut form = ConnectionForm::edit(draft, vec!["alpha".into()], Some("alpha".into()));
    let mut state = app_state_with_focus(Focus::PopUp);
    form.handle_key_events(key(KeyCode::Tab), &mut state).unwrap(); // Driver
    form.handle_key_events(key(KeyCode::Char('D')), &mut state).unwrap();
    let payload = form.handle_key_events(key(KeyCode::Char('Y')), &mut state).unwrap();
    match payload {
      Some(PopUpPayload::Overlay(message)) => {
        assert!(message.contains("Switch away"), "{message}")
      },
      _ => panic!("expected overlay"),
    }
  }

  #[test]
  fn shift_d_on_name_types_d() {
    let draft = ConnectionDraft {
      name: "alpha".into(),
      driver: Driver::Postgres,
      host: "localhost".into(),
      port: 5432,
      database: "db".into(),
      username: "u".into(),
      default: false,
    };
    let mut form = ConnectionForm::edit(draft, vec!["alpha".into()], None);
    let mut state = app_state_with_focus(Focus::PopUp);
    form.handle_key_events(key(KeyCode::Char('D')), &mut state).unwrap();
    assert_eq!(form.phase, FormPhase::Fields);
    assert_eq!(form.name, "alphaD");
  }

  #[test]
  fn esc_cancels() {
    let mut form = new_form();
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload = form.handle_key_events(key(KeyCode::Esc), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::Cancel)));
  }
}
