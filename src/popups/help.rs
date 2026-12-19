use crossterm::event::KeyCode;

use super::{PopUp, PopUpPayload};
use crate::{app::AppState, config::Config, focus::Focus};

pub struct Help {
  body: String,
}

impl Help {
  pub fn new(focus: Focus, config: &Config) -> Self {
    Self { body: help_body(focus, config) }
  }
}

impl PopUp for Help {
  fn handle_key_events(
    &mut self,
    key: crossterm::event::KeyEvent,
    _app_state: &mut AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Esc | KeyCode::Char('?') | KeyCode::F(1) => Ok(Some(PopUpPayload::Cancel)),
      _ => Ok(None),
    }
  }

  fn get_cta_text(&self, _app_state: &AppState) -> String {
    self.body.clone()
  }

  fn get_actions_text(&self, _app_state: &AppState) -> String {
    "[Esc/?/F1] close".to_owned()
  }

  fn get_title(&self) -> &'static str {
    " Help "
  }

  fn area_percent(&self) -> (u16, u16) {
    (80, 80)
  }

  fn cta_percent(&self) -> u16 {
    85
  }
}

fn help_group(action: &str) -> &'static str {
  if action.starts_with("Focus")
    || action.contains("CycleFocus")
    || action == "ToggleDataFullscreen"
  {
    "Focus / layout"
  } else if action.contains("Submit")
    || action.contains("Query")
    || action == "AbortQuery"
    || action == "FormatQuery"
    || action == "Help"
  {
    "Run"
  } else {
    "Pane"
  }
}

fn help_body(focus: Focus, config: &Config) -> String {
  let mut lines = vec![format!("Help — {focus:?}")];
  let pairs = config.keybindings.listed_bindings(focus);
  if !pairs.is_empty() {
    let mut current_group = "";
    for (hint, action) in pairs {
      let group = help_group(&action);
      if group != current_group {
        current_group = group;
        lines.push(String::new());
        lines.push(group.to_owned());
      }
      lines.push(format!("  {hint}  {action}"));
    }
  }
  if focus == Focus::Editor {
    lines.push(String::new());
    lines.push("Vim (query editor)".to_owned());
    lines.push("  h j k l  motions; w/b/e words; V visual-line; yy/dd/p yank/cut/put".to_owned());
    lines.push("  See src/vim.rs and the README query editor table.".to_owned());
    lines.push("  Insert: Esc normal, F1 help (`?` inserts a question mark).".to_owned());
  }
  lines.join("\n")
}
