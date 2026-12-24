use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
  style::Style,
  text::{Line, Span, Text},
};

use super::{PopUp, PopUpKind, PopUpPayload};
use crate::{action::Action, app::format_footer_key_hint, config::Config};

/// Visible CTA rows used to keep `>` inside the scrolled viewport.
const PALETTE_VIEW_ROWS: usize = 12;

pub struct CommandPalette {
  entries: Vec<(Action, String, String)>,
  filter: String,
  selected: usize,
}

impl CommandPalette {
  pub fn new(config: &Config) -> Self {
    Self { entries: config.keybindings.palette_entries(), filter: String::new(), selected: 0 }
  }

  fn filtered(&self) -> Vec<&(Action, String, String)> {
    let needle = self.filter.to_ascii_lowercase();
    self
      .entries
      .iter()
      .filter(|(_, label, hint)| {
        if needle.is_empty() {
          return true;
        }
        let displayed = format_footer_key_hint(hint);
        label.to_ascii_lowercase().contains(&needle)
          || hint.to_ascii_lowercase().contains(&needle)
          || displayed.to_ascii_lowercase().contains(&needle)
      })
      .collect()
  }

  fn move_selection(&mut self, delta: i32) {
    let len = self.filtered().len() as i32;
    if len == 0 {
      self.selected = 0;
      return;
    }
    let next = (self.selected as i32 + delta).rem_euclid(len);
    self.selected = next as usize;
  }

  fn apply_filter_char(&mut self, c: char) {
    self.filter.push(c);
    self.selected = 0;
  }
}

impl PopUp for CommandPalette {
  fn handle_key_events(
    &mut self,
    key: KeyEvent,
    _app_state: &mut crate::app::AppState,
  ) -> color_eyre::eyre::Result<Option<PopUpPayload>> {
    match key.code {
      KeyCode::Down => {
        self.move_selection(1);
        Ok(None)
      },
      KeyCode::Up => {
        self.move_selection(-1);
        Ok(None)
      },
      KeyCode::Char('j') if key.modifiers.is_empty() => {
        self.move_selection(1);
        Ok(None)
      },
      KeyCode::Char('k') if key.modifiers.is_empty() => {
        self.move_selection(-1);
        Ok(None)
      },
      KeyCode::Char(c) if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT => {
        self.apply_filter_char(c);
        Ok(None)
      },
      KeyCode::Backspace if key.modifiers.is_empty() => {
        self.filter.pop();
        self.selected = 0;
        Ok(None)
      },
      KeyCode::Enter => {
        let filtered = self.filtered();
        let Some((action, _, _)) = filtered.get(self.selected) else {
          return Ok(Some(PopUpPayload::Cancel));
        };
        Ok(Some(PopUpPayload::Dispatch((*action).clone())))
      },
      KeyCode::Esc => Ok(Some(PopUpPayload::Cancel)),
      _ => Ok(None),
    }
  }

  fn get_cta_text(&self, _app_state: &crate::app::AppState) -> String {
    self.get_cta(_app_state).to_string()
  }

  fn get_cta(&self, _app_state: &crate::app::AppState) -> Text<'static> {
    let filtered = self.filtered();
    let mut lines = Vec::new();
    if !self.filter.is_empty() {
      lines.push(Line::from(Span::styled(self.filter.clone(), Style::new().dim())));
    }
    if filtered.is_empty() {
      lines.push(Line::from("No matching commands"));
      return Text::from(lines);
    }
    for (index, (_, label, hint)) in filtered.iter().enumerate() {
      let marker = if index == self.selected { '>' } else { ' ' };
      let hint = format_footer_key_hint(hint);
      lines.push(Line::from(format!("{marker} {label}  {hint}")));
    }
    Text::from(lines)
  }

  fn get_actions_text(&self, _app_state: &crate::app::AppState) -> String {
    "Type to filter  J/K move  ENTER run  ESC cancel".to_owned()
  }

  fn get_title(&self) -> &'static str {
    " Commands "
  }

  fn kind(&self) -> PopUpKind {
    PopUpKind::List
  }

  fn scroll_offset(&self) -> u16 {
    let header = usize::from(!self.filter.is_empty());
    let selected_line = header + self.selected;
    selected_line.saturating_sub(PALETTE_VIEW_ROWS.saturating_sub(1)) as u16
  }

  fn area_percent(&self) -> (u16, u16) {
    (70, 70)
  }

  fn cta_percent(&self) -> u16 {
    80
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::components::app_state_with_focus;
  use crate::config::default_config_contents;
  use crate::focus::Focus;

  fn palette() -> CommandPalette {
    let config: Config = toml::from_str(default_config_contents()).unwrap();
    CommandPalette::new(&config)
  }

  fn body(palette: &CommandPalette) -> String {
    palette.get_cta(&app_state_with_focus(Focus::PopUp)).to_string()
  }

  #[test]
  fn lists_human_labels_not_action_names() {
    let palette = palette();
    let text = body(&palette);
    assert!(text.contains("Run current"), "{text}");
    assert!(text.contains("F5"), "{text}");
    assert!(text.contains("Help"), "{text}");
    assert!(text.contains("Quit"), "{text}");
    assert!(!text.contains("SubmitEditorQuery"), "{text}");
    assert!(!text.contains("ShowCommandPalette"), "{text}");
    assert!(text.contains("Toggle Schema"), "{text}");
    assert!(text.contains("F11"), "{text}");
  }

  #[test]
  fn filter_run_keeps_run_actions() {
    let mut palette = palette();
    let mut state = app_state_with_focus(Focus::PopUp);
    for c in ['r', 'u', 'n'] {
      palette.handle_key_events(KeyEvent::from(KeyCode::Char(c)), &mut state).unwrap();
    }
    let text = body(&palette);
    assert!(text.contains("Run current"), "{text}");
    assert!(text.contains("Run buffer"), "{text}");
    assert!(text.contains("Run selected"), "{text}");
    assert!(!text.contains("Format"), "{text}");
    assert!(!text.contains("/run"), "filter chrome must not look like vim search: {text}");
  }

  #[test]
  fn j_scrolls_when_selection_leaves_the_viewport() {
    let mut palette = palette();
    let mut state = app_state_with_focus(Focus::PopUp);
    assert_eq!(palette.scroll_offset(), 0);
    for _ in 0..PALETTE_VIEW_ROWS {
      palette.handle_key_events(KeyEvent::from(KeyCode::Char('j')), &mut state).unwrap();
    }
    assert!(palette.scroll_offset() > 0, "selected row must pull the list down");
  }

  #[test]
  fn enter_on_format_dispatches_format_query() {
    let mut palette = palette();
    let mut state = app_state_with_focus(Focus::PopUp);
    for c in ['f', 'o', 'r', 'm', 'a', 't'] {
      palette.handle_key_events(KeyEvent::from(KeyCode::Char(c)), &mut state).unwrap();
    }
    let payload = palette.handle_key_events(KeyEvent::from(KeyCode::Enter), &mut state).unwrap();
    assert!(
      matches!(payload, Some(PopUpPayload::Dispatch(Action::FormatQuery))),
      "expected FormatQuery dispatch"
    );
  }

  #[test]
  fn esc_cancels() {
    let mut palette = palette();
    let mut state = app_state_with_focus(Focus::PopUp);
    let payload = palette.handle_key_events(KeyEvent::from(KeyCode::Esc), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::Cancel)));
  }

  #[test]
  fn empty_filtered_enter_cancels() {
    let mut palette = palette();
    let mut state = app_state_with_focus(Focus::PopUp);
    for c in ['z', 'z', 'z', 'z'] {
      palette.handle_key_events(KeyEvent::from(KeyCode::Char(c)), &mut state).unwrap();
    }
    let payload = palette.handle_key_events(KeyEvent::from(KeyCode::Enter), &mut state).unwrap();
    assert!(matches!(payload, Some(PopUpPayload::Cancel)));
  }
}
