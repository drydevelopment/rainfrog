use std::collections::HashSet;
use std::sync::OnceLock;

use color_eyre::eyre::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::Position;
use ratatui::prelude::*;
use ratatui::widgets::{Block, Tabs};
use ratatui_textarea::{CursorMove, Input, Key, TextArea, WrapMode};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::mpsc::{self, UnboundedReceiver};
use unicode_width::UnicodeWidthStr;

use super::{Component, Frame};
use crate::{
  action::{Action, ExplainWrapMode},
  app::AppState,
  cli::Driver,
  completion::{
    CompletionCandidate, CompletionClient, CompletionCommand, CompletionKind, CompletionRequest,
    CompletionResponse, CompletionUiEvent, CursorPosition, ObjectRef, accepted_insert_text,
    current_replacement_range, identifier_quote, parse_object_ref,
    render::{ViewportState, cursor_anchor, render_dropdown},
    replacement_starts_inside_open_identifier_quote,
  },
  config::Config,
  database::{get_dialect, get_keywords},
  explain::{ExplainWrap, wrap_explain},
  focus::Focus,
  formatter,
  sql_script::{self, ExecuteChoice},
  theme::Theme,
  tui::Event,
  vim::{Mode, SearchSpan, Transition, Vim},
};

const AUTOPAIRS: [(char, char); 6] =
  [('\'', '\''), ('"', '"'), ('[', ']'), ('{', '}'), ('(', ')'), ('`', '`')];

enum SubmitIntent {
  Empty,
  Query(Vec<String>),
  Chooser(Vec<ExecuteChoice>),
}

fn sql_keywords() -> &'static HashSet<String> {
  static KEYWORDS: OnceLock<HashSet<String>> = OnceLock::new();
  KEYWORDS.get_or_init(|| get_keywords().into_iter().map(|k| k.to_ascii_uppercase()).collect())
}

fn is_sql_ident_char(c: char) -> bool {
  c.is_ascii_alphanumeric() || c == '_'
}

fn is_sql_keyword_prefix(c: char) -> bool {
  is_sql_ident_char(c) || c == '.' || c == '\'' || c == '"' || c == '`'
}

#[derive(Default)]
struct CompletionMenuState {
  candidates: Vec<CompletionCandidate>,
  selected: usize,
  displayed_generation: u64,
  pending_generation: u64,
  dismissed_generation: Option<u64>,
}

impl CompletionMenuState {
  fn is_visible(&self) -> bool {
    !self.candidates.is_empty()
  }

  fn hide(&mut self) {
    self.candidates.clear();
    self.selected = 0;
  }

  fn dismiss(&mut self) {
    self.dismissed_generation = Some(self.pending_generation.max(self.displayed_generation));
    self.hide();
  }

  fn apply(&mut self, response: CompletionResponse) {
    if response.generation < self.pending_generation
      || self.dismissed_generation == Some(response.generation)
    {
      return;
    }
    let selected_identity = self
      .candidates
      .get(self.selected)
      .map(|candidate| (candidate.source, candidate.kind, candidate.insert_text.clone()));
    let old_selected = self.selected;
    self.candidates = response.candidates;
    self.displayed_generation = response.generation;
    self.pending_generation = self.pending_generation.max(response.generation);
    self.selected = selected_identity
      .and_then(|identity| {
        self.candidates.iter().position(|candidate| {
          (candidate.source, candidate.kind, candidate.insert_text.clone()) == identity
        })
      })
      .unwrap_or_else(|| old_selected.min(self.candidates.len().saturating_sub(1)));
  }

  fn next(&mut self) {
    if !self.candidates.is_empty() {
      self.selected = (self.selected + 1) % self.candidates.len();
    }
  }

  fn previous(&mut self) {
    if !self.candidates.is_empty() {
      self.selected = (self.selected + self.candidates.len() - 1) % self.candidates.len();
    }
  }
}

struct PendingFormat {
  generation: u64,
  snapshot: Vec<String>,
}

struct FormatUndoGroup {
  undo_steps: u8,
  redo_steps: u8,
}

struct Console<'a> {
  name: String,
  textarea: TextArea<'a>,
  vim_state: Vim,
  pending_format: Option<PendingFormat>,
  format_undo_group: Option<FormatUndoGroup>,
  consumed_format_undo_group: bool,
  last_submitted_sql: String,
}

/// User buffers, not execute-append grids: refuse New at the cap instead of dropping the oldest.
pub const MAX_CONSOLES: usize = 10;
pub const CONSOLE_CAP_MESSAGE: &str = "Too many consoles (10). Close one first.";

/// Padding and divider for the nested console strip. Matches Query / result tabs.
const CONSOLE_TAB_PADDING_LEFT: &str = " ";
const CONSOLE_TAB_PADDING_RIGHT: &str = "";
const CONSOLE_TAB_DIVIDER: &str = " ";

fn console_tab_at(tabs_area: Rect, titles: &[impl AsRef<str>], column: u16) -> Option<usize> {
  if column < tabs_area.left() || column >= tabs_area.right() {
    return None;
  }
  let mut x = tabs_area.left();
  let last = titles.len().saturating_sub(1);
  for (i, title) in titles.iter().enumerate() {
    if x >= tabs_area.right() {
      break;
    }
    let mut width = UnicodeWidthStr::width(CONSOLE_TAB_PADDING_LEFT)
      .saturating_add(UnicodeWidthStr::width(title.as_ref()))
      .saturating_add(UnicodeWidthStr::width(CONSOLE_TAB_PADDING_RIGHT));
    if i != last {
      width = width.saturating_add(UnicodeWidthStr::width(CONSOLE_TAB_DIVIDER));
    }
    let end = x.saturating_add(width as u16).min(tabs_area.right());
    if column < end {
      return Some(i);
    }
    x = end;
  }
  None
}

fn sanitize_console_name(raw: &str) -> String {
  let mut name = String::new();
  for c in raw.chars() {
    if c.is_whitespace()
      || c.is_ascii_whitespace()
      || (c.is_ascii_punctuation() && c != '_' && c != '-')
    {
      continue;
    }
    name.push(c);
  }
  name
}

fn next_scratch_name(consoles: &[Console<'_>]) -> String {
  let mut n = 1u32;
  loop {
    let name = format!("Scratch {n}");
    if !consoles.iter().any(|console| console.name == name) {
      return name;
    }
    n = n.saturating_add(1);
  }
}

pub struct Editor<'a> {
  command_tx: Option<UnboundedSender<Action>>,
  config: Config,
  consoles: Vec<Console<'a>>,
  selected: usize,
  tab_strip: Option<Rect>,
  cursor_style: Style,
  completion: CompletionMenuState,
  completion_viewport: ViewportState,
  completion_command_tx: UnboundedSender<CompletionCommand>,
  completion_response_rx: UnboundedReceiver<CompletionUiEvent>,
  suppress_next_completion_request: bool,
  pending_request_snapshot: Option<(u64, String, CursorPosition)>,
  next_format_generation: u64,
}

impl Default for Editor<'_> {
  fn default() -> Self {
    Self::new()
  }
}

pub trait EditorComponent: Component {
  fn object_at_cursor(&self, driver: Driver) -> Option<ObjectRef>;
}

impl<'a> Editor<'a> {
  pub fn new() -> Self {
    let (completion_command_tx, _) = mpsc::unbounded_channel();
    let (_, completion_response_rx) = mpsc::unbounded_channel();
    Self::with_completion_channels(CompletionClient {
      command_tx: completion_command_tx,
      response_rx: completion_response_rx,
    })
  }

  fn configure_textarea(textarea: &mut TextArea<'_>) {
    textarea.set_wrap_mode(WrapMode::WordOrGlyph);
    // Keyword highlighting is painted in highlight_sql_syntax. ratatui-textarea 0.9.2
    // panics in debug on wrapped lines when a search match does not overlap the
    // current wrap segment (`then_some` still subtracts the byte offsets).
  }

  pub fn with_completion_channels(client: CompletionClient) -> Self {
    Editor {
      command_tx: None,
      config: Config::default(),
      consoles: vec![Self::empty_console("Scratch 1".to_owned())],
      selected: 0,
      tab_strip: None,
      cursor_style: Mode::Normal.cursor_style(),
      completion: CompletionMenuState::default(),
      completion_viewport: ViewportState::default(),
      completion_command_tx: client.command_tx,
      completion_response_rx: client.response_rx,
      suppress_next_completion_request: false,
      pending_request_snapshot: None,
      next_format_generation: 0,
    }
  }

  fn empty_console(name: String) -> Console<'a> {
    let mut textarea = TextArea::default();
    Self::configure_textarea(&mut textarea);
    Console {
      name,
      textarea,
      vim_state: Vim::new(Mode::Normal),
      pending_format: None,
      format_undo_group: None,
      consumed_format_undo_group: false,
      last_submitted_sql: String::new(),
    }
  }

  fn current(&self) -> &Console<'a> {
    &self.consoles[self.selected]
  }

  fn current_mut(&mut self) -> &mut Console<'a> {
    &mut self.consoles[self.selected]
  }

  fn dismiss_completion_on_switch(&mut self) {
    self.completion.dismiss();
    self.cancel_completion();
    self.pending_request_snapshot = None;
  }

  fn select_console(&mut self, index: usize) {
    if index >= self.consoles.len() {
      return;
    }
    self.selected = index;
    self.cursor_style = self.current().vim_state.mode.cursor_style();
    self.dismiss_completion_on_switch();
  }

  fn add_console(&mut self) {
    if self.consoles.len() >= MAX_CONSOLES {
      if let Some(sender) = &self.command_tx {
        let _ = sender.send(Action::ConsoleCapReached);
      }
      return;
    }
    let name = next_scratch_name(&self.consoles);
    let mut console = Self::empty_console(name);
    let _ = console.vim_state.register_action_handler(self.command_tx.clone());
    self.consoles.push(console);
    self.selected = self.consoles.len() - 1;
    self.cursor_style = Mode::Normal.cursor_style();
    self.dismiss_completion_on_switch();
  }

  fn rename_console(&mut self, index: usize, name: String) {
    if index >= self.consoles.len() {
      return;
    }
    // Default names include a space (`Scratch 1`). Keep that label when Enter
    // submits the current value; only sanitize a newly typed name.
    if name.trim() == self.consoles[index].name {
      return;
    }
    let name = sanitize_console_name(&name);
    if name.is_empty() {
      return;
    }
    if self.consoles.iter().enumerate().any(|(i, console)| i != index && console.name == name) {
      return;
    }
    self.consoles[index].name = name;
  }

  fn close_console(&mut self, index: usize) {
    if self.consoles.len() <= 1 || index >= self.consoles.len() {
      return;
    }
    self.consoles.remove(index);
    if self.selected > index {
      self.selected -= 1;
    } else if self.selected >= self.consoles.len() {
      self.selected = self.consoles.len() - 1;
    }
    self.cursor_style = self.current().vim_state.mode.cursor_style();
    self.dismiss_completion_on_switch();
  }

  fn open_console_chooser(&self) -> Result<()> {
    let Some(sender) = &self.command_tx else {
      return Ok(());
    };
    sender.send(Action::OpenConsoleChooser {
      names: self.consoles.iter().map(|console| console.name.clone()).collect(),
      selected: self.selected,
    })?;
    Ok(())
  }

  pub fn apply_completion_response(&mut self, response: CompletionResponse) {
    if let Some((generation, text, cursor)) = self.pending_request_snapshot.clone() {
      let console = self.current();
      let live_cursor = console.textarea.cursor();
      if response.generation != generation
        || console.textarea.lines().join("\n") != text
        || (live_cursor.0, live_cursor.1) != (cursor.row, cursor.col)
        || console.vim_state.mode != Mode::Insert
      {
        return;
      }
    }
    self.completion.apply(response);
  }

  fn drain_completion_responses(&mut self) {
    while let Ok(event) = self.completion_response_rx.try_recv() {
      match event {
        CompletionUiEvent::Response(response) => self.apply_completion_response(response),
      }
    }
  }

  fn request_completion(&mut self, app_state: &AppState, manual: bool) {
    if !self.config.settings.autocomplete_enabled.unwrap_or(true)
      || self.current().vim_state.mode != Mode::Insert
      || app_state.focus != Focus::Editor
    {
      return;
    }
    self.completion.pending_generation = self.completion.pending_generation.saturating_add(1);
    if manual {
      self.completion.dismissed_generation = None;
    }
    let cursor = self.current().textarea.cursor();
    let text = self.current().textarea.lines().join("\n");
    self.pending_request_snapshot = Some((
      self.completion.pending_generation,
      text.clone(),
      CursorPosition { row: cursor.0, col: cursor.1 },
    ));
    let _ = self.completion_command_tx.send(CompletionCommand::Request(CompletionRequest {
      generation: self.completion.pending_generation,
      text,
      cursor: CursorPosition { row: cursor.0, col: cursor.1 },
      manual,
      driver: app_state.driver,
    }));
  }

  fn cancel_completion(&mut self) {
    let generation = self.completion.pending_generation.max(self.completion.displayed_generation);
    let _ = self.completion_command_tx.send(CompletionCommand::Cancel { generation });
  }

  fn visual_selection_lines(&self) -> Option<Vec<String>> {
    let console = self.current();
    if console.vim_state.mode == Mode::VisualLine {
      let last = console.textarea.lines().len().saturating_sub(1);
      let (start, end) = console.vim_state.visual_line_row_range(console.textarea.cursor().0);
      return Some(console.textarea.lines()[start.min(last)..=end.min(last)].to_vec());
    }
    if console.vim_state.mode == Mode::Visual
      && let Some((start, end)) = console.textarea.selection_range()
      && start != end
    {
      let mut selection = console.textarea.clone();
      if selection.cursor() == end {
        selection.move_cursor(CursorMove::Forward);
      }
      selection.copy();
      return Some(selection.yank_text().split('\n').map(str::to_owned).collect());
    }
    None
  }

  pub fn object_at_cursor(&self, driver: Driver) -> Option<ObjectRef> {
    if let Some(lines) = self.visual_selection_lines() {
      let mut non_empty = lines.iter().map(|line| line.trim()).filter(|line| !line.is_empty());
      if let (Some(line), None) = (non_empty.next(), non_empty.next())
        && let Some(object) = parse_object_ref(line, driver)
      {
        return Some(object);
      }
    }
    let cursor = self.current().textarea.cursor();
    crate::completion::object_at_cursor(
      &self.current().textarea.lines().join("\n"),
      CursorPosition { row: cursor.0, col: cursor.1 },
      driver,
    )
  }

  fn submit_intent(&self, driver: crate::cli::Driver) -> SubmitIntent {
    if let Some(lines) = self.visual_selection_lines()
      && lines.iter().any(|line| !line.trim().is_empty())
    {
      return SubmitIntent::Query(lines);
    }
    let sql = self.current().textarea.lines().join("\n");
    if sql.trim().is_empty() {
      return SubmitIntent::Empty;
    }
    let dialect = get_dialect(driver);
    match sql_script::split_script(&sql, &*dialect) {
      Err(_) => SubmitIntent::Query(self.current().textarea.lines().to_vec()),
      Ok(stmts) if stmts.is_empty() => SubmitIntent::Empty,
      Ok(stmts) => match sql_script::statement_at(&stmts, {
        let cursor = self.current().textarea.cursor();
        (cursor.0, cursor.1)
      }) {
        Some(index) => SubmitIntent::Query(vec![stmts[index].source.clone()]),
        None if stmts.len() == 1 => SubmitIntent::Query(vec![stmts[0].source.clone()]),
        None => SubmitIntent::Chooser(sql_script::execute_choices(
          &stmts,
          {
            let cursor = self.current().textarea.cursor();
            (cursor.0, cursor.1)
          },
          &sql,
        )),
      },
    }
  }

  fn dispatch_submit(&mut self, app_state: &AppState, bypass: bool) -> Result<()> {
    if app_state.query_task_running {
      return Ok(());
    }
    let Some(sender) = self.command_tx.clone() else {
      return Ok(());
    };
    match self.submit_intent(app_state.driver) {
      SubmitIntent::Empty => {},
      SubmitIntent::Query(lines) => {
        sender.send(crate::parameters::action_for_single_query(lines, bypass, app_state.driver))?;
        self.reset_vim_to_normal()?;
      },
      SubmitIntent::Chooser(options) => {
        sender.send(Action::ShowExecuteChooser { options, bypass, wrap: None })?;
      },
    }
    Ok(())
  }

  fn dispatch_explain(&mut self, app_state: &AppState, analyze: bool) -> Result<()> {
    if app_state.query_task_running {
      return Ok(());
    }
    let Some(sender) = &self.command_tx else {
      return Ok(());
    };
    match self.submit_intent(app_state.driver) {
      SubmitIntent::Empty => {},
      SubmitIntent::Query(lines) => {
        let sql = lines.join("\n");
        match wrap_explain(&sql, app_state.driver, analyze) {
          ExplainWrap::Sql(wrapped) => {
            sender.send(Action::Query(vec![wrapped], false, false))?;
            self.reset_vim_to_normal()?;
          },
          ExplainWrap::Unsupported(reason) => {
            sender.send(Action::ExplainUnsupported { sql, reason: reason.to_owned() })?;
          },
        }
      },
      SubmitIntent::Chooser(_) => {
        let sql = self.current().textarea.lines().join("\n");
        let dialect = get_dialect(app_state.driver);
        let options = match sql_script::split_script(&sql, &*dialect) {
          Ok(stmts) if !stmts.is_empty() => {
            let cursor = self.current().textarea.cursor();
            sql_script::explain_choices(&stmts, (cursor.0, cursor.1))
          },
          _ => return Ok(()),
        };
        if options.is_empty() {
          return Ok(());
        }
        sender.send(Action::ShowExecuteChooser {
          options,
          bypass: false,
          wrap: Some(if analyze { ExplainWrapMode::Analyze } else { ExplainWrapMode::Plan }),
        })?;
      },
    }
    Ok(())
  }

  fn dispatch_buffer(&mut self, app_state: &AppState, bypass: bool) -> Result<()> {
    if app_state.query_task_running {
      return Ok(());
    }
    let Some(sender) = self.command_tx.clone() else {
      return Ok(());
    };
    let sql = self.current().textarea.lines().join("\n");
    if sql.trim().is_empty() {
      return Ok(());
    }
    let dialect = get_dialect(app_state.driver);
    let statements = match sql_script::split_script(&sql, &*dialect) {
      Err(_) => vec![sql],
      Ok(stmts) if stmts.is_empty() => return Ok(()),
      Ok(stmts) => stmts.into_iter().map(|stmt| stmt.source).collect(),
    };
    sender.send(crate::parameters::action_for_script(statements, bypass, app_state.driver))?;
    self.reset_vim_to_normal()?;
    Ok(())
  }

  fn current_statement_rows(&self, driver: crate::cli::Driver) -> Option<(usize, usize)> {
    if self.current().vim_state.mode.is_visual() {
      return None;
    }
    let sql = self.current().textarea.lines().join("\n");
    let dialect = get_dialect(driver);
    let stmts = sql_script::split_script(&sql, &*dialect).ok()?;
    let cursor = self.current().textarea.cursor();
    let index = sql_script::statement_at(&stmts, (cursor.0, cursor.1))?;
    let stmt = &stmts[index];
    let last_row = if stmt.end.1 == 0 && stmt.end.0 > stmt.start.0 {
      stmt.end.0.saturating_sub(1)
    } else {
      stmt.end.0
    };
    Some((stmt.start.0, last_row.max(stmt.start.0)))
  }

  fn handle_completion_input(&mut self, input: Input, app_state: &AppState) -> bool {
    if !self.completion.is_visible() || self.current_mut().vim_state.mode != Mode::Insert {
      return false;
    }
    match input {
      Input { key: Key::Esc, .. } => {
        self.completion.dismiss();
        self.cancel_completion();
        true
      },
      Input { key: Key::Up, .. } | Input { key: Key::Char('p'), ctrl: true, .. } => {
        self.completion.previous();
        true
      },
      Input { key: Key::Down, .. } | Input { key: Key::Char('n'), ctrl: true, .. } => {
        self.completion.next();
        true
      },
      Input { key: Key::Tab, .. }
      | Input { key: Key::Enter, ctrl: false, alt: false, shift: false } => {
        self.accept_completion(app_state);
        true
      },
      _ => false,
    }
  }

  fn accept_completion(&mut self, app_state: &AppState) {
    let Some(candidate) = self.completion.candidates.get(self.completion.selected).cloned() else {
      return;
    };
    let completes_directory =
      candidate.kind == CompletionKind::Path && candidate.insert_text.ends_with('/');
    let text = self.current_mut().textarea.lines().join("\n");
    let cursor = self.current_mut().textarea.cursor();
    let range = current_replacement_range(
      &text,
      CursorPosition { row: cursor.0, col: cursor.1 },
      app_state.driver,
    );
    let insert_text = accepted_insert_text(&candidate, &text, range, app_state.driver);
    let consume_closing_quote =
      replacement_starts_inside_open_identifier_quote(&text, range, app_state.driver)
        && self.current_mut().textarea.lines()[cursor.0].chars().nth(cursor.1)
          == Some(identifier_quote(app_state.driver));
    if range.start.row == cursor.0 && range.end.row == cursor.0 && range.start.col <= cursor.1 {
      if consume_closing_quote {
        self.current_mut().textarea.move_cursor(CursorMove::Forward);
      }
      self.current_mut().textarea.start_selection();
      for _ in range.start.col..cursor.1 + usize::from(consume_closing_quote) {
        self.current_mut().textarea.move_cursor(CursorMove::Back);
      }
      self.current_mut().textarea.insert_str(insert_text);
    }
    self.suppress_next_completion_request = !completes_directory;
    self.completion.hide();
  }

  fn handle_autopair_input(&mut self, input: &Input) -> bool {
    if !self.config.settings.autopairs_enabled.unwrap_or(true) {
      return false;
    }
    let cursor;
    let previous;
    let next;
    {
      let console = self.current();
      if console.vim_state.mode != Mode::Insert || console.textarea.is_selecting() {
        return false;
      }
      cursor = console.textarea.cursor();
      let (row, col) = (cursor.0, cursor.1);
      let line = &console.textarea.lines()[row];
      previous = col.checked_sub(1).and_then(|index| line.chars().nth(index));
      next = line.chars().nth(col);
    }

    match input {
      Input { key: Key::Backspace, .. }
        if AUTOPAIRS.iter().any(|&(open, close)| previous == Some(open) && next == Some(close)) =>
      {
        self.current_mut().textarea.move_cursor(CursorMove::Back);
        self.current_mut().textarea.delete_str(2);
        true
      },
      Input { key: Key::Char(c), ctrl: false, alt: false, .. }
        if AUTOPAIRS.iter().any(|&(_, close)| *c == close) && next == Some(*c) =>
      {
        self.current_mut().textarea.move_cursor(CursorMove::Forward);
        true
      },
      Input { key: Key::Char(c), ctrl: false, alt: false, .. } => {
        let Some((_, close)) = AUTOPAIRS.iter().find(|&&(open, _)| open == *c) else {
          return false;
        };
        if next.is_some_and(|next| !next.is_whitespace()) {
          return false;
        }
        self.current_mut().textarea.insert_str(format!("{c}{close}"));
        self.current_mut().textarea.move_cursor(CursorMove::Back);
        true
      },
      _ => false,
    }
  }

  fn reset_vim_to_normal(&mut self) -> Result<()> {
    let tx = self.command_tx.clone();
    {
      let console = self.current_mut();
      console.vim_state = Vim::new(Mode::Normal);
      console.vim_state.register_action_handler(tx)?;
    }
    self.cursor_style = Mode::Normal.cursor_style();
    Ok(())
  }

  /// Replace the whole buffer. Returns how many History entries were pushed (0, 1, or 2).
  /// Uses cut() + insert_str() rather than insert_str-over-selection so each step's
  /// bool is observable. Restores yank_text so we do not clobber vim's unnamed register.
  fn replace_buffer_for_format(textarea: &mut TextArea<'_>, formatted: &str) -> u8 {
    let saved_yank = textarea.yank_text();
    let cursor = textarea.cursor();
    textarea.select_all();
    let deleted = textarea.cut();
    let inserted = textarea.insert_str(formatted);
    textarea.set_yank_text(saved_yank);
    textarea.move_cursor(CursorMove::Jump(
      (cursor.0.min(textarea.lines().len().saturating_sub(1))) as u16,
      cursor.1 as u16,
    ));
    u8::from(deleted) + u8::from(inserted)
  }

  fn strip_one_trailing_newline(text: &str) -> &str {
    text.strip_suffix('\n').unwrap_or(text)
  }

  fn try_grouped_format_undo_redo(&mut self, input: &Input) -> Result<bool> {
    let undo_steps;
    let redo_steps;
    let insert;
    let vim_modes;
    {
      let console = self.current_mut();
      let Some(group) = console.format_undo_group.as_mut() else {
        return Ok(false);
      };
      insert = console.vim_state.mode == Mode::Insert;
      vim_modes = matches!(
        console.vim_state.mode,
        Mode::Normal | Mode::Visual | Mode::VisualLine | Mode::Operator(_)
      );
      undo_steps = group.undo_steps;
      redo_steps = group.redo_steps;
    }
    let undo_in_vim = vim_modes && !input.ctrl && !input.alt && matches!(input.key, Key::Char('u'));
    let undo_in_insert = insert && input.ctrl && !input.alt && matches!(input.key, Key::Char('u'));
    let redo =
      (insert || vim_modes) && input.ctrl && !input.alt && matches!(input.key, Key::Char('r'));

    if (undo_in_vim || undo_in_insert) && undo_steps > 0 {
      {
        let console = self.current_mut();
        for _ in 0..undo_steps {
          console.textarea.undo();
        }
        if let Some(group) = console.format_undo_group.as_mut() {
          group.redo_steps = group.undo_steps;
          group.undo_steps = 0;
        }
        console.consumed_format_undo_group = true;
      }
      self.reset_vim_to_normal()?;
      return Ok(true);
    }
    if redo && redo_steps > 0 {
      {
        let console = self.current_mut();
        for _ in 0..redo_steps {
          console.textarea.redo();
        }
        if let Some(group) = console.format_undo_group.as_mut() {
          group.undo_steps = group.redo_steps;
          group.redo_steps = 0;
        }
        console.consumed_format_undo_group = true;
      }
      self.reset_vim_to_normal()?;
      return Ok(true);
    }
    Ok(false)
  }

  pub fn transition_vim_state(&mut self, input: Input, app_state: &AppState) -> Result<()> {
    if self.current().vim_state.is_searching() {
      match input {
        Input { key: Key::Tab, shift: false, .. } => {
          self.current_mut().vim_state.commit_search_keep_cursor();
          if let Some(sender) = &self.command_tx {
            sender.send(Action::CycleFocusForwards)?;
          }
        },
        Input { key: Key::Char('f'), ctrl: true, .. } => {
          let lines = {
            let console = self.current_mut();
            console.vim_state.commit_search_keep_cursor();
            console.textarea.lines().to_vec()
          };
          if let Some(sender) = &self.command_tx {
            sender.send(Action::RequestSaveFavorite(lines))?;
          }
        },
        Input { key: Key::Char('f'), alt: true, .. } => {
          let lines = {
            let console = self.current_mut();
            console.vim_state.commit_search_keep_cursor();
            console.textarea.lines().to_vec()
          };
          if let Some(sender) = &self.command_tx {
            sender.send(Action::RequestSaveFavorite(lines))?;
          }
        },
        Input { key: Key::Char('c'), ctrl: true, .. } => {
          self.current_mut().vim_state.commit_search_keep_cursor();
          if let Some(sender) = &self.command_tx {
            sender.send(Action::Quit)?;
          }
        },
        Input { key: Key::Enter, alt: true, shift: true, .. } => {
          self.current_mut().vim_state.commit_search_keep_cursor();
          self.dispatch_buffer(app_state, false)?;
        },
        Input { key: Key::Enter, alt: true, .. } | Input { key: Key::Enter, ctrl: true, .. } => {
          self.current_mut().vim_state.commit_search_keep_cursor();
          self.dispatch_submit(app_state, false)?;
        },
        _ => {
          let previous_vim_mode = self.current().vim_state.mode;
          let new_style = {
            let console = self.current_mut();
            match console.vim_state.transition(input, &mut console.textarea) {
              Transition::Mode(mode) if previous_vim_mode != mode => Some(mode.cursor_style()),
              Transition::Nop | Transition::Mode(_) | Transition::Pending(_) => None,
            }
          };
          if let Some(style) = new_style {
            self.cursor_style = style;
          }
        },
      }
      return Ok(());
    }
    if self.handle_completion_input(input.clone(), app_state) {
      return Ok(());
    }
    if self.handle_autopair_input(&input) {
      return Ok(());
    }
    if self.try_grouped_format_undo_redo(&input)? {
      return Ok(());
    }
    let previous_mode = self.current().vim_state.mode;
    match input {
      Input { key: Key::Enter, alt: true, shift: true, .. } => {
        self.dispatch_buffer(app_state, false)?;
      },
      Input { key: Key::Enter, alt: true, .. } | Input { key: Key::Enter, ctrl: true, .. } => {
        self.dispatch_submit(app_state, false)?;
      },
      Input { key: Key::Tab, shift: false, .. } if previous_mode != Mode::Insert => {
        if let Some(sender) = &self.command_tx {
          sender.send(Action::CycleFocusForwards)?;
        }
      },
      Input { key: Key::Char('f'), ctrl: true, .. } if previous_mode != Mode::Insert => {
        let lines = self.current().textarea.lines().to_vec();
        if let Some(sender) = &self.command_tx {
          sender.send(Action::RequestSaveFavorite(lines))?;
        }
      },
      Input { key: Key::Char('f'), alt: true, .. } => {
        let lines = self.current().textarea.lines().to_vec();
        if let Some(sender) = &self.command_tx {
          sender.send(Action::RequestSaveFavorite(lines))?;
        }
      },
      Input { key: Key::Char('c'), ctrl: true, .. } if matches!(previous_mode, Mode::Normal) => {
        if let Some(sender) = &self.command_tx {
          sender.send(Action::Quit)?;
        }
      },
      Input { key: Key::Char('q'), .. } if matches!(previous_mode, Mode::Normal) => {
        if let Some(sender) = &self.command_tx {
          sender.send(Action::AbortQuery)?;
        }
      },
      _ => {
        let previous_vim_mode = self.current().vim_state.mode;
        let tx = self.command_tx.clone();
        let new_style = {
          let console = self.current_mut();
          let style = match console.vim_state.transition(input, &mut console.textarea) {
            Transition::Mode(mode) if previous_vim_mode != mode => Some(mode.cursor_style()),
            Transition::Nop | Transition::Mode(_) | Transition::Pending(_) => None,
          };
          console.vim_state.register_action_handler(tx)?;
          style
        };
        if let Some(style) = new_style {
          self.cursor_style = style;
        }
      },
    };
    if previous_mode == Mode::Insert && self.current().vim_state.mode != Mode::Insert {
      self.completion.dismiss();
      self.cancel_completion();
    }
    Ok(())
  }
}

fn gutter_line_number(gutter: &str) -> Option<usize> {
  let digits: String = gutter.chars().filter(|c| c.is_ascii_digit()).collect();
  digits.parse().ok()
}

fn highlight_statement_rows(
  buf: &mut Buffer,
  inner: Rect,
  first_row: usize,
  last_row: usize,
  gutter_width: u16,
  focused: bool,
  theme: &Theme,
) {
  let bg = theme.statement;
  let number_fg = if focused { theme.line_number } else { Color::Gray };
  let bar_fg = if focused { theme.focus } else { Color::Gray };
  let mut painting = false;
  for y in inner.y..inner.bottom() {
    let gutter: String =
      (inner.x..inner.x.saturating_add(gutter_width)).map(|x| buf[(x, y)].symbol()).collect();
    if let Some(number) = gutter_line_number(&gutter) {
      let row = number.saturating_sub(1);
      painting = row >= first_row && row <= last_row;
    }
    if !painting {
      continue;
    }
    for x in inner.x..inner.right() {
      if buf[(x, y)].bg == Color::Reset {
        buf[(x, y)].set_bg(bg);
      }
    }
    let bar_x = inner.x.saturating_add(gutter_width.saturating_sub(1));
    if bar_x < inner.right() {
      buf[(bar_x, y)].set_char('▏').set_fg(bar_fg);
    }
    for x in inner.x..inner.x.saturating_add(gutter_width.saturating_sub(1)) {
      if buf[(x, y)].symbol().chars().any(|c| c.is_ascii_digit()) {
        buf[(x, y)].set_fg(number_fg);
      } else {
        buf[(x, y)].set_fg(theme.muted);
      }
    }
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SqlStyle {
  Comment,
  String,
  Number,
  Keyword,
  Other,
}

fn classify_sql_line(line: &str, in_block_comment: &mut bool) -> Vec<SqlStyle> {
  let chars: Vec<char> = line.chars().collect();
  let mut out = vec![SqlStyle::Other; chars.len()];
  let mut i = 0;
  let mut in_single = false;
  let mut in_double = false;
  while i < chars.len() {
    if *in_block_comment {
      out[i] = SqlStyle::Comment;
      if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
        out[i + 1] = SqlStyle::Comment;
        *in_block_comment = false;
        i += 2;
        continue;
      }
      i += 1;
      continue;
    }
    if in_single {
      out[i] = SqlStyle::String;
      if chars[i] == '\'' {
        if i + 1 < chars.len() && chars[i + 1] == '\'' {
          out[i + 1] = SqlStyle::String;
          i += 2;
          continue;
        }
        in_single = false;
      }
      i += 1;
      continue;
    }
    if in_double {
      out[i] = SqlStyle::String;
      if chars[i] == '"' {
        in_double = false;
      }
      i += 1;
      continue;
    }
    if chars[i] == '-' && i + 1 < chars.len() && chars[i + 1] == '-' {
      for cell in out.iter_mut().skip(i) {
        *cell = SqlStyle::Comment;
      }
      break;
    }
    if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
      *in_block_comment = true;
      out[i] = SqlStyle::Comment;
      out[i + 1] = SqlStyle::Comment;
      i += 2;
      continue;
    }
    if chars[i] == '\'' {
      in_single = true;
      out[i] = SqlStyle::String;
      i += 1;
      continue;
    }
    if chars[i] == '"' {
      in_double = true;
      out[i] = SqlStyle::String;
      i += 1;
      continue;
    }
    if chars[i].is_ascii_digit() {
      while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
        out[i] = SqlStyle::Number;
        i += 1;
      }
      continue;
    }
    if chars[i].is_ascii_alphabetic() {
      let start = i;
      i += 1;
      while i < chars.len() && is_sql_ident_char(chars[i]) {
        i += 1;
      }
      let prefix_ok = start == 0 || !is_sql_keyword_prefix(chars[start - 1]);
      let suffix_ok = i == chars.len() || !is_sql_ident_char(chars[i]);
      if prefix_ok && suffix_ok {
        let token: String = chars[start..i].iter().collect();
        if sql_keywords().contains(&token.to_ascii_uppercase()) {
          for cell in out.iter_mut().take(i).skip(start) {
            *cell = SqlStyle::Keyword;
          }
        }
      }
      continue;
    }
    i += 1;
  }
  out
}

fn highlight_sql_syntax(
  buf: &mut Buffer,
  inner: Rect,
  lines: &[String],
  gutter_width: u16,
  theme: &Theme,
) {
  let mut in_block_comment = false;
  let styles: Vec<Vec<SqlStyle>> =
    lines.iter().map(|line| classify_sql_line(line, &mut in_block_comment)).collect();
  let mut painting_row: Option<usize> = None;
  let mut char_index = 0usize;
  for y in inner.y..inner.bottom() {
    let gutter: String =
      (inner.x..inner.x.saturating_add(gutter_width)).map(|x| buf[(x, y)].symbol()).collect();
    if let Some(number) = gutter_line_number(&gutter) {
      painting_row = Some(number.saturating_sub(1));
      char_index = 0;
    }
    let Some(row) = painting_row else {
      continue;
    };
    let Some(row_styles) = styles.get(row) else {
      continue;
    };
    for x in inner.x.saturating_add(gutter_width)..inner.right() {
      let symbol = buf[(x, y)].symbol().to_owned();
      if symbol.is_empty() || symbol == " " && char_index >= row_styles.len() {
        continue;
      }
      let width = symbol.chars().count().max(1);
      if let Some(style) = row_styles.get(char_index) {
        match style {
          SqlStyle::Comment => {
            buf[(x, y)].set_fg(theme.muted);
          },
          SqlStyle::String => {
            buf[(x, y)].set_fg(theme.string);
          },
          SqlStyle::Number => {
            buf[(x, y)].set_fg(theme.number);
          },
          SqlStyle::Keyword => {
            buf[(x, y)].set_style(Style::default().fg(theme.keyword).bold());
          },
          SqlStyle::Other => {},
        }
      }
      char_index = char_index.saturating_add(width);
    }
  }
}

fn highlight_search_matches(
  buf: &mut Buffer,
  inner: Rect,
  lines: &[String],
  gutter_width: u16,
  spans: &[SearchSpan],
  selection_bg: Color,
) {
  if spans.is_empty() {
    return;
  }
  let line_lens: Vec<usize> = lines.iter().map(|line| line.chars().count()).collect();
  let mut painting_row: Option<usize> = None;
  let mut char_index = 0usize;
  for y in inner.y..inner.bottom() {
    let gutter: String =
      (inner.x..inner.x.saturating_add(gutter_width)).map(|x| buf[(x, y)].symbol()).collect();
    if let Some(number) = gutter_line_number(&gutter) {
      painting_row = Some(number.saturating_sub(1));
      char_index = 0;
    }
    let Some(row) = painting_row else {
      continue;
    };
    let line_len = line_lens.get(row).copied().unwrap_or(0);
    for x in inner.x.saturating_add(gutter_width)..inner.right() {
      let symbol = buf[(x, y)].symbol().to_owned();
      if symbol.is_empty() || symbol == " " && char_index >= line_len {
        continue;
      }
      let width = symbol.chars().count().max(1);
      if buf[(x, y)].bg != selection_bg
        && let Some(span) = spans
          .iter()
          .find(|span| span.row == row && char_index >= span.start && char_index < span.end)
      {
        if span.current {
          buf[(x, y)].set_style(Style::default().fg(Color::Green).add_modifier(Modifier::REVERSED));
        } else {
          buf[(x, y)].modifier.insert(Modifier::UNDERLINED);
        }
      }
      char_index = char_index.saturating_add(width);
    }
  }
}

fn editor_is_empty(textarea: &TextArea<'_>) -> bool {
  textarea.lines().iter().all(|line| line.is_empty())
}

fn paint_empty_editor_hint(buf: &mut Buffer, inner: Rect, gutter_width: u16, theme: &Theme) {
  let hint = "F5 Run current · F9 Run buffer · F8 Format";
  let y = inner.y;
  let start_x = inner.x.saturating_add(gutter_width);
  for (index, ch) in hint.chars().enumerate() {
    let x = start_x.saturating_add(index as u16);
    if x >= inner.right() {
      break;
    }
    buf[(x, y)].set_char(ch).set_fg(theme.muted);
  }
}

fn extend_visual_line_highlight(buf: &mut Buffer, inner: Rect, select_style: Style, theme: &Theme) {
  let select_bg = match select_style.bg {
    Some(color) if color != Color::Reset => color,
    _ => theme.selection,
  };
  for y in inner.y..inner.bottom() {
    let first = (inner.x..inner.right())
      .find(|&x| buf[(x, y)].bg == select_bg || buf[(x, y)].modifier.contains(Modifier::REVERSED));
    let Some(first) = first else {
      continue;
    };
    for x in first..inner.right() {
      buf[(x, y)].set_bg(select_bg);
    }
  }
}

impl EditorComponent for Editor<'_> {
  fn object_at_cursor(&self, driver: Driver) -> Option<ObjectRef> {
    Editor::object_at_cursor(self, driver)
  }
}

impl Component for Editor<'_> {
  fn captures_key(&self, key: crossterm::event::KeyEvent) -> bool {
    if self.current().vim_state.is_searching() {
      return match key.code {
        KeyCode::Char('w') if key.modifiers == KeyModifiers::CONTROL => true,
        KeyCode::Char(_) if key.modifiers.is_empty() => true,
        KeyCode::Backspace | KeyCode::Enter | KeyCode::Esc => key.modifiers.is_empty(),
        _ => false,
      };
    }
    let KeyCode::Char(c) = key.code else {
      return false;
    };
    key.modifiers.is_empty() && self.current().vim_state.captures_app_char(c)
  }

  fn search_prompt_text(&self) -> Option<&str> {
    self.current().vim_state.search_prompt_text()
  }

  fn commit_search_keep_cursor(&mut self) {
    self.current_mut().vim_state.commit_search_keep_cursor();
  }

  fn footer_status(&self, app_state: &AppState) -> Option<String> {
    if let Some(pattern) = self.current().vim_state.search_prompt_text() {
      return Some(format!("/{pattern}"));
    }
    let mode = self.current().vim_state.mode.to_string();
    let sql = self.current().textarea.lines().join("\n");
    let dialect = get_dialect(app_state.driver);
    let Ok(stmts) = sql_script::split_script(&sql, &*dialect) else {
      return Some(mode);
    };
    if stmts.len() > 1 {
      let cursor = self.current().textarea.cursor();
      let current =
        sql_script::statement_at(&stmts, (cursor.0, cursor.1)).map(|index| index + 1).unwrap_or(0);
      Some(format!("{mode}  stmt {current}/{}", stmts.len()))
    } else {
      Some(mode)
    }
  }

  fn register_action_handler(&mut self, tx: UnboundedSender<Action>) -> Result<()> {
    let previous = self.command_tx.clone();
    self.current_mut().vim_state.register_action_handler(previous)?;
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
    if app_state.focus != Focus::Editor {
      return Ok(None);
    }
    match mouse.kind {
      MouseEventKind::ScrollDown => {
        self.current_mut().textarea.scroll((1, 0));
        self.completion_viewport.scroll(1, 0);
      },
      MouseEventKind::ScrollUp => {
        self.current_mut().textarea.scroll((-1, 0));
        self.completion_viewport.scroll(-1, 0);
      },
      MouseEventKind::ScrollLeft => {
        self.transition_vim_state(
          Input { key: Key::Char('h'), ctrl: false, alt: false, shift: false },
          app_state,
        )?;
      },
      MouseEventKind::ScrollRight => {
        self.transition_vim_state(
          Input { key: Key::Char('j'), ctrl: false, alt: false, shift: false },
          app_state,
        )?;
      },
      MouseEventKind::Up(_) => {
        if let Some(strip) = self.tab_strip
          && strip.contains(Position::new(mouse.column, mouse.row))
        {
          let titles: Vec<String> =
            self.consoles.iter().map(|console| console.name.clone()).collect();
          if let Some(index) = console_tab_at(strip, &titles, mouse.column) {
            self.select_console(index);
          }
        }
      },
      _ => {},
    };
    Ok(None)
  }

  fn handle_events(
    &mut self,
    event: Option<Event>,
    last_tick_key_events: Vec<KeyEvent>,
    app_state: &AppState,
  ) -> Result<Option<Action>> {
    if app_state.focus != Focus::Editor {
      return Ok(None);
    }
    self.drain_completion_responses();
    self.current_mut().consumed_format_undo_group = false;
    let selected_before = self.selected;
    let before = self.current().textarea.lines().to_vec();
    let cursor_before = self.current().textarea.cursor();
    if let Some(Event::Paste(text)) = event {
      self.current_mut().textarea.insert_str(text);
    } else if let Some(Event::Mouse(event)) = event {
      self.handle_mouse_events(event, app_state).unwrap();
    } else if let Some(Event::Key(key)) = event {
      let input = Input::from(key);
      self.transition_vim_state(input, app_state)?;
    };
    if self.selected != selected_before {
      return Ok(None);
    }
    let lines_changed = self.current().textarea.lines() != before;
    let consumed_group = self.current().consumed_format_undo_group;
    let insert_mode = self.current().vim_state.mode == Mode::Insert;
    let cursor = self.current().textarea.cursor();
    if lines_changed && !consumed_group {
      self.current_mut().format_undo_group = None;
    }
    if insert_mode && lines_changed {
      if self.suppress_next_completion_request {
        self.suppress_next_completion_request = false;
      } else {
        self.request_completion(app_state, false);
      }
    } else if cursor != cursor_before
      && (self.completion.is_visible() || self.pending_request_snapshot.is_some())
    {
      self.completion.dismiss();
      self.cancel_completion();
      self.pending_request_snapshot = None;
    }
    Ok(None)
  }

  fn update(&mut self, action: Action, app_state: &AppState) -> Result<Option<Action>> {
    self.drain_completion_responses();
    if app_state.focus != Focus::Editor && self.completion.is_visible() {
      self.completion.dismiss();
      self.cancel_completion();
    }
    match action {
      Action::TriggerCompletion => self.request_completion(app_state, true),
      Action::RequestExternalEditor => {
        self.completion.dismiss();
        self.cancel_completion();
        self.pending_request_snapshot = None;
        let lines = self.current().textarea.lines().to_vec();
        if let Some(sender) = &self.command_tx {
          sender.send(Action::EditQueryExternally(lines))?;
        }
      },
      Action::FormatQuery => {
        self.completion.dismiss();
        self.cancel_completion();
        if self.current().pending_format.is_some() {
          return Ok(None);
        }
        let sql = self.current().textarea.lines().join("\n");
        if sql.trim().is_empty() {
          return Ok(None);
        }
        self.next_format_generation = self.next_format_generation.saturating_add(1);
        let generation = self.next_format_generation;
        let snapshot = self.current().textarea.lines().to_vec();
        self.current_mut().pending_format = Some(PendingFormat { generation, snapshot });
        if let Some(sender) = &self.command_tx {
          sender
            .send(Action::RequestFormatQuery { lines: formatter::query_lines(&sql), generation })?;
        }
      },
      Action::ApplyFormattedQuery { lines, generation } => {
        let Some(index) = self.consoles.iter().position(|console| {
          console.pending_format.as_ref().is_some_and(|pending| pending.generation == generation)
        }) else {
          return Ok(None);
        };
        let snapshot = self.consoles[index].pending_format.as_ref().unwrap().snapshot.clone();
        if self.consoles[index].textarea.lines() != snapshot {
          self.consoles[index].pending_format = None;
          if let Some(sender) = &self.command_tx {
            sender.send(Action::FormatQueryFailed {
              message: "query changed while formatting".to_string(),
              generation,
            })?;
          }
          return Ok(None);
        }
        let formatted = Self::strip_one_trailing_newline(&lines.join("\n")).to_string();
        let current = self.consoles[index].textarea.lines().join("\n");
        if formatted == current {
          self.consoles[index].pending_format = None;
          return Ok(None);
        }
        let n = Self::replace_buffer_for_format(&mut self.consoles[index].textarea, &formatted);
        self.consoles[index].format_undo_group =
          Some(FormatUndoGroup { undo_steps: n, redo_steps: 0 });
        let visual = matches!(
          self.consoles[index].vim_state.mode,
          Mode::Visual | Mode::VisualLine | Mode::Operator(_)
        );
        self.consoles[index].pending_format = None;
        if visual && index == self.selected {
          self.reset_vim_to_normal()?;
        }
      },
      Action::FormatQueryFailed { generation, .. } => {
        if let Some(console) = self.consoles.iter_mut().find(|console| {
          console.pending_format.as_ref().is_some_and(|pending| pending.generation == generation)
        }) {
          console.pending_format = None;
        }
      },
      Action::SubmitEditorQueryBypassParser => {
        self.dispatch_submit(app_state, true)?;
      },
      Action::SubmitEditorQuery => {
        self.dispatch_submit(app_state, false)?;
      },
      Action::ExplainEditorQuery => {
        self.dispatch_explain(app_state, false)?;
      },
      Action::ExplainAnalyzeEditorQuery => {
        self.dispatch_explain(app_state, true)?;
      },
      Action::SubmitEditorBuffer => {
        self.dispatch_buffer(app_state, false)?;
      },
      Action::QueryToEditor(lines) => {
        self.completion.dismiss();
        self.cancel_completion();
        self.next_format_generation = self.next_format_generation.saturating_add(1);
        let console = self.current_mut();
        console.pending_format = None;
        console.format_undo_group = None;
        console.textarea = TextArea::from(lines.clone());
        Self::configure_textarea(&mut console.textarea);
      },
      Action::CopyData(data) => {
        self.current_mut().textarea.set_yank_text(data);
      },
      Action::ShowConsoleChooser => {
        self.open_console_chooser()?;
      },
      Action::SelectConsole(index) => {
        self.select_console(index);
      },
      Action::NewConsole => {
        self.add_console();
      },
      Action::CloseConsole(index) => {
        self.close_console(index);
      },
      Action::RenameConsole { index, name } => {
        self.rename_console(index, name);
      },
      Action::RecordConsoleLastRun(sql) => {
        self.current_mut().last_submitted_sql = sql;
      },
      _ => {},
    }
    Ok(None)
  }

  fn draw(&mut self, f: &mut Frame<'_>, area: Rect, app_state: &AppState) -> Result<()> {
    self.drain_completion_responses();
    let focused = app_state.focus == Focus::Editor;
    let show_strip = self.consoles.len() > 1;
    let statement_rows = self.current_statement_rows(app_state.driver);
    let visual_line = self.current().vim_state.mode == Mode::VisualLine;
    let insert_completion =
      focused && self.current().vim_state.mode == Mode::Insert && self.completion.is_visible();
    let theme = &app_state.theme;
    let cursor_style = self.cursor_style;
    let line_number_style =
      if focused { Style::default().fg(theme.line_number) } else { Style::new().dim() };

    let block = self.current().vim_state.mode.block().border_style(theme.focused_border(focused));
    let inner = block.inner(area);
    let (text_area, highlight_inner) = if show_strip {
      f.render_widget(block, area);
      let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Fill(1)])
        .split(inner);
      self.tab_strip = Some(chunks[0]);
      let titles: Vec<String> = self.consoles.iter().map(|console| console.name.clone()).collect();
      let tabs = Tabs::new(titles)
        .highlight_style(Style::new().fg(theme.focus).reversed())
        .select(self.selected.min(self.consoles.len().saturating_sub(1)))
        .padding(CONSOLE_TAB_PADDING_LEFT, CONSOLE_TAB_PADDING_RIGHT)
        .divider(CONSOLE_TAB_DIVIDER);
      f.render_widget(tabs, chunks[0]);
      let console = self.current_mut();
      console.textarea.set_block(Block::default());
      (chunks[1], chunks[1])
    } else {
      self.tab_strip = None;
      let console = self.current_mut();
      console.textarea.set_block(block);
      (area, inner)
    };

    let gutter_width;
    let selection_style;
    let empty;
    let lines;
    let screen_cursor;
    {
      let console = self.current_mut();
      console.textarea.set_cursor_style(cursor_style);
      console.textarea.set_line_number_style(line_number_style);
      console.textarea.set_cursor_line_style(Style::default().not_underlined());
      console.textarea.set_hard_tab_indent(false);
      console.textarea.set_tab_length(2);
      console.textarea.set_selection_style(Style::default().bg(theme.selection));
      f.render_widget(&console.textarea, text_area);
      gutter_width = console.textarea.lines().len().max(1).ilog10() as u16 + 3;
      selection_style = console.textarea.selection_style();
      empty = editor_is_empty(&console.textarea);
      lines = console.textarea.lines().to_vec();
      screen_cursor = console.textarea.screen_cursor();
    }
    let search_spans = {
      let console = self.current();
      console.vim_state.search_spans(&console.textarea)
    };

    if visual_line {
      extend_visual_line_highlight(f.buffer_mut(), highlight_inner, selection_style, theme);
    } else if let Some((first, last)) = statement_rows {
      highlight_statement_rows(
        f.buffer_mut(),
        highlight_inner,
        first,
        last,
        gutter_width,
        focused,
        theme,
      );
    }
    highlight_sql_syntax(f.buffer_mut(), highlight_inner, &lines, gutter_width, theme);
    highlight_search_matches(
      f.buffer_mut(),
      highlight_inner,
      &lines,
      gutter_width,
      &search_spans,
      selection_style.bg.unwrap_or(theme.selection),
    );
    if empty {
      paint_empty_editor_hint(f.buffer_mut(), highlight_inner, gutter_width, theme);
    }
    if insert_completion {
      let gutter_width = lines.len().max(1).ilog10() as u16 + 3;
      self.completion_viewport.keep_cursor_visible(screen_cursor, highlight_inner, gutter_width);
      if let Some(anchor) =
        cursor_anchor(highlight_inner, screen_cursor, self.completion_viewport, gutter_width)
      {
        render_dropdown(f, area, anchor, &self.completion.candidates, self.completion.selected);
      }
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::completion::{CompletionKind, CompletionSource, CursorPosition, TextRange};
  use crate::{components::app_state_with_focus, tui::Event};
  use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
  use ratatui::backend::TestBackend;

  #[test]
  fn highlights_consecutive_keywords() {
    let mut editor = Editor::new();
    editor.current_mut().textarea = TextArea::from(["SELECT FROM WHERE"]);
    editor.current_mut().textarea.move_cursor(CursorMove::End);
    let mut terminal = Terminal::new(TestBackend::new(30, 3)).unwrap();

    terminal
      .draw(|frame| editor.draw(frame, frame.area(), &app_state_with_focus(Focus::Editor)).unwrap())
      .unwrap();

    let highlighted: String = terminal
      .backend()
      .buffer()
      .content
      .iter()
      .filter(|cell| cell.fg == Color::Magenta && cell.symbol() != " ")
      .map(|cell| cell.symbol())
      .collect();
    assert_eq!(highlighted, "SELECTFROMWHERE");
  }

  #[test]
  fn wrapping_constraints_preview_query_does_not_panic() {
    let mut editor = Editor::new();
    editor
      .update(
        Action::QueryToEditor(vec![
          "select constraint_name, * from information_schema.table_constraints where table_schema = 'public' and table_name = 'users'".into(),
        ]),
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();
    let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
    terminal
      .draw(|frame| editor.draw(frame, frame.area(), &app_state_with_focus(Focus::Editor)).unwrap())
      .unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.to_ascii_lowercase().contains("select"), "{rendered}");
    let keyword_cells =
      terminal.backend().buffer().content.iter().filter(|cell| cell.fg == Color::Magenta).count();
    assert!(keyword_cells > 0, "wrapped SQL should still highlight keywords");
  }

  #[test]
  fn new_editor_wraps_long_lines() {
    let editor = Editor::new();
    assert_eq!(editor.current().textarea.wrap_mode(), WrapMode::WordOrGlyph);
  }

  #[test]
  fn query_to_editor_keeps_wrap_mode() {
    let mut editor = Editor::new();
    editor.current_mut().textarea.set_wrap_mode(WrapMode::None);
    editor
      .update(Action::QueryToEditor(vec!["select 1".into()]), &app_state_with_focus(Focus::Editor))
      .unwrap();
    assert_eq!(editor.current_mut().textarea.wrap_mode(), WrapMode::WordOrGlyph);
    assert_eq!(editor.current_mut().textarea.lines(), &["select 1"]);
  }

  #[test]
  fn visual_line_highlights_the_full_editor_row() {
    let mut editor = Editor::new();
    editor.current_mut().textarea = TextArea::from(["select 1;", "select 2 from dual;"]);
    editor.transition_vim_state(char_input('V'), &app_state_with_focus(Focus::Editor)).unwrap();
    assert_eq!(editor.current_mut().vim_state.mode, Mode::VisualLine);

    let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
    terminal
      .draw(|frame| editor.draw(frame, frame.area(), &app_state_with_focus(Focus::Editor)).unwrap())
      .unwrap();

    let buf = terminal.backend().buffer();
    let mut highlighted_row = None;
    for y in 0..buf.area.height {
      let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
      if row.contains("select 1;") {
        highlighted_row = Some(y);
        break;
      }
    }
    let y = highlighted_row.expect("query line should be visible");
    let select_bg = Color::LightBlue;
    let selected: Vec<u16> = (0..buf.area.width).filter(|&x| buf[(x, y)].bg == select_bg).collect();
    assert!(!selected.is_empty(), "visual-line should highlight the row");
    let last_selected = *selected.last().unwrap();
    assert!(
      last_selected >= buf.area.width.saturating_sub(2),
      "visual-line highlight should extend to the end of the row, last selected col={last_selected}"
    );
  }

  #[test]
  fn visual_line_highlights_the_last_row_when_extending_down() {
    let mut editor = Editor::new();
    editor.current_mut().textarea = TextArea::from(["select 1;", "select 2 from dual;"]);
    let state = app_state_with_focus(Focus::Editor);
    editor.transition_vim_state(char_input('V'), &state).unwrap();
    editor.transition_vim_state(char_input('j'), &state).unwrap();
    assert_eq!(editor.current_mut().textarea.cursor(), (1, 0));

    let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
    terminal.draw(|frame| editor.draw(frame, frame.area(), &state).unwrap()).unwrap();

    let buf = terminal.backend().buffer();
    let select_bg = Color::LightBlue;
    let mut found_last = false;
    for y in 0..buf.area.height {
      let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
      if !row.contains("select 2 from dual;") {
        continue;
      }
      let selected: Vec<u16> =
        (0..buf.area.width).filter(|&x| buf[(x, y)].bg == select_bg).collect();
      assert!(!selected.is_empty(), "last visual-line row should be highlighted");
      let last_selected = *selected.last().unwrap();
      assert!(
        last_selected >= buf.area.width.saturating_sub(2),
        "last visual-line row should fill to the end, last selected col={last_selected}"
      );
      found_last = true;
    }
    assert!(found_last, "second query line should be visible");
  }

  #[test]
  fn visual_line_uses_theme_selection() {
    let mut editor = Editor::new();
    editor.current_mut().textarea = TextArea::from(["select 1;"]);
    let mut state = app_state_with_focus(Focus::Editor);
    state.theme.selection = Color::Cyan;
    editor.transition_vim_state(char_input('V'), &state).unwrap();

    let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
    terminal.draw(|frame| editor.draw(frame, frame.area(), &state).unwrap()).unwrap();

    let buf = terminal.backend().buffer();
    let mut highlighted_row = None;
    for y in 0..buf.area.height {
      let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
      if row.contains("select 1;") {
        highlighted_row = Some(y);
        break;
      }
    }
    let y = highlighted_row.expect("query line should be visible");
    let selected: Vec<u16> =
      (0..buf.area.width).filter(|&x| buf[(x, y)].bg == Color::Cyan).collect();
    assert!(!selected.is_empty(), "visual-line should use [theme] selection");
    assert!(
      (0..buf.area.width).all(|x| buf[(x, y)].bg != Color::LightBlue),
      "default LightBlue must not win over [theme] selection"
    );
  }

  fn response(candidates: &[&str]) -> CompletionResponse {
    CompletionResponse {
      generation: 1,
      replacement_range: TextRange {
        start: CursorPosition { row: 0, col: 0 },
        end: CursorPosition { row: 0, col: 0 },
      },
      candidates: candidates
        .iter()
        .map(|candidate| {
          CompletionCandidate::new(*candidate, CompletionKind::Keyword, CompletionSource::SqlSyntax)
        })
        .collect(),
      missing_columns: Vec::new(),
    }
  }

  fn char_input(c: char) -> Input {
    Input { key: Key::Char(c), ctrl: false, alt: false, shift: false }
  }

  fn backspace_input() -> Input {
    Input { key: Key::Backspace, ctrl: false, alt: false, shift: false }
  }

  fn enter_input() -> Input {
    Input { key: Key::Enter, ctrl: false, alt: false, shift: false }
  }

  #[test]
  fn search_prompt_captures_question_mark_and_does_not_autopair() {
    let app_state = app_state_with_focus(Focus::Editor);
    let mut editor = Editor::new();
    editor.current_mut().textarea = TextArea::from(["select ? from t"]);
    editor.transition_vim_state(char_input('/'), &app_state).unwrap();
    assert!(editor.current().vim_state.is_searching());
    assert!(editor.captures_key(KeyEvent::from(KeyCode::Char('?'))));
    assert!(!editor.captures_key(KeyEvent::from(KeyCode::F(5))));
    assert!(!editor.captures_key(KeyEvent::from(KeyCode::F(1))));
    editor.transition_vim_state(char_input('?'), &app_state).unwrap();
    assert_eq!(editor.search_prompt_text(), Some("?"));
    assert_eq!(editor.current().textarea.lines(), &["select ? from t"]);
    editor.transition_vim_state(enter_input(), &app_state).unwrap();
    assert!(!editor.current().vim_state.is_searching());
    assert_eq!(editor.current().textarea.cursor(), (0, 7));
  }

  #[test]
  fn search_prompt_shows_slash_in_footer_status() {
    let app_state = app_state_with_focus(Focus::Editor);
    let mut editor = Editor::new();
    editor.current_mut().textarea = TextArea::from(["select 1"]);
    editor.transition_vim_state(char_input('/'), &app_state).unwrap();
    editor.transition_vim_state(char_input('s'), &app_state).unwrap();
    assert_eq!(editor.footer_status(&app_state).as_deref(), Some("/s"));
  }

  #[test]
  fn wrap_safe_search_overlay_paints_matches_and_keeps_keyword_magenta() {
    let app_state = app_state_with_focus(Focus::Editor);
    let mut editor = Editor::new();
    editor
      .update(
        Action::QueryToEditor(vec![
          "select constraint_name, * from information_schema.table_constraints where table_schema = 'public' and table_name = 'users'".into(),
        ]),
        &app_state,
      )
      .unwrap();
    assert_eq!(editor.current().textarea.wrap_mode(), WrapMode::WordOrGlyph);
    for c in "/constraint".chars() {
      editor.transition_vim_state(char_input(c), &app_state).unwrap();
    }
    editor.transition_vim_state(enter_input(), &app_state).unwrap();

    let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
    terminal.draw(|frame| editor.draw(frame, frame.area(), &app_state).unwrap()).unwrap();

    let buf = terminal.backend().buffer();
    let keyword_cells = buf.content.iter().filter(|cell| cell.fg == Color::Magenta).count();
    assert!(keyword_cells > 0, "wrapped SQL should still highlight keywords");
    let current = buf
      .content
      .iter()
      .filter(|cell| cell.fg == Color::Green && cell.modifier.contains(Modifier::REVERSED))
      .count();
    let others =
      buf.content.iter().filter(|cell| cell.modifier.contains(Modifier::UNDERLINED)).count();
    assert!(current > 0, "current match should be green reversed");
    assert!(others > 0, "other matches should be underlined");
  }

  #[test]
  fn insert_question_mark_is_still_captured() {
    let editor = Editor::new();
    assert!(!editor.captures_key(KeyEvent::from(KeyCode::Char('?'))));
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    assert!(editor.captures_key(KeyEvent::from(KeyCode::Char('?'))));
  }

  #[test]
  fn autopairs_supported_opening_characters() {
    let app_state = app_state_with_focus(Focus::Editor);

    for (open, close) in AUTOPAIRS {
      let mut editor = Editor::new();
      editor.current_mut().vim_state = Vim::new(Mode::Insert);

      editor.transition_vim_state(char_input(open), &app_state).unwrap();

      assert_eq!(
        editor.current_mut().textarea.lines(),
        &[format!("{open}{close}")],
        "opening {open:?}"
      );
      assert_eq!(editor.current_mut().textarea.cursor(), (0, 1), "opening {open:?}");
    }
  }

  #[test]
  fn autopairs_before_whitespace() {
    let app_state = app_state_with_focus(Focus::Editor);

    for (open, close) in AUTOPAIRS {
      let mut editor = Editor::new();
      editor.current_mut().vim_state = Vim::new(Mode::Insert);
      editor.current_mut().textarea.insert_str(" suffix");
      for _ in 0.." suffix".chars().count() {
        editor.current_mut().textarea.move_cursor(CursorMove::Back);
      }

      editor.transition_vim_state(char_input(open), &app_state).unwrap();

      assert_eq!(
        editor.current_mut().textarea.lines(),
        &[format!("{open}{close} suffix")],
        "opening {open:?}"
      );
      assert_eq!(editor.current_mut().textarea.cursor(), (0, 1), "opening {open:?}");
    }
  }

  #[test]
  fn autopairs_do_not_close_before_non_whitespace() {
    let app_state = app_state_with_focus(Focus::Editor);

    for (open, _) in AUTOPAIRS {
      let mut editor = Editor::new();
      editor.current_mut().vim_state = Vim::new(Mode::Insert);
      editor.current_mut().textarea.insert_str("suffix");
      for _ in 0.."suffix".chars().count() {
        editor.current_mut().textarea.move_cursor(CursorMove::Back);
      }

      editor.transition_vim_state(char_input(open), &app_state).unwrap();

      assert_eq!(
        editor.current_mut().textarea.lines(),
        &[format!("{open}suffix")],
        "opening {open:?}"
      );
      assert_eq!(editor.current_mut().textarea.cursor(), (0, 1), "opening {open:?}");
    }
  }

  #[test]
  fn autopairs_skips_an_adjacent_closing_character() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    let app_state = app_state_with_focus(Focus::Editor);

    editor.transition_vim_state(char_input('('), &app_state).unwrap();
    editor.transition_vim_state(char_input(')'), &app_state).unwrap();

    assert_eq!(editor.current_mut().textarea.lines(), &["()"]);
    assert_eq!(editor.current_mut().textarea.cursor(), (0, 2));
  }

  #[test]
  fn autopairs_backspace_removes_both_halves() {
    let app_state = app_state_with_focus(Focus::Editor);

    for (open, _) in AUTOPAIRS {
      let mut editor = Editor::new();
      editor.current_mut().vim_state = Vim::new(Mode::Insert);
      editor.transition_vim_state(char_input(open), &app_state).unwrap();

      editor.transition_vim_state(backspace_input(), &app_state).unwrap();

      assert_eq!(editor.current_mut().textarea.lines(), &[""], "opening {open:?}");
      assert_eq!(editor.current_mut().textarea.cursor(), (0, 0), "opening {open:?}");
    }
  }

  #[test]
  fn autopairs_can_be_disabled() {
    let mut editor = Editor::new();
    editor.config.settings.autopairs_enabled = Some(false);
    editor.current_mut().vim_state = Vim::new(Mode::Insert);

    editor.transition_vim_state(char_input('('), &app_state_with_focus(Focus::Editor)).unwrap();

    assert_eq!(editor.current_mut().textarea.lines(), &["("]);
    assert_eq!(editor.current_mut().textarea.cursor(), (0, 1));
  }

  #[test]
  fn paste_keeps_multiline_editor_input() {
    let mut editor = Editor::new();

    editor
      .handle_events(
        Some(Event::Paste("select 1;\nselect 2;".to_string())),
        Vec::new(),
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();

    assert_eq!(editor.current_mut().textarea.lines(), &["select 1;", "select 2;"]);
  }

  #[test]
  fn completion_accepts_against_live_token_range() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.current_mut().textarea.insert_str("sel");
    editor.apply_completion_response(response(&["SELECT"]));

    editor
      .transition_vim_state(
        Input { key: Key::Tab, ctrl: false, alt: false, shift: false },
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();

    assert_eq!(editor.current_mut().textarea.lines(), &["SELECT"]);
    assert!(!editor.completion.is_visible());
  }

  #[test]
  fn completion_accepts_insert_text_while_displaying_label() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.current_mut().textarea.insert_str("full");
    let mut completion_response = response(&[]);
    completion_response.candidates.push(
      CompletionCandidate::new("full name", CompletionKind::Column, CompletionSource::Database)
        .with_insert_text("\"full name\""),
    );
    editor.apply_completion_response(completion_response);

    assert_eq!(editor.completion.candidates[0].label, "full name");
    editor
      .transition_vim_state(
        Input { key: Key::Tab, ctrl: false, alt: false, shift: false },
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();

    assert_eq!(editor.current_mut().textarea.lines(), &["\"full name\""]);
  }

  #[test]
  fn completion_closes_an_existing_open_identifier_quote() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.current_mut().textarea.insert_str("select \"fu");
    let mut completion_response = response(&[]);
    completion_response.candidates.push(
      CompletionCandidate::new("full name", CompletionKind::Column, CompletionSource::Database)
        .with_insert_text("\"full name\""),
    );
    editor.apply_completion_response(completion_response);

    editor
      .transition_vim_state(
        Input { key: Key::Tab, ctrl: false, alt: false, shift: false },
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();

    assert_eq!(editor.current_mut().textarea.lines(), &["select \"full name\""]);
  }

  #[test]
  fn completion_replaces_an_autopaired_identifier_quote() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.current_mut().textarea.insert_str("select ");
    let app_state = app_state_with_focus(Focus::Editor);
    editor.transition_vim_state(char_input('"'), &app_state).unwrap();
    editor.transition_vim_state(char_input('f'), &app_state).unwrap();
    editor.transition_vim_state(char_input('u'), &app_state).unwrap();
    let mut completion_response = response(&[]);
    completion_response.candidates.push(
      CompletionCandidate::new("full name", CompletionKind::Column, CompletionSource::Database)
        .with_insert_text("\"full name\""),
    );
    editor.apply_completion_response(completion_response);

    editor
      .transition_vim_state(
        Input { key: Key::Tab, ctrl: false, alt: false, shift: false },
        &app_state,
      )
      .unwrap();

    assert_eq!(editor.current_mut().textarea.lines(), &["select \"full name\""]);
  }

  #[test]
  fn function_completion_replaces_an_autopaired_identifier_quote() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.current_mut().textarea.insert_str("select ");
    let app_state = app_state_with_focus(Focus::Editor);
    editor.transition_vim_state(char_input('"'), &app_state).unwrap();
    editor.transition_vim_state(char_input('f'), &app_state).unwrap();
    editor.transition_vim_state(char_input('u'), &app_state).unwrap();
    let mut completion_response = response(&[]);
    completion_response.candidates.push(
      CompletionCandidate::new(
        "function_name(integer)",
        CompletionKind::Function,
        CompletionSource::Database,
      )
      .with_insert_text("function_name"),
    );
    editor.apply_completion_response(completion_response);

    editor
      .transition_vim_state(
        Input { key: Key::Tab, ctrl: false, alt: false, shift: false },
        &app_state,
      )
      .unwrap();

    assert_eq!(editor.current_mut().textarea.lines(), &["select \"function_name\""]);
  }

  #[test]
  fn mysql_completion_replaces_an_autopaired_backtick() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.current_mut().textarea.insert_str("select ");
    let mut app_state = app_state_with_focus(Focus::Editor);
    app_state.driver = crate::cli::Driver::MySql;
    editor.transition_vim_state(char_input('`'), &app_state).unwrap();
    editor.transition_vim_state(char_input('o'), &app_state).unwrap();
    editor.transition_vim_state(char_input('r'), &app_state).unwrap();
    let mut completion_response = response(&[]);
    completion_response.candidates.push(
      CompletionCandidate::new("order details", CompletionKind::Table, CompletionSource::Database)
        .with_insert_text("`order details`"),
    );
    editor.apply_completion_response(completion_response);

    editor
      .transition_vim_state(
        Input { key: Key::Tab, ctrl: false, alt: false, shift: false },
        &app_state,
      )
      .unwrap();

    assert_eq!(editor.current_mut().textarea.lines(), &["select `order details`"]);
  }

  #[test]
  fn modified_enter_executes_query_instead_of_accepting_completion() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.current_mut().textarea.insert_str("sel");
    editor.apply_completion_response(response(&["SELECT"]));
    let (action_tx, mut action_rx) = mpsc::unbounded_channel();
    editor.register_action_handler(action_tx).unwrap();

    editor
      .transition_vim_state(
        Input { key: Key::Enter, ctrl: false, alt: true, shift: false },
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();

    assert_eq!(editor.current_mut().textarea.lines(), &["sel"]);
    assert_eq!(action_rx.try_recv().unwrap(), Action::Query(vec!["sel".into()], false, false));
    assert_eq!(editor.current_mut().vim_state.mode, Mode::Normal);
    assert!(!editor.completion.is_visible());
  }

  #[test]
  fn modified_enter_executes_non_empty_visual_selection() {
    let mut editor = Editor::new();
    editor.current_mut().textarea = TextArea::from(["select 1;", "select 2;"]);
    editor.current_mut().textarea.move_cursor(CursorMove::Bottom);
    editor.current_mut().textarea.start_selection();
    editor.current_mut().textarea.move_cursor(CursorMove::End);
    editor.current_mut().vim_state = Vim::new(Mode::Visual);
    let (action_tx, mut action_rx) = mpsc::unbounded_channel();
    editor.register_action_handler(action_tx).unwrap();

    editor
      .transition_vim_state(
        Input { key: Key::Enter, ctrl: false, alt: true, shift: false },
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();

    assert_eq!(
      action_rx.try_recv().unwrap(),
      Action::Query(vec!["select 2;".into()], false, false)
    );
  }

  #[test]
  fn submit_action_runs_the_statement_under_the_caret() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    let state = app_state_with_focus(Focus::Editor);
    editor.current_mut().textarea = TextArea::from(["select 1;", "select 2;"]);
    editor.current_mut().textarea.move_cursor(CursorMove::Jump(1, 0));
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.update(Action::SubmitEditorQuery, &state).unwrap();
    assert_eq!(rx.try_recv().unwrap(), Action::Query(vec!["select 2;".into()], false, false));
  }

  #[test]
  fn submit_action_prompts_for_postgres_placeholders() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    let state = app_state_with_focus(Focus::Editor);
    editor.current_mut().textarea = TextArea::from(["select $1;"]);
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.update(Action::SubmitEditorQuery, &state).unwrap();
    let Action::ShowParameters { sql, bypass, script } = rx.try_recv().unwrap() else {
      panic!("expected parameters prompt");
    };
    assert_eq!(sql, ["select $1;"]);
    assert!(!bypass);
    assert!(!script);
  }

  #[test]
  fn submit_action_opens_chooser_on_a_blank_line() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    let state = app_state_with_focus(Focus::Editor);
    editor.current_mut().textarea = TextArea::from(["select 1;", "", "select 2;"]);
    editor.current_mut().textarea.move_cursor(CursorMove::Jump(1, 0));
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.update(Action::SubmitEditorQuery, &state).unwrap();
    let Action::ShowExecuteChooser { options, bypass, wrap } = rx.try_recv().unwrap() else {
      panic!("expected chooser");
    };
    assert!(!bypass);
    assert_eq!(wrap, None);
    assert!(options.iter().any(|choice| choice.buffer));
    assert!(options.iter().any(|choice| choice.query.contains("select 1")));
    assert!(options.iter().any(|choice| choice.query.contains("select 2")));
  }

  #[test]
  fn explain_action_wraps_the_statement_under_the_caret() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    let state = app_state_with_focus(Focus::Editor);
    editor.current_mut().textarea = TextArea::from(["select 1;", "select 2;"]);
    editor.current_mut().textarea.move_cursor(CursorMove::Jump(1, 0));
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.update(Action::ExplainEditorQuery, &state).unwrap();
    assert_eq!(
      rx.try_recv().unwrap(),
      Action::Query(vec!["EXPLAIN select 2;".into()], false, false)
    );
  }

  #[test]
  fn explain_analyze_action_wraps_with_analyze() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    let state = app_state_with_focus(Focus::Editor);
    editor.current_mut().textarea = TextArea::from(["select 1;"]);
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.update(Action::ExplainAnalyzeEditorQuery, &state).unwrap();
    assert_eq!(
      rx.try_recv().unwrap(),
      Action::Query(vec!["EXPLAIN ANALYZE select 1;".into()], false, false)
    );
  }

  #[test]
  fn explain_action_is_noop_on_an_empty_buffer() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.update(Action::ExplainEditorQuery, &app_state_with_focus(Focus::Editor)).unwrap();
    assert!(rx.try_recv().is_err());
  }

  #[test]
  fn explain_action_opens_chooser_without_entire_buffer() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    let state = app_state_with_focus(Focus::Editor);
    editor.current_mut().textarea = TextArea::from(["select 1;", "", "select 2;"]);
    editor.current_mut().textarea.move_cursor(CursorMove::Jump(1, 0));
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.update(Action::ExplainEditorQuery, &state).unwrap();
    let Action::ShowExecuteChooser { options, bypass, wrap } = rx.try_recv().unwrap() else {
      panic!("expected chooser");
    };
    assert!(!bypass);
    assert_eq!(wrap, Some(ExplainWrapMode::Plan));
    assert!(options.iter().all(|choice| !choice.buffer));
    assert!(options.iter().any(|choice| choice.query.contains("select 1")));
    assert!(options.iter().any(|choice| choice.query.contains("select 2")));
  }

  #[test]
  fn explain_analyze_on_sqlite_is_unsupported() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    let mut state = app_state_with_focus(Focus::Editor);
    state.driver = crate::cli::Driver::Sqlite;
    editor.current_mut().textarea = TextArea::from(["select 1;"]);
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.update(Action::ExplainAnalyzeEditorQuery, &state).unwrap();
    let Action::ExplainUnsupported { sql, reason } = rx.try_recv().unwrap() else {
      panic!("expected unsupported");
    };
    assert!(sql.contains("select 1"));
    assert!(reason.contains("SQLite"));
  }

  #[test]
  fn visual_selection_of_a_subquery_runs_that_text() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select (select 1) as x;"]);
    editor.current_mut().textarea.move_cursor(CursorMove::Jump(0, 8));
    editor.current_mut().textarea.start_selection();
    editor.current_mut().textarea.move_cursor(CursorMove::Jump(0, 15));
    editor.current_mut().vim_state = Vim::new(Mode::Visual);
    editor.update(Action::SubmitEditorQuery, &app_state_with_focus(Focus::Editor)).unwrap();
    let Action::Query(lines, false, false) = rx.try_recv().unwrap() else {
      panic!("expected query");
    };
    assert_eq!(lines.join(""), "select 1");
  }

  #[test]
  fn submit_buffer_action_runs_every_statement() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select 1;", "select 2;"]);
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.update(Action::SubmitEditorBuffer, &app_state_with_focus(Focus::Editor)).unwrap();
    let Action::QueryScript { statements, confirmed, bypass } = rx.try_recv().unwrap() else {
      panic!("expected query script");
    };
    assert!(!confirmed);
    assert!(!bypass);
    assert_eq!(statements.len(), 2);
    assert!(statements[0].contains("select 1"));
    assert!(statements[1].contains("select 2"));
  }

  #[test]
  fn submit_buffer_prompts_once_for_shared_placeholders() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select $1;", "select $1;"]);
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.update(Action::SubmitEditorBuffer, &app_state_with_focus(Focus::Editor)).unwrap();
    let Action::ShowParameters { sql, bypass, script } = rx.try_recv().unwrap() else {
      panic!("expected parameters prompt");
    };
    assert!(script);
    assert!(!bypass);
    assert_eq!(sql.len(), 2);
    assert!(sql[0].contains("select $1"));
    assert!(sql[1].contains("select $1"));
  }

  #[test]
  fn submit_buffer_prompts_for_mysql_questions_in_script_order() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select ?;", "select ?;"]);
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    let mut state = app_state_with_focus(Focus::Editor);
    state.driver = crate::cli::Driver::MySql;
    editor.update(Action::SubmitEditorBuffer, &state).unwrap();
    let Action::ShowParameters { sql, script, .. } = rx.try_recv().unwrap() else {
      panic!("expected parameters prompt");
    };
    assert!(script);
    assert_eq!(sql.len(), 2);
  }

  #[test]
  fn bypass_submit_prompts_before_confirm() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select $1;"]);
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor
      .update(Action::SubmitEditorQueryBypassParser, &app_state_with_focus(Focus::Editor))
      .unwrap();
    let Action::ShowParameters { sql, bypass, script } = rx.try_recv().unwrap() else {
      panic!("expected parameters prompt");
    };
    assert_eq!(sql, ["select $1;"]);
    assert!(bypass);
    assert!(!script);
  }

  #[test]
  fn current_statement_rows_are_highlighted() {
    let mut editor = Editor::new();
    editor.current_mut().textarea = TextArea::from(["select 1;", "select 2 from dual;"]);
    editor.current_mut().textarea.move_cursor(CursorMove::Jump(0, 0));
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    let state = app_state_with_focus(Focus::Editor);

    let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
    terminal.draw(|frame| editor.draw(frame, frame.area(), &state).unwrap()).unwrap();

    let buf = terminal.backend().buffer();
    let highlight = crate::theme::Theme::default().statement;
    let mut found = false;
    for y in 0..buf.area.height {
      let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
      if !row.contains("select 1;") {
        continue;
      }
      found = (0..buf.area.width).any(|x| buf[(x, y)].bg == highlight);
      break;
    }
    assert!(found, "current statement rows should have a dim background");
    assert_ne!(highlight, Color::Rgb(32, 40, 52));
    let rendered: String = (0..buf.area.height)
      .flat_map(|y| (0..buf.area.width).map(move |x| buf[(x, y)].symbol().to_owned()))
      .collect();
    assert!(!rendered.contains("00:"), "editor title should not show stopwatch duration");
  }

  #[test]
  fn insert_colon_is_captured_normal_colon_is_not() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    let colon = KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE);
    assert!(editor.captures_key(colon), "Insert : must type a colon");
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    assert!(!editor.captures_key(colon), "Normal : must reach App as Commands");
    editor.current_mut().vim_state = Vim::new(Mode::Replace);
    assert!(editor.captures_key(colon), "Replace : must replace with a colon");
  }

  #[test]
  fn empty_editor_shows_run_hint() {
    let mut editor = Editor::new();
    let state = app_state_with_focus(Focus::Editor);
    let mut terminal = Terminal::new(TestBackend::new(50, 6)).unwrap();
    terminal.draw(|frame| editor.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("F5"), "empty editor should hint F5: {rendered}");
    assert!(rendered.contains("F9"), "empty editor should hint F9: {rendered}");
    assert!(rendered.contains("F8"), "empty editor should hint F8: {rendered}");
    assert!(!rendered.contains("F11"), "empty-editor hint must not grow F11: {rendered}");
    assert!(!rendered.contains("F2"), "empty editor hint should not include F2: {rendered}");
    assert!(!rendered.contains("F3"), "F3 must stay off the 50-column hint: {rendered}");
    assert!(!rendered.contains("F4"), "empty editor hint must not include F4: {rendered}");
    assert!(
      rendered.contains("F5 Run current · F9 Run buffer · F8 Format"),
      "empty-editor hint must stay F5/F9/F8 only: {rendered}"
    );
    assert!(
      !rendered.contains("Parameters"),
      "Parameters belongs in Help, not the empty-editor strip: {rendered}"
    );
    editor.current_mut().textarea.insert_str("select 1");
    terminal.draw(|frame| editor.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(!rendered.contains("Run current"), "hint should disappear after typing");
  }

  #[test]
  fn object_at_cursor_reads_the_identifier_under_the_caret() {
    let mut editor = Editor::new();
    editor.current_mut().textarea = TextArea::from(["select users from t"]);
    editor.current_mut().textarea.move_cursor(CursorMove::Jump(0, 9));
    let object = editor.object_at_cursor(Driver::Postgres).unwrap();
    assert_eq!(object.schema, None);
    assert_eq!(object.name, "users");
  }

  #[test]
  fn object_at_cursor_uses_a_visual_one_liner() {
    let mut editor = Editor::new();
    editor.current_mut().textarea = TextArea::from(["select public.users from t"]);
    editor.current_mut().textarea.move_cursor(CursorMove::Jump(0, 7));
    editor.current_mut().textarea.start_selection();
    editor.current_mut().textarea.move_cursor(CursorMove::Jump(0, 19));
    editor.current_mut().vim_state = Vim::new(Mode::Visual);
    let object = editor.object_at_cursor(Driver::Postgres).unwrap();
    assert_eq!(object.schema.as_deref(), Some("public"));
    assert_eq!(object.name, "users");
  }

  #[test]
  fn comments_are_dimmer_than_keywords() {
    let mut editor = Editor::new();
    editor.current_mut().textarea.insert_str("-- comment\nselect 1;");
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    let state = app_state_with_focus(Focus::Editor);
    let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
    terminal.draw(|frame| editor.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let buf = terminal.backend().buffer();
    let mut comment_fg = None;
    let mut keyword_fg = None;
    for y in 0..buf.area.height {
      let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
      if row.contains("comment") {
        comment_fg =
          (0..buf.area.width).find_map(|x| (buf[(x, y)].symbol() == "-").then_some(buf[(x, y)].fg));
      }
      if row.to_ascii_lowercase().contains("select") {
        keyword_fg = (0..buf.area.width)
          .find_map(|x| (buf[(x, y)].fg == Color::Magenta).then_some(buf[(x, y)].fg));
      }
    }
    let comment_fg = comment_fg.expect("comment dashes should render");
    let keyword_fg = keyword_fg.expect("select keyword should stay magenta");
    assert_ne!(comment_fg, keyword_fg);
    assert_eq!(comment_fg, Color::DarkGray);
  }

  #[test]
  fn accepting_completion_preserves_unicode_and_surrounding_quotes() {
    let state = app_state_with_focus(Focus::Editor);
    for (query, label, insert_text, expected) in [
      ("select café", "café_total", "café_total", "select café_total"),
      ("select \"full na", "full name", "\"full name\"", "select \"full name\""),
      ("select '\"', na", "name", "name", "select '\"', name"),
    ] {
      let mut editor = Editor::new();
      editor.current_mut().vim_state = Vim::new(Mode::Insert);
      editor.current_mut().textarea.insert_str(query);
      let mut completion_response = response(&[]);
      completion_response.candidates.push(
        CompletionCandidate::new(label, CompletionKind::Column, CompletionSource::Database)
          .with_insert_text(insert_text),
      );
      editor.apply_completion_response(completion_response);
      editor
        .handle_events(
          Some(Event::Key(KeyEvent::new(KeyCode::Tab, crossterm::event::KeyModifiers::NONE))),
          Vec::new(),
          &state,
        )
        .unwrap();
      assert_eq!(editor.current_mut().textarea.lines(), &[expected], "{query}");
    }
  }

  #[test]
  fn external_editor_request_forwards_current_query() {
    let mut editor = Editor::new();
    editor.current_mut().textarea =
      TextArea::from(["select 1;".to_string(), "select 2;".to_string()]);
    let (action_tx, mut action_rx) = mpsc::unbounded_channel();
    editor.register_action_handler(action_tx).unwrap();

    editor.update(Action::RequestExternalEditor, &app_state_with_focus(Focus::Editor)).unwrap();

    assert_eq!(
      action_rx.try_recv().unwrap(),
      Action::EditQueryExternally(vec!["select 1;".into(), "select 2;".into()])
    );
  }

  #[test]
  fn completion_escape_dismisses_without_leaving_insert_mode() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.apply_completion_response(response(&["SELECT"]));

    editor
      .transition_vim_state(
        Input { key: Key::Esc, ctrl: false, alt: false, shift: false },
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();

    assert_eq!(editor.current_mut().vim_state.mode, Mode::Insert);
    assert!(!editor.completion.is_visible());
  }

  #[test]
  fn editing_keeps_existing_completion_visible() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.apply_completion_response(response(&["SELECT"]));

    editor
      .handle_events(
        Some(Event::Key(KeyEvent::new(KeyCode::Char('x'), crossterm::event::KeyModifiers::NONE))),
        Vec::new(),
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();

    assert!(editor.completion.is_visible());
    assert_eq!(editor.current_mut().textarea.lines(), &["x"]);
  }

  #[test]
  fn cursor_movement_dismisses_existing_completion() {
    let mut editor = Editor::new();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.current_mut().textarea.insert_str("sel");
    editor.apply_completion_response(response(&["SELECT"]));

    editor
      .handle_events(
        Some(Event::Key(KeyEvent::new(KeyCode::Left, crossterm::event::KeyModifiers::NONE))),
        Vec::new(),
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();

    assert_eq!(editor.current_mut().textarea.cursor(), (0, 2));
    assert_eq!(editor.current_mut().textarea.lines(), &["sel"]);
    assert!(!editor.completion.is_visible());
  }

  fn format_and_apply(
    editor: &mut Editor<'_>,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<Action>,
    formatted: Vec<String>,
  ) -> u64 {
    let state = app_state_with_focus(Focus::Editor);
    editor.update(Action::FormatQuery, &state).unwrap();
    let Action::RequestFormatQuery { generation, .. } = rx.try_recv().unwrap() else {
      panic!("expected RequestFormatQuery");
    };
    editor.update(Action::ApplyFormattedQuery { lines: formatted, generation }, &state).unwrap();
    generation
  }

  #[test]
  fn select_all_insert_str_is_two_undo_steps() {
    // ratatui-textarea 0.9.2: insert_str over a selection pushes Delete then Insert.
    // One textarea.undo() (Normal `u` or Insert emacs Ctrl+u) does not restore the original.
    let mut textarea = TextArea::from(["select 1"]);
    let original = textarea.lines().to_vec();
    textarea.select_all();
    textarea.insert_str("SELECT\n  1");
    textarea.undo();
    assert_ne!(textarea.lines(), original);
  }

  #[test]
  fn empty_or_whitespace_buffer_does_not_request_format() {
    let state = app_state_with_focus(Focus::Editor);
    for lines in [vec![""], vec!["  "]] {
      let mut editor = Editor::new();
      let (tx, mut rx) = mpsc::unbounded_channel();
      editor.register_action_handler(tx).unwrap();
      editor.current_mut().textarea = TextArea::from(lines);
      editor.update(Action::FormatQuery, &state).unwrap();
      assert!(rx.try_recv().is_err());
    }
  }

  #[test]
  fn grouped_undo_restores_pre_format_text_in_one_u() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select a,b from t"]);
    let original = editor.current_mut().textarea.lines().to_vec();
    format_and_apply(&mut editor, &mut rx, vec!["SELECT".into(), "  a,".into(), "  b".into()]);
    assert_ne!(editor.current_mut().textarea.lines(), original);

    editor.transition_vim_state(char_input('u'), &app_state_with_focus(Focus::Editor)).unwrap();
    assert_eq!(editor.current_mut().textarea.lines(), original);
    assert!(editor.current_mut().vim_state.has_action_handler());
    assert_eq!(editor.cursor_style, Mode::Normal.cursor_style());
  }

  #[test]
  fn grouped_redo_restores_formatted_text() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select a from t"]);
    let formatted = vec!["SELECT".to_string(), "  a".to_string()];
    format_and_apply(&mut editor, &mut rx, formatted.clone());
    editor.transition_vim_state(char_input('u'), &app_state_with_focus(Focus::Editor)).unwrap();
    editor
      .transition_vim_state(
        Input { key: Key::Char('r'), ctrl: true, alt: false, shift: false },
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();
    assert_eq!(editor.current_mut().textarea.lines(), formatted);
    assert!(editor.current_mut().vim_state.has_action_handler());
  }

  #[test]
  fn typing_after_format_clears_the_undo_group() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select 1"]);
    format_and_apply(&mut editor, &mut rx, vec!["SELECT".into(), "  1".into()]);
    let formatted = editor.current_mut().textarea.lines().to_vec();
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor
      .handle_events(
        Some(Event::Key(KeyEvent::new(KeyCode::Char('x'), crossterm::event::KeyModifiers::NONE))),
        Vec::new(),
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor.transition_vim_state(char_input('u'), &app_state_with_focus(Focus::Editor)).unwrap();
    assert_eq!(editor.current_mut().textarea.lines(), formatted);
  }

  #[test]
  fn insert_ctrl_u_restores_original_and_plain_u_types() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select 1"]);
    let original = editor.current_mut().textarea.lines().to_vec();
    format_and_apply(&mut editor, &mut rx, vec!["SELECT".into(), "  1".into()]);
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor
      .transition_vim_state(
        Input { key: Key::Char('u'), ctrl: true, alt: false, shift: false },
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();
    assert_eq!(editor.current_mut().textarea.lines(), original);
    assert_eq!(editor.current_mut().vim_state.mode, Mode::Normal);

    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.current_mut().textarea = TextArea::from(["sel"]);
    editor.current_mut().textarea.move_cursor(CursorMove::End);
    editor.transition_vim_state(char_input('u'), &app_state_with_focus(Focus::Editor)).unwrap();
    assert_eq!(editor.current_mut().textarea.lines(), &["selu"]);
  }

  #[test]
  fn query_to_editor_clears_pending_format() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select 1"]);
    let state = app_state_with_focus(Focus::Editor);
    editor.update(Action::FormatQuery, &state).unwrap();
    let Action::RequestFormatQuery { generation, .. } = rx.try_recv().unwrap() else {
      panic!("expected RequestFormatQuery");
    };
    editor.update(Action::QueryToEditor(vec!["select 2".into()]), &state).unwrap();
    editor
      .update(
        Action::ApplyFormattedQuery { lines: vec!["SELECT".into(), "  1".into()], generation },
        &state,
      )
      .unwrap();
    assert_eq!(editor.current_mut().textarea.lines(), &["select 2"]);
    assert!(rx.try_recv().is_err());
  }

  #[test]
  fn snapshot_mismatch_sends_format_failed_and_keeps_buffer() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select 1"]);
    let state = app_state_with_focus(Focus::Editor);
    editor.update(Action::FormatQuery, &state).unwrap();
    let Action::RequestFormatQuery { generation, .. } = rx.try_recv().unwrap() else {
      panic!("expected RequestFormatQuery");
    };
    editor.current_mut().textarea = TextArea::from(["select 2"]);
    editor
      .update(
        Action::ApplyFormattedQuery { lines: vec!["SELECT".into(), "  1".into()], generation },
        &state,
      )
      .unwrap();
    assert_eq!(editor.current_mut().textarea.lines(), &["select 2"]);
    assert_eq!(
      rx.try_recv().unwrap(),
      Action::FormatQueryFailed { message: "query changed while formatting".into(), generation }
    );
  }

  #[test]
  fn visual_apply_resets_to_normal() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select 1"]);
    editor.current_mut().vim_state = Vim::new(Mode::Visual);
    format_and_apply(&mut editor, &mut rx, vec!["SELECT".into(), "  1".into()]);
    assert_eq!(editor.current_mut().vim_state.mode, Mode::Normal);
    assert_eq!(editor.cursor_style, Mode::Normal.cursor_style());
  }

  #[test]
  fn format_request_uses_query_lines() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().textarea = TextArea::from(["select 1", ""]);
    editor.update(Action::FormatQuery, &app_state_with_focus(Focus::Editor)).unwrap();
    let Action::RequestFormatQuery { lines, .. } = rx.try_recv().unwrap() else {
      panic!("expected RequestFormatQuery");
    };
    assert_eq!(lines, formatter::query_lines("select 1\n"));
  }

  fn mouse_up(column: u16, row: u16) -> MouseEvent {
    MouseEvent {
      kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
      column,
      row,
      modifiers: crossterm::event::KeyModifiers::NONE,
    }
  }

  #[test]
  fn starts_with_one_scratch_console() {
    let editor = Editor::new();
    assert_eq!(editor.consoles.len(), 1);
    assert_eq!(editor.selected, 0);
    assert_eq!(editor.current().name, "Scratch 1");
  }

  #[test]
  fn new_console_increments_count_and_selects_it() {
    let mut editor = Editor::new();
    editor.current_mut().textarea.insert_str("select 1");
    editor.update(Action::NewConsole, &app_state_with_focus(Focus::Editor)).unwrap();
    assert_eq!(editor.consoles.len(), 2);
    assert_eq!(editor.selected, 1);
    assert_eq!(editor.current().name, "Scratch 2");
    assert_eq!(editor.current().textarea.lines(), &[""]);
    assert_eq!(editor.current().vim_state.mode, Mode::Normal);
    assert_eq!(editor.consoles[0].textarea.lines(), &["select 1"]);
  }

  #[test]
  fn switch_restores_text_cursor_and_vim_mode() {
    let mut editor = Editor::new();
    let state = app_state_with_focus(Focus::Editor);
    editor.current_mut().textarea.insert_str("select users");
    editor.current_mut().textarea.move_cursor(CursorMove::End);
    editor.current_mut().vim_state = Vim::new(Mode::Insert);
    editor.cursor_style = Mode::Insert.cursor_style();
    editor.update(Action::NewConsole, &state).unwrap();
    editor.current_mut().textarea.insert_str("select orders");
    editor.update(Action::SelectConsole(0), &state).unwrap();
    assert_eq!(editor.selected, 0);
    assert_eq!(editor.current().textarea.lines(), &["select users"]);
    assert_eq!(editor.current().textarea.cursor(), (0, 12));
    assert_eq!(editor.current().vim_state.mode, Mode::Insert);
    assert_eq!(editor.cursor_style, Mode::Insert.cursor_style());
    editor.update(Action::SelectConsole(1), &state).unwrap();
    assert_eq!(editor.current().textarea.lines(), &["select orders"]);
    assert_eq!(editor.current().vim_state.mode, Mode::Normal);
  }

  #[test]
  fn close_last_console_is_a_noop() {
    let mut editor = Editor::new();
    editor.current_mut().textarea.insert_str("keep me");
    editor.update(Action::CloseConsole(0), &app_state_with_focus(Focus::Editor)).unwrap();
    assert_eq!(editor.consoles.len(), 1);
    assert_eq!(editor.current().textarea.lines(), &["keep me"]);
  }

  #[test]
  fn close_current_selects_right_neighbor_else_left() {
    let mut editor = Editor::new();
    let state = app_state_with_focus(Focus::Editor);
    editor.update(Action::NewConsole, &state).unwrap();
    editor.update(Action::NewConsole, &state).unwrap();
    assert_eq!(
      editor.consoles.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
      ["Scratch 1", "Scratch 2", "Scratch 3"]
    );
    editor.update(Action::SelectConsole(1), &state).unwrap();
    editor.update(Action::CloseConsole(1), &state).unwrap();
    assert_eq!(editor.selected, 1);
    assert_eq!(editor.current().name, "Scratch 3");
    editor.update(Action::CloseConsole(1), &state).unwrap();
    assert_eq!(editor.selected, 0);
    assert_eq!(editor.current().name, "Scratch 1");
    assert_eq!(editor.consoles.len(), 1);
  }

  #[test]
  fn query_to_editor_does_not_create_a_console() {
    let mut editor = Editor::new();
    editor
      .update(Action::QueryToEditor(vec!["select 1".into()]), &app_state_with_focus(Focus::Editor))
      .unwrap();
    assert_eq!(editor.consoles.len(), 1);
    assert_eq!(editor.current().textarea.lines(), &["select 1"]);
  }

  #[test]
  fn tab_non_insert_still_cycles_focus() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.current_mut().vim_state = Vim::new(Mode::Normal);
    editor
      .transition_vim_state(
        Input { key: Key::Tab, ctrl: false, alt: false, shift: false },
        &app_state_with_focus(Focus::Editor),
      )
      .unwrap();
    assert_eq!(rx.try_recv().unwrap(), Action::CycleFocusForwards);
  }

  #[test]
  fn f2_opens_console_chooser_with_current_names() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    editor.update(Action::NewConsole, &app_state_with_focus(Focus::Editor)).unwrap();
    editor.update(Action::ShowConsoleChooser, &app_state_with_focus(Focus::Editor)).unwrap();
    let Action::OpenConsoleChooser { names, selected } = rx.try_recv().unwrap() else {
      panic!("expected OpenConsoleChooser");
    };
    assert_eq!(names, vec!["Scratch 1".to_string(), "Scratch 2".to_string()]);
    assert_eq!(selected, 1);
  }

  #[test]
  fn console_strip_is_hidden_for_one_console_and_shown_for_two() {
    let mut editor = Editor::new();
    let state = app_state_with_focus(Focus::Editor);
    let mut terminal = Terminal::new(TestBackend::new(50, 8)).unwrap();
    terminal.draw(|frame| editor.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(!rendered.contains("Scratch 1"), "single console hides the strip: {rendered}");
    assert!(editor.tab_strip.is_none());

    editor.update(Action::NewConsole, &state).unwrap();
    terminal.draw(|frame| editor.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("Scratch 1"), "strip should show Scratch 1: {rendered}");
    assert!(rendered.contains("Scratch 2"), "strip should show Scratch 2: {rendered}");
    assert!(editor.tab_strip.is_some());
  }

  #[test]
  fn clicking_console_strip_selects_that_console() {
    let mut editor = Editor::new();
    let state = app_state_with_focus(Focus::Editor);
    editor.update(Action::NewConsole, &state).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(50, 8)).unwrap();
    terminal.draw(|frame| editor.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let strip = editor.tab_strip.expect("strip visible with two consoles");
    let buf = terminal.backend().buffer();
    let mut column = strip.x;
    for x in strip.x..strip.right() {
      if buf[(x, strip.y)].symbol() == "1" {
        column = x;
        break;
      }
    }
    editor.handle_mouse_events(mouse_up(column, strip.y), &state).unwrap();
    assert_eq!(editor.selected, 0);
    assert_eq!(editor.current().name, "Scratch 1");
  }

  #[test]
  fn clicking_console_strip_does_not_clear_the_other_console_format_undo() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    let state = app_state_with_focus(Focus::Editor);
    editor.update(Action::NewConsole, &state).unwrap();
    editor.current_mut().textarea = TextArea::from(["select a,b from t"]);
    let original = editor.current().textarea.lines().to_vec();
    format_and_apply(&mut editor, &mut rx, vec!["SELECT".into(), "  a,".into(), "  b".into()]);
    assert_ne!(editor.current().textarea.lines(), original);

    let mut terminal = Terminal::new(TestBackend::new(50, 8)).unwrap();
    terminal.draw(|frame| editor.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let strip = editor.tab_strip.expect("strip visible with two consoles");
    let buf = terminal.backend().buffer();
    let mut column = strip.x;
    for x in strip.x..strip.right() {
      if buf[(x, strip.y)].symbol() == "1" {
        column = x;
        break;
      }
    }
    editor
      .handle_events(Some(Event::Mouse(mouse_up(column, strip.y))), Vec::new(), &state)
      .unwrap();
    assert_eq!(editor.selected, 0);

    editor.update(Action::SelectConsole(1), &state).unwrap();
    editor.transition_vim_state(char_input('u'), &state).unwrap();
    assert_eq!(editor.current().textarea.lines(), original);
  }

  #[test]
  fn next_scratch_name_fills_the_lowest_free_number() {
    let mut editor = Editor::new();
    let state = app_state_with_focus(Focus::Editor);
    editor.update(Action::NewConsole, &state).unwrap();
    editor.update(Action::CloseConsole(0), &state).unwrap();
    editor.update(Action::NewConsole, &state).unwrap();
    let names: Vec<_> = editor.consoles.iter().map(|console| console.name.as_str()).collect();
    assert_eq!(names, vec!["Scratch 2", "Scratch 1"]);
  }

  #[test]
  fn rename_rejects_a_duplicate_name() {
    let mut editor = Editor::new();
    let state = app_state_with_focus(Focus::Editor);
    editor.update(Action::NewConsole, &state).unwrap();
    editor.update(Action::RenameConsole { index: 0, name: "users".into() }, &state).unwrap();
    editor.update(Action::RenameConsole { index: 1, name: "users".into() }, &state).unwrap();
    assert_eq!(editor.consoles[0].name, "users");
    assert_eq!(editor.consoles[1].name, "Scratch 2");
    editor.update(Action::RenameConsole { index: 1, name: "orders".into() }, &state).unwrap();
    assert_eq!(editor.consoles[1].name, "orders");
  }

  #[test]
  fn rename_keeps_default_scratch_name_on_unchanged_enter() {
    let mut editor = Editor::new();
    let state = app_state_with_focus(Focus::Editor);
    editor.update(Action::NewConsole, &state).unwrap();
    editor.update(Action::RenameConsole { index: 1, name: "Scratch 2".into() }, &state).unwrap();
    assert_eq!(editor.consoles[1].name, "Scratch 2");
  }

  #[test]
  fn consoles_keep_independent_last_run_sql() {
    let mut editor = Editor::new();
    let state = app_state_with_focus(Focus::Editor);
    editor.update(Action::RecordConsoleLastRun("select 1 from users".into()), &state).unwrap();
    editor.update(Action::NewConsole, &state).unwrap();
    editor.update(Action::RecordConsoleLastRun("select 2 from orders".into()), &state).unwrap();
    assert_eq!(editor.consoles[0].last_submitted_sql, "select 1 from users");
    assert_eq!(editor.consoles[1].last_submitted_sql, "select 2 from orders");
    editor.update(Action::SelectConsole(0), &state).unwrap();
    assert_eq!(editor.current().last_submitted_sql, "select 1 from users");
  }

  #[test]
  fn new_at_the_cap_does_not_drop_scratch_1() {
    let mut editor = Editor::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    editor.register_action_handler(tx).unwrap();
    let state = app_state_with_focus(Focus::Editor);
    for _ in 0..12 {
      editor.update(Action::NewConsole, &state).unwrap();
    }
    assert_eq!(editor.consoles.len(), MAX_CONSOLES);
    assert_eq!(editor.consoles[0].name, "Scratch 1");
    assert_eq!(editor.consoles[9].name, "Scratch 10");
    assert_eq!(editor.selected, 9);
    assert_eq!(rx.try_recv().unwrap(), Action::ConsoleCapReached);
  }

  #[test]
  fn query_to_editor_overwrites_current_console_only() {
    let mut editor = Editor::new();
    let state = app_state_with_focus(Focus::Editor);
    editor.current_mut().textarea.insert_str("select users");
    editor.update(Action::NewConsole, &state).unwrap();
    editor.update(Action::QueryToEditor(vec!["select orders".into()]), &state).unwrap();
    assert_eq!(editor.consoles.len(), 2);
    assert_eq!(editor.selected, 1);
    assert_eq!(editor.current().textarea.lines(), &["select orders"]);
    assert_eq!(editor.consoles[0].textarea.lines(), &["select users"]);
  }
}
