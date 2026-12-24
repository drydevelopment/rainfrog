use color_eyre::eyre::Result;
use crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use ratatui::{layout::Position, prelude::*, symbols::scrollbar, widgets::*};
use tokio::sync::mpsc::UnboundedSender;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{Component, Frame};
use crate::{
  action::Action, app::AppState, cli::Driver, config::Config, database::get_dialect, focus::Focus,
  formatter, sql_script, sql_style::highlight_sql_text,
};

const LIST_WIDTH: u16 = 40;
const LIST_PREVIEW_CHARS: usize = 20;

pub(crate) fn truncate_preview(text: &str, max_chars: usize) -> String {
  let trimmed = text.trim();
  if trimmed.chars().count() <= max_chars {
    return trimmed.to_owned();
  }
  let mut preview: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
  preview.push('…');
  preview
}

fn wrap_to_width(text: &str, width: usize) -> Vec<String> {
  if width == 0 {
    return text.lines().map(str::to_owned).collect();
  }
  let mut out = Vec::new();
  for line in text.lines() {
    if UnicodeWidthStr::width(line) <= width {
      out.push(line.to_owned());
      continue;
    }
    let mut current = String::new();
    let mut used = 0usize;
    for grapheme in line.graphemes(true) {
      let grapheme_width = UnicodeWidthStr::width(grapheme);
      if used > 0 && used.saturating_add(grapheme_width) > width {
        out.push(std::mem::take(&mut current));
        used = 0;
      }
      current.push_str(grapheme);
      used = used.saturating_add(grapheme_width);
    }
    out.push(current);
  }
  if out.is_empty() {
    out.push(String::new());
  }
  out
}

fn history_run_action(sql: String, driver: Driver) -> Action {
  let dialect = get_dialect(driver);
  match sql_script::split_script(&sql, dialect.as_ref()) {
    Ok(stmts) if stmts.len() > 1 => Action::QueryScript {
      statements: stmts.into_iter().map(|stmt| stmt.source).collect(),
      confirmed: false,
      bypass: false,
    },
    _ => Action::Query(formatter::query_lines(&sql), false, false),
  }
}

#[derive(Default)]
pub struct History {
  command_tx: Option<UnboundedSender<Action>>,
  config: Config,
  list_state: ListState,
  copied: bool,
  list_area: Option<Rect>,
}

impl History {
  pub fn new() -> Self {
    History {
      command_tx: None,
      config: Config::default(),
      list_state: ListState::default(),
      copied: false,
      list_area: None,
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

  fn selected_action_sql(&self, app_state: &AppState) -> Option<String> {
    let i = self.list_state.selected()?;
    let raw = app_state.history.get(i)?.query_lines.join("\n");
    let formatted = formatter::format_preview(&raw, &self.config.formatter, app_state.driver);
    if formatted.trim().is_empty() { Some(raw) } else { Some(formatted) }
  }

  fn send(&self, action: Action) -> Result<()> {
    self.command_tx.as_ref().unwrap().send(action)?;
    Ok(())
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
      MouseEventKind::Up(_) => {
        if let Some(area) = self.list_area {
          let inner = area.inner(Margin { vertical: 1, horizontal: 1 });
          let position = Position::new(mouse.column, mouse.row);
          if inner.contains(position) {
            let row = mouse.row.saturating_sub(inner.y) as usize;
            let index = self.list_state.offset().saturating_add(row);
            if index < app_state.history.len() {
              self.list_state.select(Some(index));
            }
          }
        }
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
    if self.list_state.selected().is_none() {
      return Ok(None);
    }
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
      KeyCode::Char('G') => self.list_state.select(Some(app_state.history.len().saturating_sub(1))),
      KeyCode::Char('I') => {
        if let Some(sql) = self.selected_action_sql(app_state) {
          self.send(Action::QueryToEditor(formatter::query_lines(&sql)))?;
          self.send(Action::FocusEditor)?;
        }
      },
      KeyCode::Char('y') => {
        if let Some(sql) = self.selected_action_sql(app_state) {
          self.send(Action::CopyData(sql))?;
          self.copied = true;
        }
      },
      KeyCode::Char('D') => {
        self.send(Action::ClearHistory)?;
      },
      _ => {},
    };
    Ok(None)
  }

  fn update(&mut self, action: Action, app_state: &AppState) -> Result<Option<Action>> {
    if action != Action::SubmitHistoryQuery || app_state.focus != Focus::History {
      return Ok(None);
    }
    if let Some(sql) = self.selected_action_sql(app_state) {
      self.send(history_run_action(sql, app_state.driver))?;
    }
    Ok(None)
  }

  fn draw(&mut self, f: &mut Frame<'_>, area: Rect, app_state: &AppState) -> Result<()> {
    let focused = app_state.focus == Focus::History;
    let theme = &app_state.theme;
    let chunks = Layout::default()
      .direction(Direction::Horizontal)
      .constraints([Constraint::Length(LIST_WIDTH.min(area.width)), Constraint::Fill(1)])
      .split(area);
    self.list_area = Some(chunks[0]);

    let list_block =
      Block::default().borders(Borders::ALL).border_style(theme.focused_border(focused));
    let sql_block =
      Block::default().borders(Borders::ALL).border_style(theme.focused_border(focused));
    let scrollbar_margin = chunks[0].inner(Margin { vertical: 1, horizontal: 0 });

    let items = app_state
      .history
      .iter()
      .enumerate()
      .map(|(i, h)| {
        let selected = self.list_state.selected() == Some(i);
        let preview =
          h.query_lines.iter().find(|line| !line.trim().is_empty()).cloned().unwrap_or_default();
        let preview = truncate_preview(&preview, LIST_PREVIEW_CHARS);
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
      .block(list_block)
      .highlight_style(Style::default().bold())
      .highlight_symbol(if self.copied { "  " } else { " > " })
      .highlight_spacing(HighlightSpacing::Always);

    f.render_stateful_widget(list, chunks[0], &mut self.list_state);
    let vertical_scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
      .symbols(scrollbar::VERTICAL)
      .style(if focused { Style::default().fg(theme.focus) } else { Style::default() });
    let mut vertical_scrollbar_state =
      ScrollbarState::new(app_state.history.len().saturating_sub(1))
        .position(self.list_state.selected().unwrap_or(0));
    f.render_stateful_widget(vertical_scrollbar, scrollbar_margin, &mut vertical_scrollbar_state);

    let sql_inner = sql_block.inner(chunks[1]);
    f.render_widget(sql_block, chunks[1]);
    let sql_lines = match self.selected_action_sql(app_state) {
      Some(sql) => wrap_to_width(&sql, sql_inner.width as usize),
      None => vec!["No history yet.".to_owned()],
    };
    let empty = self.list_state.selected().is_none() || app_state.history.is_empty();
    let paragraph = if empty {
      Paragraph::new("No history yet.").style(Style::new().dim()).wrap(Wrap { trim: false })
    } else {
      Paragraph::new(sql_lines.join("\n")).wrap(Wrap { trim: false })
    };
    f.render_widget(paragraph, sql_inner);
    if !empty {
      highlight_sql_text(f.buffer_mut(), sql_inner, &sql_lines, theme);
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::app::HistoryEntry;
  use crate::components::app_state_with_focus;

  fn mouse_up(column: u16, row: u16) -> MouseEvent {
    MouseEvent {
      kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
      column,
      row,
      modifiers: crossterm::event::KeyModifiers::NONE,
    }
  }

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
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
    terminal.draw(|frame| history.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("select 1;"), "{rendered}");
    assert!(rendered.contains("select 2;"), "{rendered}");
    assert!(!rendered.contains("---"));
    assert!(rendered.contains("SELECT"), "detail pane should show formatted SQL");
  }

  #[test]
  fn submit_history_query_runs_one_statement_and_scripts() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut history = History::new();
    history.register_action_handler(tx).unwrap();
    let mut state = app_state_with_focus(Focus::History);
    state.history =
      vec![HistoryEntry { query_lines: vec!["select 1".into()], timestamp: chrono::Local::now() }];
    history.list_state.select(Some(0));
    history.update(Action::SubmitHistoryQuery, &state).unwrap();
    let action = rx.try_recv().unwrap();
    match action {
      Action::Query(lines, false, false) => {
        let sql = lines.join("\n").to_ascii_lowercase();
        assert!(sql.contains("select"), "{sql}");
      },
      other => panic!("expected Query, got {other:?}"),
    }

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    history.register_action_handler(tx).unwrap();
    state.history = vec![HistoryEntry {
      query_lines: vec!["select 1;".into(), "select 2;".into()],
      timestamp: chrono::Local::now(),
    }];
    history.update(Action::SubmitHistoryQuery, &state).unwrap();
    let action = rx.try_recv().unwrap();
    match action {
      Action::QueryScript { statements, confirmed, bypass } => {
        assert!(!confirmed);
        assert!(!bypass);
        assert!(statements.len() >= 2, "{statements:?}");
      },
      other => panic!("expected QueryScript, got {other:?}"),
    }
  }

  #[test]
  fn history_i_sends_formatted_sql_to_editor() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut history = History::new();
    history.register_action_handler(tx).unwrap();
    let mut state = app_state_with_focus(Focus::History);
    state.history =
      vec![HistoryEntry { query_lines: vec!["select 1".into()], timestamp: chrono::Local::now() }];
    history.list_state.select(Some(0));
    history.handle_key_events(KeyEvent::from(KeyCode::Char('I')), &state).unwrap();
    let Action::QueryToEditor(lines) = rx.try_recv().unwrap() else {
      panic!("expected QueryToEditor");
    };
    assert!(lines.join("\n").to_ascii_lowercase().contains("select"));
    assert_eq!(rx.try_recv().unwrap(), Action::FocusEditor);
  }

  #[test]
  fn clicking_history_row_selects_it() {
    let mut history = History::new();
    let mut state = app_state_with_focus(Focus::History);
    state.history = vec![
      HistoryEntry { query_lines: vec!["select 1".into()], timestamp: chrono::Local::now() },
      HistoryEntry { query_lines: vec!["select 2".into()], timestamp: chrono::Local::now() },
    ];
    history.list_state.select(Some(0));
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
    terminal.draw(|frame| history.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let area = history.list_area.expect("list area");
    let inner = area.inner(Margin { vertical: 1, horizontal: 1 });
    history.handle_mouse_events(mouse_up(inner.x, inner.y.saturating_add(1)), &state).unwrap();
    assert_eq!(history.list_state.selected(), Some(1));
  }
}
