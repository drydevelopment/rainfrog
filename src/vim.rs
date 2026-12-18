// vim emulation for tui_textarea. based on:
// https://github.com/rhysd/tui-textarea/blob/main/examples/vim.rs
use std::fmt;

#[cfg(feature = "arboard")]
use arboard::Clipboard;
use color_eyre::eyre::Result;
use ratatui::{
  style::{Color, Modifier, Style},
  text::Line,
  widgets::{Block, Borders},
};
use ratatui_textarea::{CursorMove, DataCursor, Input, Key, Scrolling, TextArea};
use tokio::sync::mpsc::UnboundedSender;

use crate::action::Action;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
  #[default]
  Normal,
  Insert,
  Visual,
  VisualLine,
  Replace,
  Operator(char),
}

pub enum SelectionDirection {
  Forward,
  Backward,
  Neutral,
}

fn get_selection_direction(
  range: ((usize, usize), (usize, usize)),
  cursor: DataCursor,
) -> SelectionDirection {
  let (start, end) = range;
  if cursor == start && cursor == end {
    SelectionDirection::Neutral
  } else if cursor == end {
    SelectionDirection::Forward
  } else {
    SelectionDirection::Backward
  }
}

fn select_visual_line(textarea: &mut TextArea<'_>, anchor_row: usize) {
  let last_row = textarea.lines().len().saturating_sub(1);
  let current_row = textarea.cursor().0.min(last_row);
  let anchor_row = anchor_row.min(last_row);
  let start_row = anchor_row.min(current_row);
  let end_row = anchor_row.max(current_row);
  textarea.cancel_selection();
  textarea.move_cursor(CursorMove::Jump(start_row as u16, 0));
  textarea.start_selection();
  textarea.move_cursor(CursorMove::Jump(end_row as u16, u16::MAX));
}

fn extend_selection_to_include_newline(textarea: &mut TextArea<'_>) {
  let Some((_, end)) = textarea.selection_range() else {
    return;
  };
  let last_row = textarea.lines().len().saturating_sub(1);
  if end.0 < last_row && (textarea.cursor() == end || textarea.cursor().0 == end.0) {
    textarea.move_cursor(CursorMove::Forward);
  }
}

fn ensure_trailing_newline(textarea: &mut TextArea<'_>) {
  let yanked = textarea.yank_text();
  if !yanked.ends_with('\n') {
    textarea.set_yank_text(format!("{yanked}\n"));
  }
}

fn include_last_char_if_forward_selection(textarea: &mut TextArea<'_>) {
  if let Some(selection_range) = textarea.selection_range() {
    let selection_direction = get_selection_direction(selection_range, textarea.cursor());
    match selection_direction {
      SelectionDirection::Backward => {},
      _ => {
        textarea.move_cursor(CursorMove::Forward); // Vim's forward text selection is inclusive
      },
    }
  }
}

const COUNT_CAP: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Put {
  After,
  Before,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextObject {
  Inner,
  Around,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharKind {
  Space,
  Punct,
  Other,
}

impl CharKind {
  fn of(c: char) -> Self {
    if c.is_whitespace() {
      Self::Space
    } else if c == '_' {
      Self::Other
    } else if c.is_ascii_punctuation() {
      Self::Punct
    } else {
      Self::Other
    }
  }
}

fn line_char_len(textarea: &TextArea<'_>, row: usize) -> usize {
  textarea.lines().get(row).map(|line| line.chars().count()).unwrap_or(0)
}

fn is_before_line_end(textarea: &TextArea<'_>) -> bool {
  let cursor = textarea.cursor();
  cursor.1 < line_char_len(textarea, cursor.0).saturating_sub(1)
}

fn jump_cursor(textarea: &mut TextArea<'_>, row: usize, col: usize) {
  textarea.move_cursor(CursorMove::Jump(row as u16, col.min(u16::MAX as usize) as u16));
}

fn move_n(textarea: &mut TextArea<'_>, mv: CursorMove, n: usize) {
  for _ in 0..n {
    textarea.move_cursor(mv);
  }
}

fn jump_to_line(textarea: &mut TextArea<'_>, line_1based: usize) {
  let last = textarea.lines().len();
  if last == 0 {
    return;
  }
  let row = line_1based.clamp(1, last) - 1;
  let col = textarea.cursor().1;
  jump_cursor(textarea, row, col);
}

fn move_to_first_non_blank(textarea: &mut TextArea<'_>) {
  let row = textarea.cursor().0;
  let col = textarea
    .lines()
    .get(row)
    .and_then(|line| line.chars().position(|c| !c.is_whitespace()))
    .unwrap_or(0);
  jump_cursor(textarea, row, col);
}

fn select_n_lines(textarea: &mut TextArea<'_>, n: usize) {
  textarea.cancel_selection();
  textarea.move_cursor(CursorMove::Head);
  textarea.start_selection();
  for _ in 0..n {
    let cursor = textarea.cursor();
    textarea.move_cursor(CursorMove::Down);
    if cursor == textarea.cursor() {
      textarea.move_cursor(CursorMove::End);
      break;
    }
  }
}

fn expand_kind(chars: &[char], col: usize) -> (usize, usize) {
  let kind = CharKind::of(chars[col]);
  let mut start = col;
  while start > 0 && CharKind::of(chars[start - 1]) == kind {
    start -= 1;
  }
  let mut end = col + 1;
  while end < chars.len() && CharKind::of(chars[end]) == kind {
    end += 1;
  }
  (start, end)
}

fn around_range(chars: &[char], col: usize) -> (usize, usize) {
  let kind = CharKind::of(chars[col]);
  let (mut start, mut end) = expand_kind(chars, col);
  if kind != CharKind::Space {
    let mut ws_end = end;
    while ws_end < chars.len() && CharKind::of(chars[ws_end]) == CharKind::Space {
      ws_end += 1;
    }
    if ws_end > end {
      end = ws_end;
    } else {
      while start > 0 && CharKind::of(chars[start - 1]) == CharKind::Space {
        start -= 1;
      }
    }
  } else if end < chars.len() {
    let (_, word_end) = expand_kind(chars, end);
    end = word_end;
  } else if start > 0 {
    let (word_start, _) = expand_kind(chars, start - 1);
    start = word_start;
  }
  (start, end)
}

fn select_word_object(textarea: &mut TextArea<'_>, object: TextObject, n: usize) {
  textarea.cancel_selection();
  let cursor = textarea.cursor();
  let row = cursor.0;
  let col = cursor.1;
  let chars: Vec<char> =
    textarea.lines().get(row).map(|line| line.chars().collect()).unwrap_or_default();
  if chars.is_empty() {
    return;
  }
  let col = col.min(chars.len() - 1);
  let (start, mut end) = match object {
    TextObject::Inner => expand_kind(&chars, col),
    TextObject::Around => around_range(&chars, col),
  };
  for _ in 1..n.max(1) {
    if end >= chars.len() {
      break;
    }
    let (_, next_end) = match object {
      TextObject::Inner => expand_kind(&chars, end),
      TextObject::Around => around_range(&chars, end),
    };
    end = next_end;
  }
  jump_cursor(textarea, row, start);
  textarea.start_selection();
  if end >= chars.len() {
    textarea.move_cursor(CursorMove::End);
  } else {
    jump_cursor(textarea, row, end);
  }
}

fn delete_char_under_cursor(textarea: &mut TextArea<'_>) {
  let cursor = textarea.cursor();
  let len = line_char_len(textarea, cursor.0);
  if len == 0 {
    return;
  }
  textarea.cancel_selection();
  if cursor.1 >= len {
    textarea.move_cursor(CursorMove::Back);
  }
  let cursor = textarea.cursor();
  let row = cursor.0;
  let col = cursor.1;
  let len = line_char_len(textarea, row);
  textarea.start_selection();
  if col + 1 < len {
    textarea.move_cursor(CursorMove::Forward);
  } else {
    textarea.move_cursor(CursorMove::End);
  }
  textarea.cut();
}

fn refresh_yank_from_clipboard(textarea: &mut TextArea<'_>) {
  #[cfg(feature = "arboard")]
  {
    Clipboard::new().map_or_else(
      |e| log::error!("{e:?}"),
      |mut clipboard| {
        clipboard
          .get_text()
          .map_or_else(|e| log::error!("{e:?}"), |text| textarea.set_yank_text(text))
      },
    );
  }
}

fn paste_from_register(textarea: &mut TextArea<'_>, put: Put) {
  let yanked = textarea.yank_text();
  if yanked.ends_with('\n') {
    textarea.cancel_selection();
    match put {
      Put::After => {
        textarea.move_cursor(CursorMove::End);
        textarea.insert_newline();
      },
      Put::Before => {
        textarea.move_cursor(CursorMove::Head);
        textarea.insert_newline();
        textarea.move_cursor(CursorMove::Up);
      },
    }
    let paste_row = textarea.cursor().0;
    let text = yanked.strip_suffix('\n').unwrap_or(yanked.as_str());
    if !text.is_empty() {
      textarea.insert_str(text);
    }
    jump_cursor(textarea, paste_row, 0);
  } else {
    match put {
      Put::After => {
        if is_before_line_end(textarea) {
          textarea.move_cursor(CursorMove::Forward);
        } else {
          textarea.move_cursor(CursorMove::End);
        }
        textarea.paste();
      },
      Put::Before => {
        textarea.paste();
      },
    }
  }
}

impl Mode {
  pub fn is_visual(self) -> bool {
    matches!(self, Self::Visual | Self::VisualLine)
  }

  pub fn block<'a>(&self) -> Block<'a> {
    let help = match self {
      Self::Normal => "type i to enter insert mode, v to enter visual mode",
      Self::Insert => "type Esc to back to normal mode",
      Self::Visual | Self::VisualLine => {
        "type y to yank, type d to delete, type Esc to back to normal mode"
      },
      Self::Replace => "type character to replace underlined",
      Self::Operator(_) => "move cursor to apply operator",
    };
    let title = format!(" {self} MODE ({help}) ");
    Block::default().borders(Borders::ALL).title_bottom(Line::from(title).right_aligned())
  }

  pub fn cursor_style(&self) -> Style {
    match self {
      Self::Normal => Style::default().fg(Color::Reset).add_modifier(Modifier::REVERSED),
      Self::Insert => Style::default()
        .fg(Color::LightBlue)
        .add_modifier(Modifier::SLOW_BLINK | Modifier::REVERSED),
      Self::Visual | Self::VisualLine => {
        Style::default().fg(Color::LightYellow).add_modifier(Modifier::REVERSED)
      },
      Self::Replace => Style::default()
        .fg(Color::LightMagenta)
        .add_modifier(Modifier::UNDERLINED | Modifier::REVERSED),
      Self::Operator(_) => Style::default().fg(Color::LightGreen).add_modifier(Modifier::REVERSED),
    }
  }
}

impl fmt::Display for Mode {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> Result<(), fmt::Error> {
    match self {
      Self::Normal => write!(f, "NORMAL"),
      Self::Insert => write!(f, "INSERT"),
      Self::Visual => write!(f, "VISUAL"),
      Self::VisualLine => write!(f, "VISUAL LINE"),
      Self::Replace => write!(f, "REPLACE"),
      Self::Operator(c) => write!(f, "OPERATOR({c})"),
    }
  }
}

// How the Vim emulation state transitions
pub enum Transition {
  Nop,
  Mode(Mode),
  Pending(Input),
}

// State of Vim emulation
#[derive(Default, Clone)]
pub struct Vim {
  pub mode: Mode,
  pub pending: Input, // Pending input to handle a sequence with two keys like gg
  command_tx: Option<UnboundedSender<Action>>,
  visual_line_anchor: usize,
  count: usize,
}

impl Vim {
  pub fn new(mode: Mode) -> Self {
    Self { mode, pending: Input::default(), command_tx: None, visual_line_anchor: 0, count: 0 }
  }

  pub fn with_pending(self, pending: Input) -> Self {
    Self { pending, ..self }
  }

  fn change_mode(&mut self, mode: Mode) -> Transition {
    if !matches!(mode, Mode::Operator(_)) {
      self.count = 0;
    }
    self.mode = mode;
    self.pending = Input::default();
    Transition::Mode(mode)
  }

  fn push_digit(&mut self, d: char) {
    let digit = (d as u8 - b'0') as usize;
    self.count = self.count.saturating_mul(10).saturating_add(digit).min(COUNT_CAP);
  }

  fn take_count(&mut self) -> usize {
    let n = self.count.max(1);
    self.count = 0;
    n
  }

  fn take_optional_count(&mut self) -> Option<usize> {
    let n = self.count;
    self.count = 0;
    (n > 0).then_some(n)
  }

  fn finish_operator(&mut self, textarea: &mut TextArea<'_>, linewise_op: bool) -> Transition {
    match self.mode {
      Mode::Operator('y') => {
        textarea.copy();
        if linewise_op {
          ensure_trailing_newline(textarea);
        }
        self.send_copy_action_with_text(textarea.yank_text());
        self.change_mode(Mode::Normal)
      },
      Mode::Operator('d') => {
        textarea.cut();
        if linewise_op {
          ensure_trailing_newline(textarea);
        }
        self.change_mode(Mode::Normal)
      },
      Mode::Operator('c') => {
        textarea.cut();
        if linewise_op {
          ensure_trailing_newline(textarea);
        }
        self.send_copy_action_with_text(textarea.yank_text());
        self.change_mode(Mode::Insert)
      },
      _ => Transition::Nop,
    }
  }

  pub fn register_action_handler(&mut self, tx: Option<UnboundedSender<Action>>) -> Result<()> {
    self.command_tx = tx;
    Ok(())
  }

  #[cfg(test)]
  pub(crate) fn has_action_handler(&self) -> bool {
    self.command_tx.is_some()
  }

  pub fn transition(&mut self, input: Input, textarea: &mut TextArea<'_>) -> Transition {
    if input.key == Key::Null {
      return Transition::Nop;
    }

    match self.mode {
      Mode::Normal | Mode::Visual | Mode::VisualLine | Mode::Operator(_) => {
        match input {
          Input { key: Key::Char(d @ '1'..='9'), ctrl: false, alt: false, .. } => {
            self.push_digit(d);
            return Transition::Nop;
          },
          Input { key: Key::Char('0'), ctrl: false, alt: false, .. } if self.count > 0 => {
            self.push_digit('0');
            return Transition::Nop;
          },
          _ => {},
        }

        if matches!(self.mode, Mode::Operator(_))
          && matches!(self.pending, Input { key: Key::Char('i' | 'a'), ctrl: false, .. })
        {
          return match input {
            Input { key: Key::Char('w'), ctrl: false, .. } => {
              let object = if matches!(self.pending, Input { key: Key::Char('i'), .. }) {
                TextObject::Inner
              } else {
                TextObject::Around
              };
              let n = self.take_count();
              select_word_object(textarea, object, n);
              self.pending = Input::default();
              self.finish_operator(textarea, false)
            },
            _ => {
              textarea.cancel_selection();
              self.change_mode(Mode::Normal)
            },
          };
        }

        let mut linewise_op = false;
        match input {
          Input { key: Key::Char('h'), .. } | Input { key: Key::Left, .. } => {
            move_n(textarea, CursorMove::Back, self.take_count())
          },
          Input { key: Key::Char('j'), .. } | Input { key: Key::Down, .. } => {
            move_n(textarea, CursorMove::Down, self.take_count())
          },
          Input { key: Key::Char('k'), .. } | Input { key: Key::Up, .. } => {
            move_n(textarea, CursorMove::Up, self.take_count())
          },
          Input { key: Key::Char('l'), .. } | Input { key: Key::Right, .. } => {
            move_n(textarea, CursorMove::Forward, self.take_count())
          },
          Input { key: Key::Char('w'), .. } => {
            move_n(textarea, CursorMove::WordForward, self.take_count())
          },
          Input { key: Key::Char('e'), ctrl: false, .. }
            if matches!(self.mode, Mode::Operator(_)) =>
          {
            move_n(textarea, CursorMove::WordForward, self.take_count())
          },
          Input { key: Key::Char('e'), ctrl: false, .. } => {
            move_n(textarea, CursorMove::WordEnd, self.take_count())
          },
          Input { key: Key::Char('b'), ctrl: false, .. } => {
            move_n(textarea, CursorMove::WordBack, self.take_count())
          },
          Input { key: Key::Char('^'), .. } => {
            let _ = self.take_count();
            move_to_first_non_blank(textarea)
          },
          Input { key: Key::Char('0'), .. } => {
            let _ = self.take_count();
            textarea.move_cursor(CursorMove::Head)
          },
          Input { key: Key::Char('$'), .. } => {
            let _ = self.take_count();
            textarea.move_cursor(CursorMove::End)
          },
          Input { key: Key::Char('D'), .. } => {
            textarea.delete_line_by_end();
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('C'), .. } => {
            textarea.delete_line_by_end();
            textarea.cancel_selection();
            return self.change_mode(Mode::Insert);
          },
          Input { key: Key::Char('p'), .. } => {
            refresh_yank_from_clipboard(textarea);
            let n = self.take_count();
            for _ in 0..n {
              paste_from_register(textarea, Put::After);
            }
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('P'), .. } => {
            refresh_yank_from_clipboard(textarea);
            let n = self.take_count();
            for _ in 0..n {
              paste_from_register(textarea, Put::Before);
            }
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('u'), ctrl: false, .. } => {
            textarea.undo();
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('r'), ctrl: true, .. } => {
            textarea.redo();
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('r'), ctrl: false, .. } => {
            return self.change_mode(Mode::Replace);
          },
          Input { key: Key::Char('x'), .. } if self.mode.is_visual() => {
            if self.mode == Mode::VisualLine {
              extend_selection_to_include_newline(textarea);
            } else {
              if !textarea.is_selecting() {
                textarea.start_selection();
              }
              include_last_char_if_forward_selection(textarea);
            }
            textarea.cut();
            if self.mode == Mode::VisualLine {
              ensure_trailing_newline(textarea);
            }
            self.send_copy_action_with_text(textarea.yank_text());
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('x'), .. } => {
            let n = self.take_count();
            for _ in 0..n {
              delete_char_under_cursor(textarea);
            }
            self.send_copy_action_with_text(textarea.yank_text());
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('X'), .. } => {
            if self.mode.is_visual() {
              if self.mode == Mode::VisualLine {
                select_visual_line(textarea, self.visual_line_anchor);
                extend_selection_to_include_newline(textarea);
              } else {
                textarea.move_cursor(CursorMove::Head);
                textarea.start_selection();
                textarea.move_cursor(CursorMove::End);
              }
            } else {
              textarea.start_selection();
              textarea.move_cursor(CursorMove::Back);
            }
            textarea.cut();
            if self.mode == Mode::VisualLine {
              ensure_trailing_newline(textarea);
            }
            self.send_copy_action_with_text(textarea.yank_text());
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('s'), ctrl: false, .. } if self.mode == Mode::Normal => {
            let n = self.take_count();
            for _ in 0..n {
              delete_char_under_cursor(textarea);
            }
            self.send_copy_action_with_text(textarea.yank_text());
            return self.change_mode(Mode::Insert);
          },
          Input { key: Key::Char('Y'), ctrl: false, .. } if self.mode == Mode::Normal => {
            select_n_lines(textarea, self.take_count());
            textarea.copy();
            ensure_trailing_newline(textarea);
            self.send_copy_action_with_text(textarea.yank_text());
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('i'), ctrl: false, .. }
            if matches!(self.mode, Mode::Operator(_)) =>
          {
            self.pending = input.clone();
            return Transition::Pending(input);
          },
          Input { key: Key::Char('i'), .. } => {
            textarea.cancel_selection();
            return self.change_mode(Mode::Insert);
          },
          Input { key: Key::Char('a'), ctrl: false, .. }
            if matches!(self.mode, Mode::Operator(_)) =>
          {
            self.pending = input.clone();
            return Transition::Pending(input);
          },
          Input { key: Key::Char('a'), .. } => {
            textarea.cancel_selection();
            if is_before_line_end(textarea) {
              textarea.move_cursor(CursorMove::Forward);
            } else {
              textarea.move_cursor(CursorMove::End);
            }
            return self.change_mode(Mode::Insert);
          },
          Input { key: Key::Char('A'), .. } => {
            textarea.cancel_selection();
            textarea.move_cursor(CursorMove::End);
            return self.change_mode(Mode::Insert);
          },
          Input { key: Key::Char('o'), .. } => {
            textarea.move_cursor(CursorMove::End);
            textarea.insert_newline();
            return self.change_mode(Mode::Insert);
          },
          Input { key: Key::Char('O'), .. } => {
            textarea.move_cursor(CursorMove::Head);
            textarea.insert_newline();
            textarea.move_cursor(CursorMove::Up);
            return self.change_mode(Mode::Insert);
          },
          Input { key: Key::Char('I'), .. } => {
            textarea.cancel_selection();
            textarea.move_cursor(CursorMove::Head);
            return self.change_mode(Mode::Insert);
          },
          Input { key: Key::Char('e'), ctrl: true, .. } => textarea.scroll((1, 0)),
          Input { key: Key::Char('y'), ctrl: true, .. } => textarea.scroll((-1, 0)),
          Input { key: Key::Char('d'), ctrl: true, .. } => textarea.scroll(Scrolling::HalfPageDown),
          Input { key: Key::Char('u'), ctrl: true, .. } => textarea.scroll(Scrolling::HalfPageUp),
          Input { key: Key::Char('f'), ctrl: true, .. } | Input { key: Key::PageDown, .. } => {
            textarea.scroll(Scrolling::PageDown)
          },
          Input { key: Key::Char('b'), ctrl: true, .. } | Input { key: Key::PageUp, .. } => {
            textarea.scroll(Scrolling::PageUp)
          },
          Input { key: Key::Char('v'), ctrl: false, .. } if self.mode == Mode::Normal => {
            textarea.start_selection();
            return self.change_mode(Mode::Visual);
          },
          Input { key: Key::Char('v'), ctrl: false, .. } if self.mode == Mode::VisualLine => {
            return self.change_mode(Mode::Visual);
          },
          Input { key: Key::Char('V'), ctrl: false, .. }
            if self.mode == Mode::Normal || self.mode == Mode::Visual =>
          {
            self.visual_line_anchor = textarea.cursor().0;
            select_visual_line(textarea, self.visual_line_anchor);
            return self.change_mode(Mode::VisualLine);
          },
          Input { key: Key::Char('V'), ctrl: false, .. } if self.mode == Mode::VisualLine => {
            textarea.cancel_selection();
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Esc, .. }
          | Input { key: Key::Char('c'), ctrl: true, .. }
          | Input { key: Key::Char('v'), ctrl: false, .. }
            if self.mode.is_visual() =>
          {
            textarea.cancel_selection();
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('g'), ctrl: false, .. }
            if matches!(self.pending, Input { key: Key::Char('g'), ctrl: false, .. }) =>
          {
            match self.take_optional_count() {
              Some(n) => jump_to_line(textarea, n),
              None => textarea.move_cursor(CursorMove::Top),
            }
          },
          Input { key: Key::Char('G'), ctrl: false, .. } => match self.take_optional_count() {
            Some(n) => jump_to_line(textarea, n),
            None => textarea.move_cursor(CursorMove::Bottom),
          },
          Input { key: Key::Char(c), ctrl: false, .. } if self.mode == Mode::Operator(c) => {
            linewise_op = true;
            select_n_lines(textarea, self.take_count());
          },
          Input { key: Key::Char(op @ ('y' | 'd' | 'c')), ctrl: false, .. }
            if self.mode == Mode::Normal =>
          {
            textarea.start_selection();
            return self.change_mode(Mode::Operator(op));
          },
          Input { key: Key::Char('y'), ctrl: false, .. } if self.mode.is_visual() => {
            let restore = textarea.cursor();
            if self.mode == Mode::VisualLine {
              extend_selection_to_include_newline(textarea);
            } else {
              include_last_char_if_forward_selection(textarea);
            }
            textarea.copy();
            if self.mode == Mode::VisualLine {
              ensure_trailing_newline(textarea);
              jump_cursor(textarea, restore.0, restore.1);
            }
            self.send_copy_action_with_text(textarea.yank_text());
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('d'), ctrl: false, .. } if self.mode.is_visual() => {
            if self.mode == Mode::VisualLine {
              extend_selection_to_include_newline(textarea);
            } else {
              include_last_char_if_forward_selection(textarea);
            }
            textarea.cut();
            if self.mode == Mode::VisualLine {
              ensure_trailing_newline(textarea);
            }
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('c'), ctrl: false, .. } if self.mode.is_visual() => {
            if self.mode == Mode::VisualLine {
              extend_selection_to_include_newline(textarea);
            } else {
              include_last_char_if_forward_selection(textarea);
            }
            textarea.cut();
            if self.mode == Mode::VisualLine {
              ensure_trailing_newline(textarea);
            }
            self.send_copy_action_with_text(textarea.yank_text());
            return self.change_mode(Mode::Insert);
          },
          Input { key: Key::Char('S'), ctrl: false, .. } => {
            textarea.move_cursor(CursorMove::Head);
            textarea.start_selection();
            textarea.move_cursor(CursorMove::End);
            textarea.cut();
            self.send_copy_action_with_text(textarea.yank_text());
            return self.change_mode(Mode::Insert);
          },
          Input { key: Key::Esc, .. } => {
            textarea.cancel_selection();
            return self.change_mode(Mode::Normal);
          },
          input => {
            self.pending = input.clone();
            return Transition::Pending(input);
          },
        }

        if self.mode == Mode::VisualLine {
          select_visual_line(textarea, self.visual_line_anchor);
        }

        self.finish_operator(textarea, linewise_op)
      },
      Mode::Insert => {
        match input {
          Input { key: Key::Esc, .. } | Input { key: Key::Char('c'), ctrl: true, .. } => {
            if textarea.cursor().1 > 0 {
              textarea.move_cursor(CursorMove::Back);
            }
            self.change_mode(Mode::Normal)
          },
          input => {
            textarea.input(input); // Use default key mappings in insert mode
            self.change_mode(Mode::Insert)
          },
        }
      },
      Mode::Replace => match input {
        Input { key: Key::Esc, .. } | Input { key: Key::Char('c'), ctrl: true, .. } => {
          self.change_mode(Mode::Normal)
        },
        input => {
          textarea.delete_str(1);
          textarea.input(input);
          self.change_mode(Mode::Normal)
        },
      },
    }
  }

  fn send_copy_action_with_text(&self, text: String) {
    if let Some(sender) = &self.command_tx {
      sender.send(Action::CopyData(text)).map_or_else(|e| log::error!("{e:?}"), |_| {});
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn key(c: char) -> Input {
    Input { key: Key::Char(c), ctrl: false, alt: false, shift: false }
  }

  fn esc() -> Input {
    Input { key: Key::Esc, ctrl: false, alt: false, shift: false }
  }

  fn apply(vim: &mut Vim, textarea: &mut TextArea<'_>, c: char) {
    vim.transition(key(c), textarea);
  }

  fn apply_keys(vim: &mut Vim, textarea: &mut TextArea<'_>, keys: &str) {
    for c in keys.chars() {
      apply(vim, textarea, c);
    }
  }

  #[test]
  fn visual_line_selects_the_entire_current_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["short", "much longer line"]);
    apply(&mut vim, &mut textarea, 'V');
    assert_eq!(vim.mode, Mode::VisualLine);
    assert_eq!(textarea.selection_range(), Some(((0, 0), (0, 5))));
  }

  #[test]
  fn visual_line_keeps_whole_lines_when_moving_to_a_longer_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["short", "much longer line"]);
    apply(&mut vim, &mut textarea, 'V');
    apply(&mut vim, &mut textarea, 'j');
    assert_eq!(vim.mode, Mode::VisualLine);
    assert_eq!(textarea.selection_range(), Some(((0, 0), (1, 16))));
  }

  #[test]
  fn visual_line_keeps_whole_lines_when_moving_up() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["much longer line", "short"]);
    textarea.move_cursor(CursorMove::Down);
    apply(&mut vim, &mut textarea, 'V');
    apply(&mut vim, &mut textarea, 'k');
    assert_eq!(textarea.selection_range(), Some(((0, 0), (1, 5))));
  }

  #[test]
  fn visual_line_yank_includes_trailing_newline() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1;", "select 2;"]);
    apply(&mut vim, &mut textarea, 'V');
    apply(&mut vim, &mut textarea, 'y');
    assert_eq!(vim.mode, Mode::Normal);
    assert_eq!(textarea.yank_text(), "select 1;\n");
  }

  #[test]
  fn visual_line_yank_pastes_on_the_line_below() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1;", "select 2;"]);
    apply(&mut vim, &mut textarea, 'V');
    apply(&mut vim, &mut textarea, 'y');
    textarea.set_yank_text("select 1;\n");
    paste_from_register(&mut textarea, Put::After);
    assert_eq!(textarea.lines(), &["select 1;", "select 1;", "select 2;"]);
    assert_eq!(textarea.cursor(), (1, 0));
  }

  #[test]
  fn last_line_visual_yank_pastes_below() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1;", "select 2;"]);
    textarea.move_cursor(CursorMove::Bottom);
    apply(&mut vim, &mut textarea, 'V');
    apply(&mut vim, &mut textarea, 'y');
    assert_eq!(textarea.yank_text(), "select 2;\n");
    textarea.set_yank_text("select 2;\n");
    paste_from_register(&mut textarea, Put::After);
    assert_eq!(textarea.lines(), &["select 1;", "select 2;", "select 2;"]);
  }

  #[test]
  fn character_visual_yank_stays_characterwise() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["abc"]);
    apply(&mut vim, &mut textarea, 'v');
    apply(&mut vim, &mut textarea, 'l');
    apply(&mut vim, &mut textarea, 'y');
    assert!(!textarea.yank_text().ends_with('\n'));
    textarea.set_yank_text(textarea.yank_text());
    textarea.move_cursor(CursorMove::End);
    paste_from_register(&mut textarea, Put::After);
    assert_eq!(textarea.lines().len(), 1);
    assert!(textarea.lines()[0].starts_with("abc"));
  }

  #[test]
  fn linewise_register_pastes_below_the_current_line() {
    let mut textarea = TextArea::from(["select 1;", "select 2;"]);
    textarea.set_yank_text("select 1;\n");
    paste_from_register(&mut textarea, Put::After);
    assert_eq!(textarea.lines(), &["select 1;", "select 1;", "select 2;"]);
    assert_eq!(textarea.cursor(), (1, 0));
  }

  #[test]
  fn characterwise_register_pastes_at_the_cursor() {
    let mut textarea = TextArea::from(["select 1;"]);
    textarea.move_cursor(CursorMove::End);
    textarea.set_yank_text("select 1;");
    paste_from_register(&mut textarea, Put::After);
    assert_eq!(textarea.lines(), &["select 1;select 1;"]);
  }

  #[test]
  fn yy_yanks_linewise() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1;", "select 2;"]);
    apply(&mut vim, &mut textarea, 'y');
    apply(&mut vim, &mut textarea, 'y');
    assert_eq!(textarea.yank_text(), "select 1;\n");
  }

  #[test]
  fn count_moves_down_and_clamps() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["0", "1", "2", "3", "4"]);
    apply_keys(&mut vim, &mut textarea, "3j");
    assert_eq!(textarea.cursor(), (3, 0));
    apply_keys(&mut vim, &mut textarea, "10j");
    assert_eq!(textarea.cursor(), (4, 0));
  }

  #[test]
  fn counted_dd_deletes_n_lines_linewise() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["a", "b", "c"]);
    apply_keys(&mut vim, &mut textarea, "2dd");
    assert_eq!(textarea.lines(), &["c"]);
    assert_eq!(textarea.yank_text(), "a\nb\n");
  }

  #[test]
  fn counted_g_and_gg_jump_to_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["0", "1", "2", "3", "4"]);
    apply_keys(&mut vim, &mut textarea, "10G");
    assert_eq!(textarea.cursor().0, 4);
    apply_keys(&mut vim, &mut textarea, "3gg");
    assert_eq!(textarea.cursor().0, 2);
  }

  #[test]
  fn zero_then_g_goes_to_last_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["0", "1", "2", "3", "4"]);
    textarea.move_cursor(CursorMove::Jump(0, 1));
    apply_keys(&mut vim, &mut textarea, "0G");
    assert_eq!(textarea.cursor().0, 4);
  }

  #[test]
  fn zero_is_head_unless_part_of_a_count() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea =
      TextArea::from(["select 1;", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11"]);
    textarea.move_cursor(CursorMove::Jump(0, 5));
    apply(&mut vim, &mut textarea, '0');
    assert_eq!(textarea.cursor(), (0, 0));
    apply_keys(&mut vim, &mut textarea, "10j");
    assert_eq!(textarea.cursor().0, 10);
  }

  fn cursor_in_foo(textarea: &mut TextArea<'_>) {
    textarea.move_cursor(CursorMove::Jump(0, 8));
  }

  #[test]
  fn diw_deletes_inner_word() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo from"]);
    cursor_in_foo(&mut textarea);
    apply_keys(&mut vim, &mut textarea, "diw");
    assert_eq!(vim.mode, Mode::Normal);
    assert_eq!(textarea.lines(), &["select  from"]);
  }

  #[test]
  fn ciw_changes_inner_word() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo from"]);
    cursor_in_foo(&mut textarea);
    apply_keys(&mut vim, &mut textarea, "ciw");
    assert_eq!(vim.mode, Mode::Insert);
    assert_eq!(textarea.lines(), &["select  from"]);
  }

  #[test]
  fn daw_deletes_around_word() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo from"]);
    cursor_in_foo(&mut textarea);
    apply_keys(&mut vim, &mut textarea, "daw");
    assert_eq!(vim.mode, Mode::Normal);
    assert_eq!(textarea.lines(), &["select from"]);
  }

  #[test]
  fn ci_stays_operator_pending() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo from"]);
    apply(&mut vim, &mut textarea, 'c');
    apply(&mut vim, &mut textarea, 'i');
    assert_eq!(vim.mode, Mode::Operator('c'));
  }

  #[test]
  fn a_on_last_character_stays_on_the_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["abc"]);
    textarea.move_cursor(CursorMove::Jump(0, 2));
    apply(&mut vim, &mut textarea, 'a');
    assert_eq!(vim.mode, Mode::Insert);
    assert_eq!(textarea.cursor(), (0, 3));
    apply(&mut vim, &mut textarea, 'x');
    assert_eq!(textarea.lines(), &["abcx"]);
  }

  #[test]
  fn x_on_last_character_does_not_delete_a_newline() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["abc", "def"]);
    textarea.move_cursor(CursorMove::Jump(0, 2));
    apply(&mut vim, &mut textarea, 'x');
    assert_eq!(textarea.lines(), &["ab", "def"]);
  }

  #[test]
  fn x_at_end_deletes_the_last_character() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["abc"]);
    apply(&mut vim, &mut textarea, '$');
    apply(&mut vim, &mut textarea, 'x');
    assert_eq!(textarea.lines(), &["ab"]);
  }

  #[test]
  fn characterwise_p_inserts_after_the_cursor() {
    let mut textarea = TextArea::from(["abc"]);
    textarea.move_cursor(CursorMove::Jump(0, 1));
    textarea.set_yank_text("X");
    paste_from_register(&mut textarea, Put::After);
    assert_eq!(textarea.lines(), &["abXc"]);
  }

  #[test]
  fn characterwise_uppercase_p_inserts_before_the_cursor() {
    let mut textarea = TextArea::from(["abc"]);
    textarea.move_cursor(CursorMove::Jump(0, 1));
    textarea.set_yank_text("X");
    paste_from_register(&mut textarea, Put::Before);
    assert_eq!(textarea.lines(), &["aXbc"]);
  }

  #[test]
  fn linewise_uppercase_p_inserts_above_the_current_line() {
    let mut textarea = TextArea::from(["select 1;", "select 2;"]);
    textarea.set_yank_text("select 1;\n");
    paste_from_register(&mut textarea, Put::Before);
    assert_eq!(textarea.lines(), &["select 1;", "select 1;", "select 2;"]);
    assert_eq!(textarea.cursor(), (0, 0));
  }

  #[test]
  fn uppercase_y_yanks_the_same_as_yy() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1;", "select 2;"]);
    apply(&mut vim, &mut textarea, 'Y');
    let yanked = textarea.yank_text();
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1;", "select 2;"]);
    apply_keys(&mut vim, &mut textarea, "yy");
    assert_eq!(yanked, textarea.yank_text());
    assert_eq!(yanked, "select 1;\n");
  }

  #[test]
  fn s_deletes_one_char_and_enters_insert() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["abc"]);
    apply(&mut vim, &mut textarea, 's');
    assert_eq!(vim.mode, Mode::Insert);
    assert_eq!(textarea.lines(), &["bc"]);
  }

  #[test]
  fn caret_moves_to_first_non_blank() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["  select"]);
    apply(&mut vim, &mut textarea, '^');
    assert_eq!(textarea.cursor(), (0, 2));
  }

  #[test]
  fn insert_then_esc_lands_on_the_last_typed_char() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from([""]);
    apply(&mut vim, &mut textarea, 'i');
    apply(&mut vim, &mut textarea, 'x');
    vim.transition(esc(), &mut textarea);
    assert_eq!(vim.mode, Mode::Normal);
    assert_eq!(textarea.lines(), &["x"]);
    assert_eq!(textarea.cursor(), (0, 0));
  }
}
