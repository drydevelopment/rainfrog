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

fn visual_line_bounds(current_row: usize, anchor_row: usize, last_row: usize) -> (usize, usize) {
  let current_row = current_row.min(last_row);
  let anchor_row = anchor_row.min(last_row);
  (current_row.min(anchor_row), current_row.max(anchor_row))
}

fn select_visual_line(textarea: &mut TextArea<'_>, anchor_row: usize) {
  select_visual_line_at(textarea, anchor_row, 0);
}

fn select_visual_line_at(textarea: &mut TextArea<'_>, anchor_row: usize, col: usize) {
  let last_row = textarea.lines().len().saturating_sub(1);
  let current_row = textarea.cursor().0.min(last_row);
  let anchor_row = anchor_row.min(last_row);
  let col = col.min(textarea.lines()[current_row].chars().count());
  textarea.cancel_selection();
  if current_row <= anchor_row {
    textarea.move_cursor(CursorMove::Jump(anchor_row as u16, u16::MAX));
    textarea.start_selection();
    textarea.move_cursor(CursorMove::Jump(current_row as u16, col as u16));
  } else {
    // Column 0 of the last selected row cannot also be the exclusive end of a
    // range that includes that row. Editor::draw fills the current row.
    textarea.move_cursor(CursorMove::Jump(anchor_row as u16, 0));
    textarea.start_selection();
    textarea.move_cursor(CursorMove::Jump(current_row as u16, col as u16));
  }
}

fn select_visual_line_for_op(textarea: &mut TextArea<'_>, anchor_row: usize) {
  let last_row = textarea.lines().len().saturating_sub(1);
  let (first, last) = visual_line_bounds(textarea.cursor().0, anchor_row, last_row);
  textarea.cancel_selection();
  textarea.move_cursor(CursorMove::Jump(first as u16, 0));
  textarea.start_selection();
  textarea.move_cursor(CursorMove::Jump(last as u16, u16::MAX));
}

fn extend_selection_to_include_newline(textarea: &mut TextArea<'_>) {
  let Some((start, end)) = textarea.selection_range() else {
    return;
  };
  let last_row = textarea.lines().len().saturating_sub(1);
  if end.0 >= last_row {
    return;
  }
  let cursor = textarea.cursor();
  if cursor == end || cursor.0 == end.0 {
    textarea.move_cursor(CursorMove::Forward);
    return;
  }
  textarea.cancel_selection();
  jump_cursor(textarea, end.0, end.1);
  textarea.move_cursor(CursorMove::Forward);
  let new_end = textarea.cursor();
  jump_cursor(textarea, new_end.0, new_end.1);
  textarea.start_selection();
  jump_cursor(textarea, start.0, start.1);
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

fn leave_insert_cursor(textarea: &mut TextArea<'_>) {
  if textarea.cursor().1 > 0 {
    textarea.move_cursor(CursorMove::Back);
  }
}

fn pop_recorded_word(text: &mut String) {
  if text.is_empty() {
    return;
  }
  let chars: Vec<char> = text.chars().collect();
  let mut i = chars.len();
  while i > 0 && chars[i - 1].is_whitespace() {
    i -= 1;
  }
  while i > 0 && !chars[i - 1].is_whitespace() {
    i -= 1;
  }
  text.clear();
  text.extend(chars[..i].iter());
}

fn replay_insert(textarea: &mut TextArea<'_>, kind: InsertKind, text: &str, repeat: usize) {
  let repeat = repeat.max(1);
  match kind {
    InsertKind::Insert => {
      for _ in 0..repeat {
        textarea.insert_str(text);
      }
    },
    InsertKind::Append => {
      if is_before_line_end(textarea) {
        textarea.move_cursor(CursorMove::Forward);
      } else {
        textarea.move_cursor(CursorMove::End);
      }
      for _ in 0..repeat {
        textarea.insert_str(text);
      }
    },
    InsertKind::InsertHead => {
      textarea.move_cursor(CursorMove::Head);
      for _ in 0..repeat {
        textarea.insert_str(text);
      }
    },
    InsertKind::InsertEnd => {
      textarea.move_cursor(CursorMove::End);
      for _ in 0..repeat {
        textarea.insert_str(text);
      }
    },
    InsertKind::OpenBelow => {
      for _ in 0..repeat {
        textarea.move_cursor(CursorMove::End);
        textarea.insert_newline();
        textarea.insert_str(text);
      }
    },
    InsertKind::OpenAbove => {
      for _ in 0..repeat {
        textarea.move_cursor(CursorMove::Head);
        textarea.insert_newline();
        textarea.move_cursor(CursorMove::Up);
        textarea.insert_str(text);
      }
    },
    InsertKind::Substitute { count } => {
      for _ in 0..count.max(1) {
        delete_char_under_cursor(textarea);
      }
      textarea.insert_str(text);
    },
    InsertKind::ChangeLines { count } => {
      select_n_line_contents(textarea, count.max(1));
      textarea.cut();
      textarea.insert_str(text);
    },
    InsertKind::ChangeToEnd => {
      textarea.delete_line_by_end();
      textarea.insert_str(text);
    },
  }
  leave_insert_cursor(textarea);
}

fn clamp_pos(textarea: &TextArea<'_>, (row, col): (usize, usize)) -> (usize, usize) {
  let last = textarea.lines().len().saturating_sub(1);
  let row = row.min(last);
  let col = col.min(line_char_len(textarea, row));
  (row, col)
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

fn select_n_line_contents(textarea: &mut TextArea<'_>, n: usize) {
  textarea.cancel_selection();
  textarea.move_cursor(CursorMove::Head);
  textarea.start_selection();
  for _ in 1..n.max(1) {
    let cursor = textarea.cursor();
    textarea.move_cursor(CursorMove::Down);
    if cursor == textarea.cursor() {
      break;
    }
  }
  textarea.move_cursor(CursorMove::End);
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quote {
  None,
  Single,
  Double,
  Backtick,
}

#[derive(Clone, Copy, Default)]
struct FindSpec {
  ch: char,
  till: bool,
  backward: bool,
}

#[derive(Clone, Copy)]
struct FindPending {
  till: bool,
  backward: bool,
}

#[derive(Clone, Copy)]
enum InsertKind {
  Insert,
  Append,
  InsertHead,
  InsertEnd,
  OpenBelow,
  OpenAbove,
  Substitute { count: usize },
  ChangeLines { count: usize },
  ChangeToEnd,
}

#[derive(Clone)]
struct InsertSession {
  kind: InsertKind,
  text: String,
}

#[derive(Clone)]
enum LastChange {
  DeleteLines { count: usize },
  DeleteChars { count: usize },
  Put { put: Put, count: usize },
  Join { count: usize },
  Indent { times: usize, lines: usize },
  Dedent { times: usize, lines: usize },
  Comment { lines: usize },
  Insert { kind: InsertKind, text: String, repeat: usize },
}

impl LastChange {
  fn with_count(self, count: usize) -> Self {
    match self {
      Self::DeleteLines { .. } => Self::DeleteLines { count },
      Self::DeleteChars { .. } => Self::DeleteChars { count },
      Self::Put { put, .. } => Self::Put { put, count },
      Self::Join { .. } => Self::Join { count },
      Self::Indent { lines, .. } => Self::Indent { times: count, lines },
      Self::Dedent { lines, .. } => Self::Dedent { times: count, lines },
      Self::Comment { .. } => Self::Comment { lines: count },
      Self::Insert { kind, text, .. } => match kind {
        InsertKind::Substitute { .. } => {
          Self::Insert { kind: InsertKind::Substitute { count }, text, repeat: 1 }
        },
        InsertKind::ChangeLines { .. } => {
          Self::Insert { kind: InsertKind::ChangeLines { count }, text, repeat: 1 }
        },
        kind => Self::Insert { kind, text, repeat: count.max(1) },
      },
    }
  }
}

#[derive(Clone, Copy)]
struct LastVisual {
  mode: Mode,
  anchor_row: usize,
  cursor: (usize, usize),
  range: Option<((usize, usize), (usize, usize))>,
}

fn quote_after(state: Quote, c: char) -> Quote {
  match (state, c) {
    (Quote::None, '\'') => Quote::Single,
    (Quote::None, '"') => Quote::Double,
    (Quote::None, '`') => Quote::Backtick,
    (Quote::Single, '\'') => Quote::None,
    (Quote::Double, '"') => Quote::None,
    (Quote::Backtick, '`') => Quote::None,
    (q, _) => q,
  }
}

fn closer_for(c: char) -> Option<char> {
  match c {
    '(' => Some(')'),
    '[' => Some(']'),
    '{' => Some('}'),
    _ => None,
  }
}

fn opener_for(c: char) -> Option<char> {
  match c {
    ')' => Some('('),
    ']' => Some('['),
    '}' => Some('{'),
    _ => None,
  }
}

fn is_opener(c: char) -> bool {
  closer_for(c).is_some()
}

fn is_bracket(c: char) -> bool {
  is_opener(c) || opener_for(c).is_some()
}

struct Pos {
  row: usize,
  col: usize,
  ch: char,
  quoted: bool,
}

fn buffer_positions(lines: &[String]) -> Vec<Pos> {
  let mut quote = Quote::None;
  let mut out = Vec::new();
  for (row, line) in lines.iter().enumerate() {
    for (col, ch) in line.chars().enumerate() {
      out.push(Pos { row, col, ch, quoted: quote != Quote::None });
      quote = quote_after(quote, ch);
    }
  }
  out
}

fn match_bracket(textarea: &TextArea<'_>) -> Option<(usize, usize)> {
  let lines = textarea.lines();
  if lines.is_empty() {
    return None;
  }
  let cursor = textarea.cursor();
  let positions = buffer_positions(lines);
  if positions.is_empty() {
    return None;
  }
  let start_idx = positions.iter().position(|p| {
    p.row == cursor.0 && p.col == cursor.1.min(line_char_len(textarea, cursor.0).saturating_sub(1))
  })?;

  let start = &positions[start_idx];
  let pair_from = if is_bracket(start.ch) && !start.quoted {
    start_idx
  } else {
    positions
      .iter()
      .enumerate()
      .skip(start_idx + 1)
      .find_map(|(i, p)| (p.row == cursor.0 && !p.quoted && is_opener(p.ch)).then_some(i))?
  };

  let ch = positions[pair_from].ch;
  if let Some(closer) = closer_for(ch) {
    let mut depth = 1;
    for pos in positions.iter().skip(pair_from + 1) {
      if pos.quoted {
        continue;
      }
      if pos.ch == ch {
        depth += 1;
      } else if pos.ch == closer {
        depth -= 1;
        if depth == 0 {
          return Some((pos.row, pos.col));
        }
      }
    }
  } else if let Some(opener) = opener_for(ch) {
    let mut depth = 1;
    for pos in positions.iter().take(pair_from).rev() {
      if pos.quoted {
        continue;
      }
      if pos.ch == ch {
        depth += 1;
      } else if pos.ch == opener {
        depth -= 1;
        if depth == 0 {
          return Some((pos.row, pos.col));
        }
      }
    }
  }
  None
}

fn join_line_with_next(textarea: &mut TextArea<'_>) -> bool {
  let row = textarea.cursor().0;
  if row + 1 >= textarea.lines().len() {
    return false;
  }
  textarea.move_cursor(CursorMove::End);
  textarea.delete_next_char();
  textarea.insert_char(' ');
  true
}

fn selection_rows(
  textarea: &TextArea<'_>,
  visual_line_anchor: usize,
  mode: Mode,
  linewise: bool,
) -> (usize, usize) {
  if let Some((start, end)) = textarea.selection_range() {
    let first = start.0.min(end.0);
    let later = if start.0 <= end.0 { end } else { start };
    let mut last = start.0.max(end.0);
    if linewise && later.1 == 0 && later.0 > first {
      last = later.0.saturating_sub(1);
    }
    return (first, last);
  }
  let row = textarea.cursor().0;
  if mode == Mode::VisualLine {
    (visual_line_anchor.min(row), visual_line_anchor.max(row))
  } else {
    (row, row)
  }
}

fn indent_rows(textarea: &mut TextArea<'_>, start: usize, end: usize, times: usize) {
  let indent = textarea.indent().to_string();
  let last = textarea.lines().len().saturating_sub(1);
  let start = start.min(last);
  let end = end.min(last);
  for row in start..=end {
    for _ in 0..times {
      jump_cursor(textarea, row, 0);
      textarea.insert_str(&indent);
    }
  }
  jump_cursor(textarea, start, 0);
  move_to_first_non_blank(textarea);
}

fn strip_one_indent(line: &str, width: usize) -> usize {
  let mut chars = line.chars();
  match chars.next() {
    Some('\t') => 1,
    Some(' ') => 1 + chars.take(width.saturating_sub(1)).take_while(|&c| c == ' ').count(),
    _ => 0,
  }
}

fn dedent_rows(textarea: &mut TextArea<'_>, start: usize, end: usize, times: usize) {
  let width = textarea.indent().chars().count().max(1);
  let last = textarea.lines().len().saturating_sub(1);
  let start = start.min(last);
  let end = end.min(last);
  for row in start..=end {
    for _ in 0..times {
      let line = textarea.lines()[row].clone();
      let strip = strip_one_indent(&line, width);
      jump_cursor(textarea, row, 0);
      for _ in 0..strip {
        textarea.delete_next_char();
      }
    }
  }
  jump_cursor(textarea, start, 0);
  move_to_first_non_blank(textarea);
}

fn is_blank_line(line: &str) -> bool {
  line.chars().all(char::is_whitespace)
}

fn is_sql_commented(line: &str) -> bool {
  line.trim_start().starts_with("--")
}

fn comment_sql_line(line: &str) -> String {
  if is_blank_line(line) {
    return line.to_string();
  }
  let ws_len = line.chars().take_while(|c| c.is_whitespace()).count();
  let mut out: String = line.chars().take(ws_len).collect();
  out.push_str("-- ");
  out.extend(line.chars().skip(ws_len));
  out
}

fn uncomment_sql_line(line: &str) -> String {
  let chars: Vec<char> = line.chars().collect();
  let ws_len = chars.iter().take_while(|c| c.is_whitespace()).count();
  if chars.len() < ws_len + 2 || chars[ws_len] != '-' || chars[ws_len + 1] != '-' {
    return line.to_string();
  }
  let mut i = ws_len + 2;
  if chars.get(i) == Some(&' ') {
    i += 1;
  }
  chars[..ws_len].iter().chain(chars[i..].iter()).collect()
}

fn replace_line(textarea: &mut TextArea<'_>, row: usize, new: &str) {
  jump_cursor(textarea, row, 0);
  textarea.delete_line_by_end();
  textarea.insert_str(new);
}

fn toggle_comment_rows(textarea: &mut TextArea<'_>, start: usize, end: usize) {
  let last = textarea.lines().len().saturating_sub(1);
  let start = start.min(last);
  let end = end.min(last);
  let lines: Vec<String> = textarea.lines()[start..=end].to_vec();
  let all_commented =
    lines.iter().filter(|line| !is_blank_line(line)).all(|line| is_sql_commented(line));
  for (offset, line) in lines.iter().enumerate() {
    if is_blank_line(line) {
      continue;
    }
    let new = if all_commented { uncomment_sql_line(line) } else { comment_sql_line(line) };
    if new != *line {
      replace_line(textarea, start + offset, &new);
    }
  }
  jump_cursor(textarea, start, 0);
  move_to_first_non_blank(textarea);
}

fn find_char_on_line(textarea: &mut TextArea<'_>, spec: FindSpec, n: usize) -> bool {
  let cursor = textarea.cursor();
  let chars: Vec<char> =
    textarea.lines().get(cursor.0).map(|line| line.chars().collect()).unwrap_or_default();
  if chars.is_empty() || n == 0 {
    return false;
  }
  let matches: Vec<usize> = if spec.backward {
    let end = cursor.1.min(chars.len());
    (0..end).rev().filter(|&i| chars[i] == spec.ch).take(n).collect()
  } else {
    let start = cursor.1.saturating_add(1).min(chars.len());
    (start..chars.len()).filter(|&i| chars[i] == spec.ch).take(n).collect()
  };
  if matches.len() < n {
    return false;
  }
  let found = matches[n - 1];
  let land = if spec.till {
    if spec.backward { found.saturating_add(1) } else { found.saturating_sub(1) }
  } else {
    found
  };
  jump_cursor(textarea, cursor.0, land.min(chars.len()));
  true
}

fn is_word_pos(textarea: &TextArea<'_>, row: usize, col: usize) -> bool {
  textarea
    .lines()
    .get(row)
    .and_then(|line| line.chars().nth(col))
    .is_some_and(|c| !c.is_whitespace())
}

fn prev_pos(textarea: &TextArea<'_>, row: usize, col: usize) -> Option<(usize, usize)> {
  if col > 0 {
    Some((row, col - 1))
  } else if row > 0 {
    Some((row - 1, line_char_len(textarea, row - 1)))
  } else {
    None
  }
}

fn next_pos(textarea: &TextArea<'_>, row: usize, col: usize) -> Option<(usize, usize)> {
  let len = line_char_len(textarea, row);
  if col < len {
    Some((row, col + 1))
  } else if row + 1 < textarea.lines().len() {
    Some((row + 1, 0))
  } else {
    None
  }
}

fn move_word_ws_forward(textarea: &mut TextArea<'_>) {
  let cursor = textarea.cursor();
  let mut row = cursor.0;
  let mut col = cursor.1;
  if is_word_pos(textarea, row, col) {
    while let Some((nr, nc)) = next_pos(textarea, row, col) {
      if is_word_pos(textarea, nr, nc) {
        row = nr;
        col = nc;
      } else {
        row = nr;
        col = nc;
        break;
      }
    }
  }
  while !is_word_pos(textarea, row, col) {
    match next_pos(textarea, row, col) {
      Some((nr, nc)) => {
        row = nr;
        col = nc;
      },
      None => {
        let last = textarea.lines().len().saturating_sub(1);
        jump_cursor(textarea, last, line_char_len(textarea, last));
        return;
      },
    }
  }
  jump_cursor(textarea, row, col);
}

fn move_word_ws_back(textarea: &mut TextArea<'_>) {
  let cursor = textarea.cursor();
  let Some((mut row, mut col)) = prev_pos(textarea, cursor.0, cursor.1) else {
    return;
  };
  while !is_word_pos(textarea, row, col) {
    match prev_pos(textarea, row, col) {
      Some((pr, pc)) => {
        row = pr;
        col = pc;
      },
      None => {
        jump_cursor(textarea, 0, 0);
        return;
      },
    }
  }
  while let Some((pr, pc)) = prev_pos(textarea, row, col) {
    if is_word_pos(textarea, pr, pc) {
      row = pr;
      col = pc;
    } else {
      break;
    }
  }
  jump_cursor(textarea, row, col);
}

fn move_word_ws_end(textarea: &mut TextArea<'_>) {
  let cursor = textarea.cursor();
  let Some((mut row, mut col)) = next_pos(textarea, cursor.0, cursor.1) else {
    return;
  };
  while !is_word_pos(textarea, row, col) {
    match next_pos(textarea, row, col) {
      Some((nr, nc)) => {
        row = nr;
        col = nc;
      },
      None => {
        let last = textarea.lines().len().saturating_sub(1);
        jump_cursor(textarea, last, line_char_len(textarea, last));
        return;
      },
    }
  }
  while let Some((nr, nc)) = next_pos(textarea, row, col) {
    if is_word_pos(textarea, nr, nc) {
      row = nr;
      col = nc;
    } else {
      break;
    }
  }
  jump_cursor(textarea, row, col);
}

impl Mode {
  pub fn is_visual(self) -> bool {
    matches!(self, Self::Visual | Self::VisualLine)
  }

  pub fn block<'a>(&self) -> Block<'a> {
    let title = format!(" {self} ");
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

#[derive(Clone)]
struct SearchPrompt {
  pattern: String,
  origin: (usize, usize),
}

#[derive(Clone)]
struct SearchPattern {
  raw: String,
  whole_ident: bool,
}

impl SearchPattern {
  fn literal(raw: String) -> Self {
    Self { raw, whole_ident: false }
  }

  fn whole_ident(raw: String) -> Self {
    Self { raw, whole_ident: true }
  }

  fn len(&self) -> usize {
    self.raw.chars().count()
  }

  fn smartcase(&self) -> bool {
    !self.raw.chars().any(|c| c.is_uppercase())
  }

  fn starts_in_line(&self, line: &str) -> Vec<usize> {
    let needle: Vec<char> = self.raw.chars().collect();
    if needle.is_empty() {
      return Vec::new();
    }
    let haystack: Vec<char> = line.chars().collect();
    let ignore_case = self.smartcase();
    let mut hits = Vec::new();
    let mut i = 0;
    while i + needle.len() <= haystack.len() {
      let matched = haystack[i..i + needle.len()]
        .iter()
        .zip(needle.iter())
        .all(|(a, b)| if ignore_case { a.eq_ignore_ascii_case(b) } else { a == b });
      if matched {
        let left_ok = i == 0 || !is_search_ident(haystack[i - 1]);
        let right = i + needle.len();
        let right_ok = right == haystack.len() || !is_search_ident(haystack[right]);
        if !self.whole_ident || (left_ok && right_ok) {
          hits.push(i);
        }
      }
      i += 1;
    }
    hits
  }
}

fn is_search_ident(c: char) -> bool {
  c.is_ascii_alphanumeric() || c == '_'
}

fn ident_under_cursor(textarea: &TextArea<'_>) -> Option<String> {
  let cursor = textarea.cursor();
  let line = textarea.lines().get(cursor.0)?;
  let chars: Vec<char> = line.chars().collect();
  if chars.is_empty() {
    return None;
  }
  let col = cursor.1.min(chars.len() - 1);
  if !is_search_ident(chars[col]) {
    return None;
  }
  let mut start = col;
  while start > 0 && is_search_ident(chars[start - 1]) {
    start -= 1;
  }
  let mut end = col + 1;
  while end < chars.len() && is_search_ident(chars[end]) {
    end += 1;
  }
  Some(chars[start..end].iter().collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchSpan {
  pub row: usize,
  pub start: usize,
  pub end: usize,
  pub current: bool,
}

fn search_matches(textarea: &TextArea<'_>, pattern: &SearchPattern) -> Vec<(usize, usize)> {
  textarea
    .lines()
    .iter()
    .enumerate()
    .flat_map(|(row, line)| pattern.starts_in_line(line).into_iter().map(move |col| (row, col)))
    .collect()
}

fn first_match_at_or_after(
  matches: &[(usize, usize)],
  origin: (usize, usize),
) -> Option<(usize, usize)> {
  matches.iter().copied().find(|&pos| pos >= origin).or_else(|| matches.first().copied())
}

fn step_search_match(
  matches: &[(usize, usize)],
  cursor: (usize, usize),
  forward: bool,
  count: usize,
) -> Option<(usize, usize)> {
  if matches.is_empty() {
    return None;
  }
  let count = count.max(1);
  if forward {
    let start = matches.iter().position(|&pos| pos > cursor).unwrap_or(0);
    Some(matches[(start + count - 1) % matches.len()])
  } else {
    let start = matches.iter().rposition(|&pos| pos < cursor).unwrap_or(matches.len() - 1);
    let back = (count - 1) % matches.len();
    Some(matches[(start + matches.len() - back) % matches.len()])
  }
}

fn cursor_pos(textarea: &TextArea<'_>) -> (usize, usize) {
  let cursor = textarea.cursor();
  (cursor.0, cursor.1)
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
  find_pending: Option<FindPending>,
  last_find: Option<FindSpec>,
  last_change: Option<LastChange>,
  last_visual: Option<LastVisual>,
  insert_session: Option<InsertSession>,
  search_prompt: Option<SearchPrompt>,
  last_search: Option<SearchPattern>,
}

impl Vim {
  pub fn new(mode: Mode) -> Self {
    Self {
      mode,
      pending: Input::default(),
      command_tx: None,
      visual_line_anchor: 0,
      count: 0,
      find_pending: None,
      last_find: None,
      last_change: None,
      last_visual: None,
      insert_session: None,
      search_prompt: None,
      last_search: None,
    }
  }

  pub fn with_pending(self, pending: Input) -> Self {
    Self { pending, ..self }
  }

  /// App also binds `:` (Commands) and `?` (Help). Vim must consume them
  /// when they are insert/replace text or a pending `f`/`t`/`F`/`T` target.
  pub fn captures_app_char(&self, c: char) -> bool {
    match c {
      '?' => self.mode == Mode::Insert,
      ':' => matches!(self.mode, Mode::Insert | Mode::Replace) || self.find_pending.is_some(),
      _ => false,
    }
  }

  pub fn visual_line_row_range(&self, cursor_row: usize) -> (usize, usize) {
    (self.visual_line_anchor.min(cursor_row), self.visual_line_anchor.max(cursor_row))
  }

  pub fn is_searching(&self) -> bool {
    self.search_prompt.is_some()
  }

  pub fn search_prompt_text(&self) -> Option<&str> {
    self.search_prompt.as_ref().map(|prompt| prompt.pattern.as_str())
  }

  pub fn search_spans(&self, textarea: &TextArea<'_>) -> Vec<SearchSpan> {
    let pattern = if let Some(prompt) = &self.search_prompt {
      if prompt.pattern.is_empty() {
        return Vec::new();
      }
      SearchPattern::literal(prompt.pattern.clone())
    } else if let Some(last) = &self.last_search {
      last.clone()
    } else {
      return Vec::new();
    };
    let len = pattern.len();
    let cursor = cursor_pos(textarea);
    search_matches(textarea, &pattern)
      .into_iter()
      .map(|(row, start)| {
        let end = start + len;
        let current = cursor.0 == row && cursor.1 >= start && cursor.1 < end;
        SearchSpan { row, start, end, current }
      })
      .collect()
  }

  pub fn commit_search_keep_cursor(&mut self) {
    if let Some(prompt) = self.search_prompt.take()
      && !prompt.pattern.is_empty()
    {
      self.last_search = Some(SearchPattern::literal(prompt.pattern));
    }
    self.count = 0;
  }

  fn preview_search(&self, textarea: &mut TextArea<'_>) {
    let Some(prompt) = &self.search_prompt else {
      return;
    };
    if prompt.pattern.is_empty() {
      jump_cursor(textarea, prompt.origin.0, prompt.origin.1);
      return;
    }
    let pattern = SearchPattern::literal(prompt.pattern.clone());
    let matches = search_matches(textarea, &pattern);
    if let Some((row, col)) = first_match_at_or_after(&matches, prompt.origin) {
      jump_cursor(textarea, row, col);
    } else {
      jump_cursor(textarea, prompt.origin.0, prompt.origin.1);
    }
  }

  fn commit_search_prompt(&mut self, textarea: &mut TextArea<'_>) -> Transition {
    let Some(prompt) = self.search_prompt.take() else {
      return Transition::Nop;
    };
    self.count = 0;
    if prompt.pattern.is_empty() {
      if let Some(pattern) = self.last_search.clone() {
        let matches = search_matches(textarea, &pattern);
        if let Some((row, col)) = first_match_at_or_after(&matches, prompt.origin) {
          jump_cursor(textarea, row, col);
        }
      }
      return Transition::Nop;
    }
    self.last_search = Some(SearchPattern::literal(prompt.pattern));
    Transition::Nop
  }

  fn cancel_search_prompt(&mut self, textarea: &mut TextArea<'_>) -> Transition {
    if let Some(prompt) = self.search_prompt.take() {
      jump_cursor(textarea, prompt.origin.0, prompt.origin.1);
    }
    self.count = 0;
    Transition::Nop
  }

  fn handle_search_prompt(&mut self, input: Input, textarea: &mut TextArea<'_>) -> Transition {
    match input {
      Input { key: Key::Char(ch), ctrl: false, alt: false, .. } => {
        if let Some(prompt) = &mut self.search_prompt {
          prompt.pattern.push(ch);
        }
        self.preview_search(textarea);
        Transition::Nop
      },
      Input { key: Key::Backspace, .. } => {
        if let Some(prompt) = &mut self.search_prompt {
          prompt.pattern.pop();
        }
        self.preview_search(textarea);
        Transition::Nop
      },
      Input { key: Key::Char('w'), ctrl: true, alt: false, .. } => {
        if let Some(prompt) = &mut self.search_prompt {
          pop_recorded_word(&mut prompt.pattern);
        }
        self.preview_search(textarea);
        Transition::Nop
      },
      Input { key: Key::Enter, ctrl: false, alt: false, .. } => self.commit_search_prompt(textarea),
      Input { key: Key::Esc, .. } => self.cancel_search_prompt(textarea),
      _ => Transition::Nop,
    }
  }

  fn begin_search(&mut self, textarea: &TextArea<'_>) -> Transition {
    self.count = 0;
    self.pending = Input::default();
    self.search_prompt =
      Some(SearchPrompt { pattern: String::new(), origin: cursor_pos(textarea) });
    Transition::Nop
  }

  fn repeat_search(&mut self, textarea: &mut TextArea<'_>, forward: bool) -> Transition {
    let n = self.take_count();
    let Some(pattern) = self.last_search.clone() else {
      return Transition::Nop;
    };
    let matches = search_matches(textarea, &pattern);
    if let Some((row, col)) = step_search_match(&matches, cursor_pos(textarea), forward, n) {
      jump_cursor(textarea, row, col);
    }
    Transition::Nop
  }

  fn star_search(&mut self, textarea: &mut TextArea<'_>) -> Transition {
    let n = self.take_count();
    let Some(ident) = ident_under_cursor(textarea) else {
      return Transition::Nop;
    };
    let pattern = SearchPattern::whole_ident(ident);
    self.last_search = Some(pattern.clone());
    let matches = search_matches(textarea, &pattern);
    if let Some((row, col)) = step_search_match(&matches, cursor_pos(textarea), true, n) {
      jump_cursor(textarea, row, col);
    }
    Transition::Nop
  }

  fn change_mode(&mut self, mode: Mode) -> Transition {
    if self.mode == Mode::Insert && mode != Mode::Insert {
      self.finish_insert_session();
    }
    if !matches!(mode, Mode::Operator(_)) {
      self.count = 0;
    }
    self.mode = mode;
    self.pending = Input::default();
    self.find_pending = None;
    Transition::Mode(mode)
  }

  fn begin_insert(&mut self, kind: InsertKind) {
    self.insert_session = Some(InsertSession { kind, text: String::new() });
  }

  fn enter_insert(&mut self, kind: InsertKind) -> Transition {
    self.begin_insert(kind);
    self.change_mode(Mode::Insert)
  }

  fn finish_insert_session(&mut self) {
    let Some(session) = self.insert_session.take() else {
      return;
    };
    self.last_change =
      Some(LastChange::Insert { kind: session.kind, text: session.text, repeat: 1 });
  }

  fn record_insert_char(&mut self, c: char) {
    if let Some(session) = &mut self.insert_session {
      session.text.push(c);
    }
  }

  fn record_insert_pop(&mut self) {
    if let Some(session) = &mut self.insert_session {
      let _ = session.text.pop();
    }
  }

  fn record_insert_pop_word(&mut self) {
    if let Some(session) = &mut self.insert_session {
      pop_recorded_word(&mut session.text);
    }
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

  fn remember_visual(&mut self, textarea: &TextArea<'_>) {
    if !self.mode.is_visual() {
      return;
    }
    self.last_visual = Some(LastVisual {
      mode: self.mode,
      anchor_row: self.visual_line_anchor,
      cursor: (textarea.cursor().0, textarea.cursor().1),
      range: textarea.selection_range(),
    });
  }

  fn swap_visual_ends(&mut self, textarea: &mut TextArea<'_>) {
    match self.mode {
      Mode::VisualLine => {
        let cursor_row = textarea.cursor().0;
        let new_row = self.visual_line_anchor;
        self.visual_line_anchor = cursor_row;
        jump_cursor(textarea, new_row, 0);
        select_visual_line(textarea, self.visual_line_anchor);
        self.remember_visual(textarea);
      },
      Mode::Visual => {
        let Some((start, end)) = textarea.selection_range() else {
          return;
        };
        let cursor = textarea.cursor();
        let other = if cursor == start { end } else { start };
        textarea.cancel_selection();
        jump_cursor(textarea, cursor.0, cursor.1);
        textarea.start_selection();
        jump_cursor(textarea, other.0, other.1);
        self.remember_visual(textarea);
      },
      _ => {},
    }
  }

  fn restore_last_visual(&mut self, textarea: &mut TextArea<'_>) -> Transition {
    let Some(last) = self.last_visual else {
      return Transition::Nop;
    };
    let cursor = clamp_pos(textarea, last.cursor);
    match last.mode {
      Mode::VisualLine => {
        let last_row = textarea.lines().len().saturating_sub(1);
        self.visual_line_anchor = last.anchor_row.min(last_row);
        jump_cursor(textarea, cursor.0, cursor.1);
        select_visual_line(textarea, self.visual_line_anchor);
        let trans = self.change_mode(Mode::VisualLine);
        self.remember_visual(textarea);
        trans
      },
      Mode::Visual => {
        if let Some((start, end)) = last.range {
          let start = clamp_pos(textarea, start);
          let end = clamp_pos(textarea, end);
          let other = if cursor == start { end } else { start };
          jump_cursor(textarea, other.0, other.1);
          textarea.start_selection();
          jump_cursor(textarea, cursor.0, cursor.1);
        } else {
          jump_cursor(textarea, cursor.0, cursor.1);
          textarea.start_selection();
        }
        let trans = self.change_mode(Mode::Visual);
        self.remember_visual(textarea);
        trans
      },
      _ => Transition::Nop,
    }
  }

  fn replay_change(&mut self, textarea: &mut TextArea<'_>) -> Transition {
    let Some(change) = self.last_change.take() else {
      self.count = 0;
      return Transition::Nop;
    };
    let change = if self.count > 0 { change.with_count(self.take_count()) } else { change };
    self.last_change = Some(change.clone());
    match change {
      LastChange::DeleteLines { count } => {
        select_n_lines(textarea, count.max(1));
        textarea.cut();
        ensure_trailing_newline(textarea);
        self.change_mode(Mode::Normal)
      },
      LastChange::DeleteChars { count } => {
        for _ in 0..count.max(1) {
          delete_char_under_cursor(textarea);
        }
        self.change_mode(Mode::Normal)
      },
      LastChange::Put { put, count } => {
        refresh_yank_from_clipboard(textarea);
        for _ in 0..count.max(1) {
          paste_from_register(textarea, put);
        }
        self.change_mode(Mode::Normal)
      },
      LastChange::Join { count } => {
        for _ in 0..count.max(1) {
          if !join_line_with_next(textarea) {
            break;
          }
        }
        self.change_mode(Mode::Normal)
      },
      LastChange::Indent { times, lines } => {
        let row = textarea.cursor().0;
        indent_rows(textarea, row, row + lines.max(1).saturating_sub(1), times.max(1));
        self.change_mode(Mode::Normal)
      },
      LastChange::Dedent { times, lines } => {
        let row = textarea.cursor().0;
        dedent_rows(textarea, row, row + lines.max(1).saturating_sub(1), times.max(1));
        self.change_mode(Mode::Normal)
      },
      LastChange::Comment { lines } => {
        let row = textarea.cursor().0;
        toggle_comment_rows(textarea, row, row + lines.max(1).saturating_sub(1));
        self.change_mode(Mode::Normal)
      },
      LastChange::Insert { kind, text, repeat } => {
        replay_insert(textarea, kind, &text, repeat);
        self.change_mode(Mode::Normal)
      },
    }
  }

  fn finish_operator(
    &mut self,
    textarea: &mut TextArea<'_>,
    linewise_op: bool,
    shift_repeat: usize,
  ) -> Transition {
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
        let lines = if linewise_op {
          let (start, end) = selection_rows(textarea, self.visual_line_anchor, self.mode, true);
          Some(end.saturating_sub(start).saturating_add(1).max(1))
        } else {
          None
        };
        textarea.cut();
        if linewise_op {
          ensure_trailing_newline(textarea);
          if let Some(count) = lines {
            self.last_change = Some(LastChange::DeleteLines { count });
          }
        }
        self.change_mode(Mode::Normal)
      },
      Mode::Operator('c') => {
        let lines = if linewise_op {
          let (start, end) = selection_rows(textarea, self.visual_line_anchor, self.mode, true);
          Some(end.saturating_sub(start).saturating_add(1).max(1))
        } else {
          None
        };
        textarea.cut();
        if linewise_op {
          ensure_trailing_newline(textarea);
        }
        self.send_copy_action_with_text(textarea.yank_text());
        if let Some(count) = lines {
          self.begin_insert(InsertKind::ChangeLines { count });
        }
        self.change_mode(Mode::Insert)
      },
      Mode::Operator('g') => {
        let (start, end) =
          selection_rows(textarea, self.visual_line_anchor, self.mode, linewise_op);
        textarea.cancel_selection();
        toggle_comment_rows(textarea, start, end);
        self.last_change =
          Some(LastChange::Comment { lines: end.saturating_sub(start).saturating_add(1).max(1) });
        self.change_mode(Mode::Normal)
      },
      Mode::Operator('>') => {
        let (start, end) =
          selection_rows(textarea, self.visual_line_anchor, self.mode, linewise_op);
        textarea.cancel_selection();
        let times = shift_repeat.max(1);
        indent_rows(textarea, start, end, times);
        self.last_change = Some(LastChange::Indent {
          times,
          lines: end.saturating_sub(start).saturating_add(1).max(1),
        });
        self.change_mode(Mode::Normal)
      },
      Mode::Operator('<') => {
        let (start, end) =
          selection_rows(textarea, self.visual_line_anchor, self.mode, linewise_op);
        textarea.cancel_selection();
        let times = shift_repeat.max(1);
        dedent_rows(textarea, start, end, times);
        self.last_change = Some(LastChange::Dedent {
          times,
          lines: end.saturating_sub(start).saturating_add(1).max(1),
        });
        self.change_mode(Mode::Normal)
      },
      _ => Transition::Nop,
    }
  }

  fn apply_find(&mut self, textarea: &mut TextArea<'_>, spec: FindSpec, n: usize) -> bool {
    if !find_char_on_line(textarea, spec, n) {
      return false;
    }
    if matches!(self.mode, Mode::Operator(_)) && !spec.backward {
      let cursor = textarea.cursor();
      let len = line_char_len(textarea, cursor.0);
      if cursor.1 < len {
        jump_cursor(textarea, cursor.0, cursor.1 + 1);
      }
    }
    true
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
    if self.search_prompt.is_some() {
      return self.handle_search_prompt(input, textarea);
    }

    match self.mode {
      Mode::Normal | Mode::Visual | Mode::VisualLine | Mode::Operator(_) => {
        if let Some(pending_find) = self.find_pending {
          return match input {
            Input { key: Key::Char(ch), ctrl: false, alt: false, .. } => {
              self.find_pending = None;
              let spec = FindSpec { ch, till: pending_find.till, backward: pending_find.backward };
              self.last_find = Some(spec);
              let n = self.take_count();
              if !self.apply_find(textarea, spec, n) {
                if matches!(self.mode, Mode::Operator(_)) {
                  textarea.cancel_selection();
                  return self.change_mode(Mode::Normal);
                }
                return Transition::Nop;
              }
              if self.mode == Mode::VisualLine {
                select_visual_line_at(textarea, self.visual_line_anchor, textarea.cursor().1);
              }
              self.finish_operator(textarea, false, 1)
            },
            Input { key: Key::Esc, .. } => {
              self.find_pending = None;
              if matches!(self.mode, Mode::Operator(_)) {
                textarea.cancel_selection();
                return self.change_mode(Mode::Normal);
              }
              Transition::Nop
            },
            _ => {
              self.find_pending = None;
              Transition::Nop
            },
          };
        }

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
              self.finish_operator(textarea, false, 1)
            },
            _ => {
              textarea.cancel_selection();
              self.change_mode(Mode::Normal)
            },
          };
        }

        if matches!(self.pending, Input { key: Key::Char('g'), ctrl: false, .. })
          && matches!(input, Input { key: Key::Char('c'), ctrl: false, .. })
        {
          self.pending = Input::default();
          if self.mode.is_visual() {
            self.remember_visual(textarea);
            let (start, end) = selection_rows(textarea, self.visual_line_anchor, self.mode, false);
            textarea.cancel_selection();
            toggle_comment_rows(textarea, start, end);
            return self.change_mode(Mode::Normal);
          }
          if self.mode == Mode::Normal {
            textarea.start_selection();
            return self.change_mode(Mode::Operator('g'));
          }
        }

        if matches!(self.pending, Input { key: Key::Char('g'), ctrl: false, .. })
          && matches!(input, Input { key: Key::Char('v'), ctrl: false, .. })
        {
          self.pending = Input::default();
          return self.restore_last_visual(textarea);
        }

        let mut linewise_op = false;
        let mut shift_repeat = 1;
        match input {
          Input { key: Key::Char('h'), .. } | Input { key: Key::Left, .. } => {
            move_n(textarea, CursorMove::Back, self.take_count())
          },
          Input { key: Key::Char('j'), .. } | Input { key: Key::Down, .. } => {
            move_n(textarea, CursorMove::Down, self.take_count());
            if self.mode == Mode::VisualLine {
              jump_cursor(textarea, textarea.cursor().0, 0);
            }
          },
          Input { key: Key::Char('k'), .. } | Input { key: Key::Up, .. } => {
            move_n(textarea, CursorMove::Up, self.take_count());
            if self.mode == Mode::VisualLine {
              jump_cursor(textarea, textarea.cursor().0, 0);
            }
          },
          Input { key: Key::Char('l'), .. } | Input { key: Key::Right, .. } => {
            move_n(textarea, CursorMove::Forward, self.take_count())
          },
          Input { key: Key::Char('w'), .. } => {
            move_n(textarea, CursorMove::WordForward, self.take_count())
          },
          Input { key: Key::Char('W'), ctrl: false, .. } => {
            for _ in 0..self.take_count() {
              move_word_ws_forward(textarea);
            }
          },
          Input { key: Key::Char('e'), ctrl: false, .. }
            if matches!(self.mode, Mode::Operator(_)) =>
          {
            move_n(textarea, CursorMove::WordForward, self.take_count())
          },
          Input { key: Key::Char('e'), ctrl: false, .. } => {
            move_n(textarea, CursorMove::WordEnd, self.take_count())
          },
          Input { key: Key::Char('E'), ctrl: false, .. } => {
            for _ in 0..self.take_count() {
              move_word_ws_end(textarea);
            }
            if matches!(self.mode, Mode::Operator(_))
              && let Some((row, col)) = next_pos(textarea, textarea.cursor().0, textarea.cursor().1)
            {
              jump_cursor(textarea, row, col);
            }
          },
          Input { key: Key::Char('b'), ctrl: false, .. } => {
            move_n(textarea, CursorMove::WordBack, self.take_count())
          },
          Input { key: Key::Char('B'), ctrl: false, .. } => {
            for _ in 0..self.take_count() {
              move_word_ws_back(textarea);
            }
          },
          Input { key: Key::Char('.'), ctrl: false, .. } if self.mode == Mode::Normal => {
            return self.replay_change(textarea);
          },
          Input { key: Key::Char('/'), ctrl: false, alt: false, .. }
            if self.mode == Mode::Normal =>
          {
            return self.begin_search(textarea);
          },
          Input { key: Key::Char('n'), ctrl: false, alt: false, .. }
            if self.mode == Mode::Normal =>
          {
            return self.repeat_search(textarea, true);
          },
          Input { key: Key::Char('N'), ctrl: false, alt: false, .. }
            if self.mode == Mode::Normal =>
          {
            return self.repeat_search(textarea, false);
          },
          Input { key: Key::Char('*'), ctrl: false, alt: false, .. }
            if self.mode == Mode::Normal =>
          {
            return self.star_search(textarea);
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
          Input { key: Key::Char('%'), ctrl: false, .. } => {
            let _ = self.take_count();
            if let Some((row, col)) = match_bracket(textarea) {
              jump_cursor(textarea, row, col);
            }
          },
          Input { key: Key::Char('{'), ctrl: false, .. } => {
            move_n(textarea, CursorMove::ParagraphBack, self.take_count())
          },
          Input { key: Key::Char('}'), ctrl: false, .. } => {
            move_n(textarea, CursorMove::ParagraphForward, self.take_count())
          },
          Input { key: Key::Char('J'), ctrl: false, .. } if self.mode == Mode::Normal => {
            let n = self.take_count();
            for _ in 0..n {
              if !join_line_with_next(textarea) {
                break;
              }
            }
            self.last_change = Some(LastChange::Join { count: n });
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('J'), ctrl: false, .. } if self.mode.is_visual() => {
            self.remember_visual(textarea);
            let (start, end) = selection_rows(textarea, self.visual_line_anchor, self.mode, false);
            textarea.cancel_selection();
            jump_cursor(textarea, start, 0);
            for _ in start..end {
              if !join_line_with_next(textarea) {
                break;
              }
            }
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('f'), ctrl: false, .. } => {
            self.find_pending = Some(FindPending { till: false, backward: false });
            return Transition::Pending(input);
          },
          Input { key: Key::Char('F'), ctrl: false, .. } => {
            self.find_pending = Some(FindPending { till: false, backward: true });
            return Transition::Pending(input);
          },
          Input { key: Key::Char('t'), ctrl: false, .. } => {
            self.find_pending = Some(FindPending { till: true, backward: false });
            return Transition::Pending(input);
          },
          Input { key: Key::Char('T'), ctrl: false, .. } => {
            self.find_pending = Some(FindPending { till: true, backward: true });
            return Transition::Pending(input);
          },
          Input { key: Key::Char(';'), ctrl: false, .. } => {
            let Some(spec) = self.last_find else {
              return Transition::Nop;
            };
            let n = self.take_count();
            if !self.apply_find(textarea, spec, n) {
              if matches!(self.mode, Mode::Operator(_)) {
                textarea.cancel_selection();
                return self.change_mode(Mode::Normal);
              }
              return Transition::Nop;
            }
          },
          Input { key: Key::Char(','), ctrl: false, .. } => {
            let Some(mut spec) = self.last_find else {
              return Transition::Nop;
            };
            spec.backward = !spec.backward;
            let n = self.take_count();
            if !self.apply_find(textarea, spec, n) {
              if matches!(self.mode, Mode::Operator(_)) {
                textarea.cancel_selection();
                return self.change_mode(Mode::Normal);
              }
              return Transition::Nop;
            }
          },
          Input { key: Key::Char('D'), .. } => {
            textarea.delete_line_by_end();
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('C'), .. } => {
            textarea.delete_line_by_end();
            textarea.cancel_selection();
            return self.enter_insert(InsertKind::ChangeToEnd);
          },
          Input { key: Key::Char('p'), .. } => {
            self.remember_visual(textarea);
            refresh_yank_from_clipboard(textarea);
            let n = self.take_count();
            for _ in 0..n {
              paste_from_register(textarea, Put::After);
            }
            self.last_change = Some(LastChange::Put { put: Put::After, count: n });
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('P'), .. } => {
            self.remember_visual(textarea);
            refresh_yank_from_clipboard(textarea);
            let n = self.take_count();
            for _ in 0..n {
              paste_from_register(textarea, Put::Before);
            }
            self.last_change = Some(LastChange::Put { put: Put::Before, count: n });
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
            self.remember_visual(textarea);
            if self.mode == Mode::VisualLine {
              select_visual_line_for_op(textarea, self.visual_line_anchor);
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
            self.last_change = Some(LastChange::DeleteChars { count: n });
            self.send_copy_action_with_text(textarea.yank_text());
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('X'), .. } => {
            self.remember_visual(textarea);
            if self.mode.is_visual() {
              if self.mode == Mode::VisualLine {
                select_visual_line_for_op(textarea, self.visual_line_anchor);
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
            return self.enter_insert(InsertKind::Substitute { count: n });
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
            self.remember_visual(textarea);
            textarea.cancel_selection();
            return self.enter_insert(InsertKind::Insert);
          },
          Input { key: Key::Char('a'), ctrl: false, .. }
            if matches!(self.mode, Mode::Operator(_)) =>
          {
            self.pending = input.clone();
            return Transition::Pending(input);
          },
          Input { key: Key::Char('a'), .. } => {
            self.remember_visual(textarea);
            textarea.cancel_selection();
            if is_before_line_end(textarea) {
              textarea.move_cursor(CursorMove::Forward);
            } else {
              textarea.move_cursor(CursorMove::End);
            }
            return self.enter_insert(InsertKind::Append);
          },
          Input { key: Key::Char('A'), .. } => {
            self.remember_visual(textarea);
            textarea.cancel_selection();
            textarea.move_cursor(CursorMove::End);
            return self.enter_insert(InsertKind::InsertEnd);
          },
          Input { key: Key::Char('o'), ctrl: false, .. } if self.mode.is_visual() => {
            self.swap_visual_ends(textarea);
            return Transition::Nop;
          },
          Input { key: Key::Char('o'), .. } => {
            textarea.move_cursor(CursorMove::End);
            textarea.insert_newline();
            return self.enter_insert(InsertKind::OpenBelow);
          },
          Input { key: Key::Char('O'), .. } => {
            textarea.move_cursor(CursorMove::Head);
            textarea.insert_newline();
            textarea.move_cursor(CursorMove::Up);
            return self.enter_insert(InsertKind::OpenAbove);
          },
          Input { key: Key::Char('I'), .. } => {
            self.remember_visual(textarea);
            textarea.cancel_selection();
            textarea.move_cursor(CursorMove::Head);
            return self.enter_insert(InsertKind::InsertHead);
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
            let trans = self.change_mode(Mode::Visual);
            self.remember_visual(textarea);
            return trans;
          },
          Input { key: Key::Char('v'), ctrl: false, .. } if self.mode == Mode::VisualLine => {
            let trans = self.change_mode(Mode::Visual);
            self.remember_visual(textarea);
            return trans;
          },
          Input { key: Key::Char('V'), ctrl: false, .. }
            if self.mode == Mode::Normal || self.mode == Mode::Visual =>
          {
            self.visual_line_anchor = textarea.cursor().0;
            select_visual_line(textarea, self.visual_line_anchor);
            let trans = self.change_mode(Mode::VisualLine);
            self.remember_visual(textarea);
            return trans;
          },
          Input { key: Key::Char('V'), ctrl: false, .. } if self.mode == Mode::VisualLine => {
            self.remember_visual(textarea);
            textarea.cancel_selection();
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Esc, .. }
          | Input { key: Key::Char('c'), ctrl: true, .. }
          | Input { key: Key::Char('v'), ctrl: false, .. }
            if self.mode.is_visual() =>
          {
            self.remember_visual(textarea);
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
          Input { key: Key::Char('c'), ctrl: false, .. } if self.mode == Mode::Operator('g') => {
            linewise_op = true;
            select_n_lines(textarea, self.take_count());
          },
          Input { key: Key::Char(c @ ('>' | '<')), ctrl: false, .. }
            if self.mode == Mode::Operator(c) =>
          {
            shift_repeat = self.take_count();
            linewise_op = true;
            select_n_lines(textarea, 1);
          },
          Input { key: Key::Char(c), ctrl: false, .. } if self.mode == Mode::Operator(c) => {
            linewise_op = true;
            let n = self.take_count();
            if c == 'c' {
              select_n_line_contents(textarea, n);
            } else {
              select_n_lines(textarea, n);
            }
          },
          Input { key: Key::Char(op @ ('y' | 'd' | 'c')), ctrl: false, .. }
            if self.mode == Mode::Normal =>
          {
            textarea.start_selection();
            return self.change_mode(Mode::Operator(op));
          },
          Input { key: Key::Char(op @ ('>' | '<')), ctrl: false, .. }
            if self.mode == Mode::Normal =>
          {
            textarea.start_selection();
            return self.change_mode(Mode::Operator(op));
          },
          Input { key: Key::Char('>'), ctrl: false, .. } if self.mode.is_visual() => {
            self.remember_visual(textarea);
            let n = self.take_count();
            let (start, end) = selection_rows(textarea, self.visual_line_anchor, self.mode, false);
            textarea.cancel_selection();
            indent_rows(textarea, start, end, n);
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('<'), ctrl: false, .. } if self.mode.is_visual() => {
            self.remember_visual(textarea);
            let n = self.take_count();
            let (start, end) = selection_rows(textarea, self.visual_line_anchor, self.mode, false);
            textarea.cancel_selection();
            dedent_rows(textarea, start, end, n);
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('y'), ctrl: false, .. } if self.mode.is_visual() => {
            self.remember_visual(textarea);
            let restore = textarea.cursor();
            if self.mode == Mode::VisualLine {
              select_visual_line_for_op(textarea, self.visual_line_anchor);
              extend_selection_to_include_newline(textarea);
            } else {
              include_last_char_if_forward_selection(textarea);
            }
            textarea.copy();
            if self.mode == Mode::VisualLine {
              ensure_trailing_newline(textarea);
              jump_cursor(textarea, restore.0, 0);
            }
            self.send_copy_action_with_text(textarea.yank_text());
            return self.change_mode(Mode::Normal);
          },
          Input { key: Key::Char('d'), ctrl: false, .. } if self.mode.is_visual() => {
            self.remember_visual(textarea);
            if self.mode == Mode::VisualLine {
              select_visual_line_for_op(textarea, self.visual_line_anchor);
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
            self.remember_visual(textarea);
            if self.mode == Mode::VisualLine {
              select_visual_line_for_op(textarea, self.visual_line_anchor);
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
            return self.enter_insert(InsertKind::ChangeLines { count: 1 });
          },
          Input { key: Key::Esc, .. } => {
            self.remember_visual(textarea);
            textarea.cancel_selection();
            return self.change_mode(Mode::Normal);
          },
          input => {
            self.pending = input.clone();
            return Transition::Pending(input);
          },
        }

        if self.mode == Mode::VisualLine {
          select_visual_line_at(textarea, self.visual_line_anchor, textarea.cursor().1);
        }
        if self.mode.is_visual() {
          self.remember_visual(textarea);
        }

        self.finish_operator(textarea, linewise_op, shift_repeat)
      },
      Mode::Insert => {
        match input {
          Input { key: Key::Esc, .. } | Input { key: Key::Char('c'), ctrl: true, .. } => {
            leave_insert_cursor(textarea);
            self.change_mode(Mode::Normal)
          },
          Input { key: Key::Char('w'), ctrl: true, alt: false, .. } => {
            textarea.delete_word();
            self.record_insert_pop_word();
            self.change_mode(Mode::Insert)
          },
          Input { key: Key::Char(c), ctrl: false, alt: false, .. } => {
            textarea.input(input);
            self.record_insert_char(c);
            self.change_mode(Mode::Insert)
          },
          Input { key: Key::Enter, .. } => {
            textarea.input(input);
            self.record_insert_char('\n');
            self.change_mode(Mode::Insert)
          },
          Input { key: Key::Backspace, .. } => {
            textarea.input(input);
            self.record_insert_pop();
            self.change_mode(Mode::Insert)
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

  fn enter() -> Input {
    Input { key: Key::Enter, ctrl: false, alt: false, shift: false }
  }

  fn ctrl(c: char) -> Input {
    Input { key: Key::Char(c), ctrl: true, alt: false, shift: false }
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
    assert_eq!(textarea.cursor(), (0, 0));
    assert_eq!(textarea.selection_range(), Some(((0, 0), (0, 5))));
  }

  #[test]
  fn visual_line_parks_the_cursor_at_column_zero() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select a_very_long_column_name from t"]);
    textarea.move_cursor(CursorMove::Jump(0, 10));
    apply(&mut vim, &mut textarea, 'V');
    assert_eq!(vim.mode, Mode::VisualLine);
    assert_eq!(textarea.cursor(), (0, 0));
  }

  #[test]
  fn visual_line_keeps_column_zero_when_extending_down() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["short", "much longer line"]);
    apply(&mut vim, &mut textarea, 'V');
    apply(&mut vim, &mut textarea, 'j');
    assert_eq!(vim.mode, Mode::VisualLine);
    assert_eq!(textarea.cursor(), (1, 0));
    assert_eq!(vim.visual_line_row_range(textarea.cursor().0), (0, 1));
  }

  #[test]
  fn visual_line_dollar_moves_to_end_of_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select a_very_long_column_name from t"]);
    apply(&mut vim, &mut textarea, 'V');
    apply(&mut vim, &mut textarea, '$');
    assert_eq!(textarea.cursor(), (0, textarea.lines()[0].chars().count()));
  }

  #[test]
  fn visual_line_keeps_whole_lines_when_moving_to_a_longer_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["short", "much longer line"]);
    apply(&mut vim, &mut textarea, 'V');
    apply(&mut vim, &mut textarea, 'j');
    apply(&mut vim, &mut textarea, 'y');
    assert_eq!(textarea.yank_text(), "short\nmuch longer line\n");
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

  #[test]
  fn percent_jumps_to_matching_paren() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["count(id)"]);
    textarea.move_cursor(CursorMove::Jump(0, 5));
    apply(&mut vim, &mut textarea, '%');
    assert_eq!(textarea.cursor(), (0, 8));
    apply(&mut vim, &mut textarea, '%');
    assert_eq!(textarea.cursor(), (0, 5));
  }

  #[test]
  fn percent_unmatched_is_a_noop() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["count(id"]);
    textarea.move_cursor(CursorMove::Jump(0, 5));
    apply(&mut vim, &mut textarea, '%');
    assert_eq!(textarea.cursor(), (0, 5));
  }

  #[test]
  fn percent_skips_parens_inside_quotes() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["foo('a(b)')"]);
    textarea.move_cursor(CursorMove::Jump(0, 6));
    apply(&mut vim, &mut textarea, '%');
    assert_eq!(textarea.cursor(), (0, 6));
  }

  #[test]
  fn paragraph_forward_lands_on_the_next_block() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea =
      TextArea::from(["with cte as (", "  select 1", ")", "", "select * from cte"]);
    apply(&mut vim, &mut textarea, '}');
    assert_eq!(textarea.cursor().0, 4);
  }

  #[test]
  fn join_inserts_one_space() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1,", "foo"]);
    apply(&mut vim, &mut textarea, 'J');
    assert_eq!(textarea.lines(), &["select 1, foo"]);
  }

  #[test]
  fn visual_join_joins_a_three_line_selection() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["a", "b", "c"]);
    apply_keys(&mut vim, &mut textarea, "VjjJ");
    assert_eq!(textarea.lines(), &["a b c"]);
  }

  #[test]
  fn indent_and_dedent_use_two_spaces() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1"]);
    textarea.set_tab_length(2);
    apply_keys(&mut vim, &mut textarea, ">>");
    assert_eq!(textarea.lines(), &["  select 1"]);
    apply_keys(&mut vim, &mut textarea, "<<");
    assert_eq!(textarea.lines(), &["select 1"]);
  }

  #[test]
  fn counted_indent_repeats_on_the_current_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1"]);
    textarea.set_tab_length(2);
    apply_keys(&mut vim, &mut textarea, "2>>");
    assert_eq!(textarea.lines(), &["    select 1"]);
  }

  #[test]
  fn gcc_toggles_sql_comments_and_skips_blank_lines() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1"]);
    apply_keys(&mut vim, &mut textarea, "gcc");
    assert_eq!(vim.mode, Mode::Normal);
    assert_eq!(textarea.lines(), &["-- select 1"]);
    apply_keys(&mut vim, &mut textarea, "gcc");
    assert_eq!(textarea.lines(), &["select 1"]);

    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1", "", "select 2"]);
    textarea.move_cursor(CursorMove::Jump(1, 0));
    apply_keys(&mut vim, &mut textarea, "gcc");
    assert_eq!(textarea.lines(), &["select 1", "", "select 2"]);
  }

  #[test]
  fn visual_line_gc_comments_selected_rows() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1;", "select 2;"]);
    apply_keys(&mut vim, &mut textarea, "Vjg");
    apply(&mut vim, &mut textarea, 'c');
    assert_eq!(vim.mode, Mode::Normal);
    assert_eq!(textarea.lines(), &["-- select 1;", "-- select 2;"]);
  }

  #[test]
  fn cc_still_changes_the_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1"]);
    apply_keys(&mut vim, &mut textarea, "cc");
    assert_eq!(vim.mode, Mode::Insert);
    assert_eq!(textarea.lines(), &[""]);
  }

  #[test]
  fn find_pending_captures_colon_from_the_app_keymap() {
    let mut vim = Vim::new(Mode::Normal);
    assert!(!vim.captures_app_char(':'));
    let mut textarea = TextArea::from(["id: uuid"]);
    apply(&mut vim, &mut textarea, 'f');
    assert!(vim.captures_app_char(':'), "f: must find a colon, not open Commands");
    apply(&mut vim, &mut textarea, ':');
    assert_eq!(textarea.cursor(), (0, 2));
    assert!(!vim.captures_app_char(':'));
  }

  #[test]
  fn find_char_repeat_and_reverse() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["a, b, c"]);
    apply_keys(&mut vim, &mut textarea, "f,");
    assert_eq!(textarea.cursor(), (0, 1));
    apply(&mut vim, &mut textarea, ';');
    assert_eq!(textarea.cursor(), (0, 4));
    apply(&mut vim, &mut textarea, ',');
    assert_eq!(textarea.cursor(), (0, 1));
  }

  #[test]
  fn dd_then_dot_repeats_the_line_delete() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["a", "b", "c"]);
    apply_keys(&mut vim, &mut textarea, "dd");
    assert_eq!(textarea.lines(), &["b", "c"]);
    apply(&mut vim, &mut textarea, '.');
    assert_eq!(textarea.lines(), &["c"]);
    assert_eq!(vim.mode, Mode::Normal);
  }

  #[test]
  fn counted_dot_replaces_the_stored_delete_count() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["a", "b", "c", "d"]);
    apply_keys(&mut vim, &mut textarea, "dd");
    assert_eq!(textarea.lines(), &["b", "c", "d"]);
    apply_keys(&mut vim, &mut textarea, "2.");
    assert_eq!(textarea.lines(), &["d"]);
  }

  #[test]
  fn indent_then_dot_repeats_on_the_current_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1"]);
    textarea.set_tab_length(2);
    apply_keys(&mut vim, &mut textarea, ">>");
    apply(&mut vim, &mut textarea, '.');
    assert_eq!(textarea.lines(), &["    select 1"]);
  }

  #[test]
  fn gcc_then_dot_toggles_the_current_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1", "select 2"]);
    apply_keys(&mut vim, &mut textarea, "gcc");
    apply(&mut vim, &mut textarea, 'j');
    apply(&mut vim, &mut textarea, '.');
    assert_eq!(textarea.lines(), &["-- select 1", "-- select 2"]);
  }

  #[test]
  fn word_motion_hops_a_qualified_name() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select schema.table from t"]);
    apply(&mut vim, &mut textarea, 'W');
    assert_eq!(textarea.cursor(), (0, 7));
    apply(&mut vim, &mut textarea, 'W');
    assert_eq!(textarea.cursor(), (0, 20));
  }

  #[test]
  fn visual_o_swaps_the_cursor_to_the_other_end() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["a", "b", "c"]);
    apply_keys(&mut vim, &mut textarea, "Vj");
    assert_eq!(vim.mode, Mode::VisualLine);
    assert_eq!(textarea.cursor().0, 1);
    apply(&mut vim, &mut textarea, 'o');
    assert_eq!(vim.mode, Mode::VisualLine);
    assert_eq!(textarea.cursor().0, 0);
    assert_eq!(textarea.selection_range(), Some(((0, 0), (1, 1))));
  }

  #[test]
  fn gv_restores_the_last_visual_line_selection() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1;", "select 2;"]);
    apply_keys(&mut vim, &mut textarea, "Vjy");
    assert_eq!(vim.mode, Mode::Normal);
    apply_keys(&mut vim, &mut textarea, "gv");
    assert_eq!(vim.mode, Mode::VisualLine);
    assert_eq!(textarea.cursor().1, 0);
    assert_eq!(vim.visual_line_row_range(textarea.cursor().0), (0, 1));
  }

  #[test]
  fn insert_ctrl_w_deletes_the_word_before_the_cursor() {
    let mut vim = Vim::new(Mode::Insert);
    let mut textarea = TextArea::from(["select foo"]);
    textarea.move_cursor(CursorMove::End);
    vim.transition(ctrl('w'), &mut textarea);
    assert_eq!(vim.mode, Mode::Insert);
    assert_eq!(textarea.lines(), &["select "]);
  }

  #[test]
  fn normal_o_still_opens_a_line_below() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1"]);
    apply(&mut vim, &mut textarea, 'o');
    assert_eq!(vim.mode, Mode::Insert);
    assert_eq!(textarea.lines(), &["select 1", ""]);
  }

  #[test]
  fn insert_then_dot_repeats_typed_text() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["ab"]);
    apply(&mut vim, &mut textarea, 'i');
    apply(&mut vim, &mut textarea, 'x');
    vim.transition(esc(), &mut textarea);
    assert_eq!(textarea.lines(), &["xab"]);
    apply(&mut vim, &mut textarea, '.');
    assert_eq!(vim.mode, Mode::Normal);
    assert_eq!(textarea.lines(), &["xxab"]);
  }

  #[test]
  fn counted_dot_repeats_inserted_text() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["ab"]);
    apply(&mut vim, &mut textarea, 'i');
    apply(&mut vim, &mut textarea, 'x');
    vim.transition(esc(), &mut textarea);
    apply_keys(&mut vim, &mut textarea, "2.");
    assert_eq!(textarea.lines(), &["xxxab"]);
  }

  #[test]
  fn substitute_then_dot_repeats_on_the_next_char() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["abc"]);
    apply(&mut vim, &mut textarea, 's');
    apply(&mut vim, &mut textarea, 'z');
    vim.transition(esc(), &mut textarea);
    assert_eq!(textarea.lines(), &["zbc"]);
    apply(&mut vim, &mut textarea, 'l');
    apply(&mut vim, &mut textarea, '.');
    assert_eq!(textarea.lines(), &["zzc"]);
  }

  #[test]
  fn cc_then_dot_changes_the_current_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1", "select 2"]);
    apply_keys(&mut vim, &mut textarea, "cc");
    apply_keys(&mut vim, &mut textarea, "foo");
    vim.transition(esc(), &mut textarea);
    assert_eq!(textarea.lines(), &["foo", "select 2"]);
    apply(&mut vim, &mut textarea, 'j');
    apply(&mut vim, &mut textarea, '.');
    assert_eq!(textarea.lines(), &["foo", "foo"]);
  }

  #[test]
  fn open_line_then_dot_opens_another_line() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["ab"]);
    apply(&mut vim, &mut textarea, 'o');
    apply(&mut vim, &mut textarea, 'x');
    vim.transition(esc(), &mut textarea);
    assert_eq!(textarea.lines(), &["ab", "x"]);
    apply(&mut vim, &mut textarea, '.');
    assert_eq!(textarea.lines(), &["ab", "x", "x"]);
  }

  #[test]
  fn insert_then_dd_then_dot_repeats_the_delete() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["a", "b", "c"]);
    apply(&mut vim, &mut textarea, 'i');
    apply(&mut vim, &mut textarea, 'x');
    vim.transition(esc(), &mut textarea);
    apply_keys(&mut vim, &mut textarea, "dd");
    apply(&mut vim, &mut textarea, '.');
    assert_eq!(textarea.lines(), &["c"]);
  }

  #[test]
  fn slash_jumps_to_the_next_literal_match() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo from foo"]);
    apply_keys(&mut vim, &mut textarea, "/foo");
    assert!(vim.is_searching());
    assert_eq!(textarea.cursor(), (0, 7));
    vim.transition(enter(), &mut textarea);
    assert!(!vim.is_searching());
    assert_eq!(textarea.cursor(), (0, 7));
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 16));
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 7));
    apply(&mut vim, &mut textarea, 'N');
    assert_eq!(textarea.cursor(), (0, 16));
  }

  #[test]
  fn slash_esc_restores_origin_and_does_not_store_the_pattern() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo from foo"]);
    apply_keys(&mut vim, &mut textarea, "/foo");
    assert_eq!(textarea.cursor(), (0, 7));
    vim.transition(esc(), &mut textarea);
    assert!(!vim.is_searching());
    assert_eq!(textarea.cursor(), (0, 0));
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 0));
  }

  #[test]
  fn slash_esc_after_enter_keeps_last_pattern() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo from foo"]);
    apply_keys(&mut vim, &mut textarea, "/foo");
    vim.transition(enter(), &mut textarea);
    apply_keys(&mut vim, &mut textarea, "/bar");
    vim.transition(esc(), &mut textarea);
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 16));
  }

  #[test]
  fn empty_slash_enter_repeats_last_pattern() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo from foo"]);
    apply_keys(&mut vim, &mut textarea, "/foo");
    vim.transition(enter(), &mut textarea);
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 16));
    apply(&mut vim, &mut textarea, '/');
    vim.transition(enter(), &mut textarea);
    assert_eq!(textarea.cursor(), (0, 16));
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 7));
  }

  #[test]
  fn empty_slash_enter_without_last_pattern_is_a_noop() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo"]);
    apply(&mut vim, &mut textarea, '/');
    vim.transition(enter(), &mut textarea);
    assert!(!vim.is_searching());
    assert_eq!(textarea.cursor(), (0, 0));
    assert_eq!(textarea.lines(), &["select foo"]);
  }

  #[test]
  fn search_is_literal_and_smartcase() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select FOO from foo"]);
    apply_keys(&mut vim, &mut textarea, "/foo");
    vim.transition(enter(), &mut textarea);
    assert_eq!(textarea.cursor(), (0, 7));
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 16));

    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select FOO from foo"]);
    apply_keys(&mut vim, &mut textarea, "/FOO");
    vim.transition(enter(), &mut textarea);
    assert_eq!(textarea.cursor(), (0, 7));
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 7));
  }

  #[test]
  fn counted_n_skips_matches() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["foo foo foo"]);
    apply_keys(&mut vim, &mut textarea, "/foo");
    vim.transition(enter(), &mut textarea);
    assert_eq!(textarea.cursor(), (0, 0));
    apply_keys(&mut vim, &mut textarea, "3n");
    assert_eq!(textarea.cursor(), (0, 0));
    apply_keys(&mut vim, &mut textarea, "2n");
    assert_eq!(textarea.cursor(), (0, 8));
  }

  #[test]
  fn n_without_a_pattern_does_not_insert() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select 1"]);
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(vim.mode, Mode::Normal);
    assert_eq!(textarea.lines(), &["select 1"]);
    assert_eq!(textarea.cursor(), (0, 0));
  }

  #[test]
  fn question_mark_during_search_is_a_pattern_character() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select ? from t"]);
    apply_keys(&mut vim, &mut textarea, "/?");
    assert!(vim.is_searching());
    assert_eq!(vim.search_prompt_text(), Some("?"));
    assert_eq!(textarea.cursor(), (0, 7));
    vim.transition(enter(), &mut textarea);
    assert_eq!(textarea.cursor(), (0, 7));
  }

  #[test]
  fn search_does_not_change_the_buffer() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo"]);
    apply_keys(&mut vim, &mut textarea, "/foo");
    vim.transition(enter(), &mut textarea);
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.lines(), &["select foo"]);
  }

  #[test]
  fn star_jumps_to_next_whole_ident_and_skips_partials() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["user_id, user, user_id"]);
    apply(&mut vim, &mut textarea, '*');
    assert_eq!(textarea.cursor(), (0, 15));
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 0));
    apply(&mut vim, &mut textarea, 'N');
    assert_eq!(textarea.cursor(), (0, 15));
    let spans = vim.search_spans(&textarea);
    assert_eq!(
      spans,
      vec![
        SearchSpan { row: 0, start: 0, end: 7, current: false },
        SearchSpan { row: 0, start: 15, end: 22, current: true },
      ]
    );
  }

  #[test]
  fn hash_stays_unbound() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["user_id user_id"]);
    apply(&mut vim, &mut textarea, '*');
    assert_eq!(textarea.cursor(), (0, 8));
    apply(&mut vim, &mut textarea, '#');
    assert_eq!(vim.mode, Mode::Normal);
    assert_eq!(textarea.cursor(), (0, 8));
    assert_eq!(textarea.lines(), &["user_id user_id"]);
  }

  #[test]
  fn star_on_non_ident_is_a_noop() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["user_id, user"]);
    textarea.move_cursor(CursorMove::Jump(0, 7));
    apply(&mut vim, &mut textarea, '*');
    assert_eq!(textarea.cursor(), (0, 7));
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 7));
  }

  #[test]
  fn counted_star_skips_matches() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["user_id user_id user_id"]);
    apply_keys(&mut vim, &mut textarea, "3*");
    assert_eq!(textarea.cursor(), (0, 0));
  }

  #[test]
  fn slash_still_matches_inside_idents() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["user_id, user"]);
    apply_keys(&mut vim, &mut textarea, "/user");
    vim.transition(enter(), &mut textarea);
    assert_eq!(textarea.cursor(), (0, 0));
    apply(&mut vim, &mut textarea, 'n');
    assert_eq!(textarea.cursor(), (0, 9));
  }

  #[test]
  fn search_spans_mark_the_match_under_the_cursor() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select foo from foo"]);
    apply_keys(&mut vim, &mut textarea, "/foo");
    vim.transition(enter(), &mut textarea);
    assert_eq!(
      vim.search_spans(&textarea),
      vec![
        SearchSpan { row: 0, start: 7, end: 10, current: true },
        SearchSpan { row: 0, start: 16, end: 19, current: false },
      ]
    );
  }

  #[test]
  fn ctrl_b_is_page_up_not_word_back() {
    let mut vim = Vim::new(Mode::Normal);
    let mut textarea = TextArea::from(["select users from t"]);
    textarea.move_cursor(CursorMove::End);
    let mut word_back = textarea.clone();
    apply(&mut vim, &mut word_back, 'b');
    vim.transition(ctrl('b'), &mut textarea);
    assert_ne!(textarea.cursor(), word_back.cursor(), "Ctrl+b must stay PageUp, not Normal `b`");
    assert_eq!(textarea.lines(), &["select users from t"]);
  }
}
