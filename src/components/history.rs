use color_eyre::eyre::Result;
use crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use ratatui::{prelude::*, symbols::scrollbar, widgets::*};
use tokio::sync::mpsc::UnboundedSender;

use super::{Component, Frame};
use crate::{action::Action, app::AppState, config::Config, focus::Focus};

pub(crate) fn truncate_preview(text: &str, max_chars: usize) -> String {
  let trimmed = text.trim();
  if trimmed.chars().count() <= max_chars {
    return trimmed.to_owned();
  }
  let mut preview: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
  preview.push('…');
  preview
}

#[derive(Default)]
pub struct History {
  command_tx: Option<UnboundedSender<Action>>,
  config: Config,
  list_state: ListState,
  copied: bool,
}

impl History {
  pub fn new() -> Self {
    History {
      command_tx: None,
      config: Config::default(),
      list_state: ListState::default(),
      copied: false,
    }
  }

  pub fn scroll_up(&mut self) {
    let current_selected = self.list_state.selected();
    if let Some(i) = current_selected {
      self.list_state.select(Some(i.saturating_sub(1)));
    }
  }

  pub fn scroll_down(&mut self, item_count: usize) {
    let current_selected = self.list_state.selected();
    if let Some(i) = current_selected {
      self
        .list_state
        .select(Some(std::cmp::min(i.saturating_add(1), item_count.saturating_sub(1))));
    }
  }
}

impl Component for History {
  fn register_action_handler(&mut self, tx: UnboundedSender<Action>) -> Result<()> {
    self.command_tx = Some(tx);
    Ok(())
  }

  fn register_config_handler(&mut self, config: Config) -> Result<()> {
    self.config = config;
    Ok(())
  }

  fn handle_mouse_events(
    &mut self,
    mouse: MouseEvent,
    app_state: &AppState,
  ) -> Result<Option<Action>> {
    if app_state.focus != Focus::History {
      return Ok(None);
    }
    self.copied = false;
    match mouse.kind {
      MouseEventKind::ScrollDown => {
        self.scroll_down(app_state.history.len());
      },
      MouseEventKind::ScrollUp => {
        self.scroll_up();
      },
      _ => {},
    };
    Ok(None)
  }

  fn handle_key_events(&mut self, key: KeyEvent, app_state: &AppState) -> Result<Option<Action>> {
    if app_state.focus != Focus::History {
      return Ok(None);
    }
    self.copied = false;
    let current_selected = self.list_state.selected();
    if let Some(i) = current_selected {
      match key.code {
        KeyCode::Down | KeyCode::Char('j') => {
          self.scroll_down(app_state.history.len());
        },
        KeyCode::Up | KeyCode::Char('k') => {
          self.scroll_up();
        },
        KeyCode::Char('g') => {
          self.list_state.select(Some(0));
        },
        KeyCode::Char('G') => {
          self.list_state.select(Some(app_state.history.len().saturating_sub(1)))
        },
        KeyCode::Char('I') => {
          self
            .command_tx
            .as_ref()
            .unwrap()
            .send(Action::QueryToEditor(app_state.history[i].query_lines.clone()))?;
          self.command_tx.as_ref().unwrap().send(Action::FocusEditor)?;
        },
        KeyCode::Char('y') => {
          self
            .command_tx
            .as_ref()
            .unwrap()
            .send(Action::CopyData(app_state.history[i].query_lines.join("\n")))?;
          self.copied = true;
        },
        KeyCode::Char('D') => {
          self.command_tx.as_ref().unwrap().send(Action::ClearHistory)?;
        },
        _ => {},
      };
    }
    Ok(None)
  }

  fn update(&mut self, action: Action, app_state: &AppState) -> Result<Option<Action>> {
    Ok(None)
  }

  fn draw(&mut self, f: &mut Frame<'_>, area: Rect, app_state: &AppState) -> Result<()> {
    let focused = app_state.focus == Focus::History;
    let block = Block::default().borders(Borders::ALL).border_style(if focused {
      Style::new().green()
    } else {
      Style::new().dim()
    });
    let scrollbar_margin = area.inner(Margin { vertical: 1, horizontal: 0 });

    let items = app_state
      .history
      .iter()
      .enumerate()
      .map(|(i, h)| {
        let selected = self.list_state.selected() == Some(i);
        let preview =
          h.query_lines.iter().find(|line| !line.trim().is_empty()).cloned().unwrap_or_default();
        let preview = truncate_preview(&preview, 48);
        let copied = if self.copied && selected { "copied  " } else { "" };
        let style = if selected && focused {
          Style::new().add_modifier(Modifier::REVERSED)
        } else {
          Style::default()
        };
        ListItem::new(Line::from(vec![
          Span::styled(
            format!("{copied}{}  ", h.timestamp.format("%H:%M:%S")),
            if selected && focused { style } else { Style::new().dim() },
          ),
          Span::styled(preview, style),
        ]))
      })
      .collect::<Vec<ListItem>>();

    match self.list_state.selected() {
      Some(x) if x > items.len().saturating_sub(1) => {
        self.list_state.select(Some(0));
      },
      None if !items.is_empty() => {
        self.list_state.select(Some(0));
      },
      _ => {},
    };

    let list = List::default()
      .items(items)
      .block(block)
      .highlight_style(Style::default().bold())
      .highlight_symbol(if self.copied { "  " } else { " > " })
      .highlight_spacing(HighlightSpacing::Always);

    f.render_stateful_widget(list, area, &mut self.list_state);
    let vertical_scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
      .symbols(scrollbar::VERTICAL)
      .style(if focused { Style::default().fg(Color::Green) } else { Style::default() });
    let mut vertical_scrollbar_state =
      ScrollbarState::new(app_state.history.len().saturating_sub(1))
        .position(self.list_state.selected().unwrap_or(0));
    f.render_stateful_widget(vertical_scrollbar, scrollbar_margin, &mut vertical_scrollbar_state);
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::app::HistoryEntry;
  use crate::components::app_state_with_focus;

  #[test]
  fn history_is_one_line_per_entry_without_dash_rules() {
    let mut history = History::new();
    let mut state = app_state_with_focus(Focus::History);
    state.history = vec![
      HistoryEntry {
        query_lines: vec!["select 1;".into(), "select extra;".into()],
        timestamp: chrono::Local::now(),
      },
      HistoryEntry { query_lines: vec!["select 2;".into()], timestamp: chrono::Local::now() },
    ];
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(60, 12)).unwrap();
    terminal.draw(|frame| history.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("select 1;"));
    assert!(rendered.contains("select 2;"));
    assert!(!rendered.contains("select extra;"));
    assert!(!rendered.contains("---"));
  }
}
