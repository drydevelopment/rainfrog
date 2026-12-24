use std::collections::HashSet;
use std::sync::OnceLock;

use ratatui::{
  buffer::Buffer,
  layout::Rect,
  style::{Modifier, Style},
};

use crate::{database::get_keywords, theme::Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SqlStyle {
  Comment,
  String,
  Number,
  Keyword,
  Other,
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

pub fn classify_sql_line(line: &str, in_block_comment: &mut bool) -> Vec<SqlStyle> {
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

/// Paint keyword / string / comment colors onto already-drawn SQL lines.
pub fn highlight_sql_text(buf: &mut Buffer, inner: Rect, lines: &[String], theme: &Theme) {
  let mut in_block_comment = false;
  let styles: Vec<Vec<SqlStyle>> =
    lines.iter().map(|line| classify_sql_line(line, &mut in_block_comment)).collect();
  for (row, row_styles) in styles.iter().enumerate() {
    let y = inner.y.saturating_add(row as u16);
    if y >= inner.bottom() {
      break;
    }
    let mut char_index = 0usize;
    for x in inner.x..inner.right() {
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
            buf[(x, y)].set_style(Style::default().fg(theme.keyword).add_modifier(Modifier::BOLD));
          },
          SqlStyle::Other => {},
        }
      }
      char_index = char_index.saturating_add(width);
    }
  }
}
