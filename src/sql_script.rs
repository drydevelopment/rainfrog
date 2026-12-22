use sqlparser::{
  dialect::Dialect,
  tokenizer::{Location, Token, Tokenizer, TokenizerError, Whitespace},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptStatement {
  /// Original source, including leading trivia attached to this statement.
  pub source: String,
  /// Inclusive start (row, col), 0-indexed.
  pub start: (usize, usize),
  /// Exclusive end (row, col), 0-indexed.
  pub end: (usize, usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitError {
  pub message: String,
}

impl std::fmt::Display for SplitError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", self.message)
  }
}

impl std::error::Error for SplitError {}

impl From<TokenizerError> for SplitError {
  fn from(value: TokenizerError) -> Self {
    Self { message: value.to_string() }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExecuteChoice {
  pub label: String,
  pub query: String,
  pub current: bool,
  pub buffer: bool,
}

pub fn split_script(sql: &str, dialect: &dyn Dialect) -> Result<Vec<ScriptStatement>, SplitError> {
  if sql.trim().is_empty() {
    return Ok(Vec::new());
  }
  let tokens = Tokenizer::new(dialect, sql).with_unescape(false).tokenize_with_location()?;
  let mut statements = Vec::new();
  let mut segment_start = 0usize;
  for (index, token) in tokens.iter().enumerate() {
    if token.token != Token::SemiColon {
      continue;
    }
    if let Some(statement) = statement_from_segment(sql, &tokens, segment_start, index + 1) {
      statements.push(statement);
    }
    segment_start = index + 1;
  }
  if let Some(statement) = statement_from_segment(sql, &tokens, segment_start, tokens.len()) {
    statements.push(statement);
  }
  Ok(statements)
}

pub fn statement_at(stmts: &[ScriptStatement], cursor: (usize, usize)) -> Option<usize> {
  stmts.iter().position(|stmt| pos_in_range(cursor, stmt.start, stmt.end))
}

pub fn nearest_statement(stmts: &[ScriptStatement], cursor: (usize, usize)) -> Option<usize> {
  if let Some(index) = statement_at(stmts, cursor) {
    return Some(index);
  }
  stmts
    .iter()
    .enumerate()
    .min_by_key(|(_, stmt)| {
      let dist = cursor
        .0
        .abs_diff(stmt.start.0)
        .saturating_mul(10_000)
        .saturating_add(cursor.1.abs_diff(stmt.start.1));
      // On a tie, prefer the statement that follows the caret.
      let follows = u8::from(!pos_ge(stmt.start, cursor));
      (dist, follows)
    })
    .map(|(index, _)| index)
}

pub fn chooser_neighbors(stmts: &[ScriptStatement], cursor: (usize, usize)) -> Vec<usize> {
  let Some(index) = nearest_statement(stmts, cursor) else {
    return Vec::new();
  };
  let mut neighbors = Vec::new();
  if index > 0 {
    neighbors.push(index - 1);
  }
  neighbors.push(index);
  if index + 1 < stmts.len() {
    neighbors.push(index + 1);
  }
  neighbors
}

fn neighbor_choices(stmts: &[ScriptStatement], cursor: (usize, usize)) -> Vec<ExecuteChoice> {
  let current = nearest_statement(stmts, cursor);
  chooser_neighbors(stmts, cursor)
    .into_iter()
    .map(|index| {
      let stmt = &stmts[index];
      ExecuteChoice {
        label: format!(
          "{}     (stmt {}, line {})",
          preview_sql(&stmt.source, 40),
          index + 1,
          stmt.start.0 + 1
        ),
        query: stmt.source.clone(),
        current: current == Some(index),
        buffer: false,
      }
    })
    .collect()
}

pub fn execute_choices(
  stmts: &[ScriptStatement],
  cursor: (usize, usize),
  buffer: &str,
) -> Vec<ExecuteChoice> {
  let mut choices = neighbor_choices(stmts, cursor);
  choices.push(ExecuteChoice {
    label: format!("Entire Buffer ({} statements)", stmts.len()),
    query: buffer.to_owned(),
    current: false,
    buffer: true,
  });
  choices
}

pub fn explain_choices(stmts: &[ScriptStatement], cursor: (usize, usize)) -> Vec<ExecuteChoice> {
  neighbor_choices(stmts, cursor)
}

pub fn preview_sql(sql: &str, max_chars: usize) -> String {
  let first = sql.lines().find(|line| !line.trim().is_empty()).unwrap_or(sql).trim();
  if first.chars().count() <= max_chars {
    return first.to_owned();
  }
  let mut preview: String = first.chars().take(max_chars.saturating_sub(1)).collect();
  preview.push('…');
  preview
}

fn statement_from_segment(
  sql: &str,
  tokens: &[sqlparser::tokenizer::TokenWithSpan],
  start: usize,
  end: usize,
) -> Option<ScriptStatement> {
  let segment = &tokens[start..end];
  let has_real_content =
    segment.iter().any(|token| !is_trivia(&token.token) && token.token != Token::SemiColon);
  if !has_real_content {
    return None;
  }
  let first_content = segment.iter().position(|token| !is_trivia(&token.token))?;
  let last_content =
    segment.iter().rposition(|token| !is_trivia(&token.token)).unwrap_or(first_content);
  let attach_from = attached_trivia_start(sql, segment, first_content);
  let first_token = &segment[attach_from];
  let mut last_token = &segment[last_content];
  if matches!(last_token.token, Token::SemiColon) {
    let mut index = end;
    while index < tokens.len() && is_space_or_tab(&tokens[index].token) {
      index += 1;
    }
    if index < tokens.len()
      && is_comment(&tokens[index].token)
      && tokens[index].span.start.line == last_token.span.start.line
    {
      last_token = &tokens[index];
    }
  }
  let start_loc = first_token.span.start;
  let end_loc = last_token.span.end;
  let start_offset = location_to_offset(sql, start_loc);
  let end_offset = location_to_offset(sql, end_loc).max(start_offset);
  let source = sql[start_offset..end_offset.min(sql.len())].to_owned();
  if source.trim().is_empty() {
    return None;
  }
  Some(ScriptStatement { source, start: location_to_pos(start_loc), end: location_to_pos(end_loc) })
}

fn attached_trivia_start(
  sql: &str,
  segment: &[sqlparser::tokenizer::TokenWithSpan],
  first_content: usize,
) -> usize {
  let mut start = first_content;
  while start > 0 && is_space_or_tab(&segment[start - 1].token) {
    start -= 1;
  }
  loop {
    if start == 0 {
      break;
    }
    let mut index = start;
    while index > 0 && is_space_or_tab(&segment[index - 1].token) {
      index -= 1;
    }
    if index == 0 {
      break;
    }
    let prev = &segment[index - 1];
    if is_comment(&prev.token) {
      // Trailing comments after `select 1; -- note` stay with the previous
      // statement. Only line-leading comments attach here.
      if !comment_is_line_leading(sql, prev.span.start) {
        break;
      }
      // sqlparser single-line comments include their trailing newline, so
      // `-- prepare\nselect` has no separate Newline token between them.
      start = index - 1;
      while start > 0 && is_space_or_tab(&segment[start - 1].token) {
        start -= 1;
      }
      continue;
    }
    if is_newline(&prev.token) {
      index -= 1;
      while index > 0 && is_space_or_tab(&segment[index - 1].token) {
        index -= 1;
      }
      if index == 0 {
        break;
      }
      if is_newline(&segment[index - 1].token) {
        break;
      }
      if is_comment(&segment[index - 1].token) {
        if comment_consumed_newline(&segment[index - 1].token) {
          // Comment already ended the line; this extra Newline is a blank line.
          break;
        }
        if !comment_is_line_leading(sql, segment[index - 1].span.start) {
          break;
        }
        start = index - 1;
        while start > 0 && is_space_or_tab(&segment[start - 1].token) {
          start -= 1;
        }
        continue;
      }
    }
    break;
  }
  start
}

fn is_trivia(token: &Token) -> bool {
  matches!(token, Token::Whitespace(_) | Token::EOF)
}

fn is_comment(token: &Token) -> bool {
  matches!(
    token,
    Token::Whitespace(Whitespace::SingleLineComment { .. } | Whitespace::MultiLineComment(_))
  )
}

fn is_space_or_tab(token: &Token) -> bool {
  matches!(token, Token::Whitespace(Whitespace::Space | Whitespace::Tab))
}

fn is_newline(token: &Token) -> bool {
  matches!(token, Token::Whitespace(Whitespace::Newline))
}

fn comment_consumed_newline(token: &Token) -> bool {
  match token {
    Token::Whitespace(Whitespace::SingleLineComment { comment, .. })
    | Token::Whitespace(Whitespace::MultiLineComment(comment)) => {
      comment.ends_with('\n') || comment.ends_with('\r')
    },
    _ => false,
  }
}

fn comment_is_line_leading(sql: &str, loc: Location) -> bool {
  let offset = location_to_offset(sql, loc);
  let line_start = sql[..offset].rfind('\n').map(|index| index + 1).unwrap_or(0);
  sql[line_start..offset].chars().all(|ch| ch == ' ' || ch == '\t')
}

fn location_to_pos(loc: Location) -> (usize, usize) {
  (loc.line.saturating_sub(1) as usize, loc.column.saturating_sub(1) as usize)
}

fn location_to_offset(sql: &str, loc: Location) -> usize {
  if loc.line == 0 && loc.column == 0 {
    return 0;
  }
  let target_line = loc.line.saturating_sub(1) as usize;
  let target_col = loc.column.saturating_sub(1) as usize;
  let mut line = 0usize;
  let mut col = 0usize;
  for (index, ch) in sql.char_indices() {
    if line == target_line && col == target_col {
      return index;
    }
    if ch == '\n' {
      line += 1;
      col = 0;
    } else {
      col += 1;
    }
  }
  sql.len()
}

fn pos_in_range(cursor: (usize, usize), start: (usize, usize), end: (usize, usize)) -> bool {
  pos_ge(cursor, start) && pos_lt(cursor, end)
}

fn pos_ge(left: (usize, usize), right: (usize, usize)) -> bool {
  left.0 > right.0 || (left.0 == right.0 && left.1 >= right.1)
}

fn pos_lt(left: (usize, usize), right: (usize, usize)) -> bool {
  left.0 < right.0 || (left.0 == right.0 && left.1 < right.1)
}

#[cfg(test)]
mod tests {
  use sqlparser::dialect::{GenericDialect, PostgreSqlDialect};

  use super::*;

  fn split_pg(sql: &str) -> Vec<ScriptStatement> {
    split_script(sql, &PostgreSqlDialect {}).unwrap()
  }

  fn sources(stmts: &[ScriptStatement]) -> Vec<&str> {
    stmts.iter().map(|stmt| stmt.source.as_str()).collect()
  }

  #[test]
  fn splits_two_selects() {
    let stmts = split_pg("select 1;\nselect 2;");
    assert_eq!(sources(&stmts), ["select 1;", "select 2;"]);
    assert_eq!(statement_at(&stmts, (0, 0)), Some(0));
    assert_eq!(statement_at(&stmts, (1, 0)), Some(1));
  }

  #[test]
  fn quoted_semicolon_does_not_split() {
    let stmts = split_pg("select ';';\nselect 2;");
    assert_eq!(stmts.len(), 2);
    assert!(stmts[0].source.contains("';'"));
    assert_eq!(stmts[1].source.trim(), "select 2;");
  }

  #[test]
  fn line_comment_semicolon_does_not_split() {
    let stmts = split_pg("select 1; -- comment; still comment\nselect 2;");
    assert_eq!(stmts.len(), 2);
    assert!(stmts[0].source.contains("select 1;"));
    assert_eq!(stmts[1].source.trim(), "select 2;");
  }

  #[test]
  fn postgres_dollar_quotes_do_not_split() {
    let stmts = split_pg("select $$;$$;\nselect 2;");
    assert_eq!(stmts.len(), 2);
    assert!(stmts[0].source.contains("$$;$$"));
  }

  #[test]
  fn caret_on_blank_line_between_statements_is_outside() {
    let sql = "select 1;\n\nselect 2;";
    let stmts = split_pg(sql);
    assert_eq!(stmts.len(), 2);
    assert_eq!(statement_at(&stmts, (1, 0)), None);
    assert_eq!(nearest_statement(&stmts, (1, 0)), Some(1));
  }

  #[test]
  fn single_statement_without_trailing_semicolon() {
    let stmts = split_pg("select 1");
    assert_eq!(sources(&stmts), ["select 1"]);
    assert_eq!(statement_at(&stmts, (0, 3)), Some(0));
  }

  #[test]
  fn empty_statements_are_dropped() {
    let stmts = split_pg("select 1;;;select 2;");
    assert_eq!(stmts.len(), 2);
  }

  #[test]
  fn attached_comment_belongs_to_the_following_statement() {
    let stmts = split_pg("-- prepare\nselect 1;");
    assert_eq!(stmts.len(), 1);
    assert!(stmts[0].source.starts_with("-- prepare"));
    assert_eq!(statement_at(&stmts, (0, 0)), Some(0));
  }

  #[test]
  fn unattached_comment_after_a_blank_line_is_outside() {
    let sql = "-- leftover\n\nselect 1;\nselect 2;";
    let stmts = split_pg(sql);
    assert_eq!(stmts.len(), 2);
    assert_eq!(statement_at(&stmts, (0, 0)), None);
    assert!(!stmts[0].source.contains("leftover"));
  }

  #[test]
  fn stacked_attached_comments_belong_to_the_following_statement() {
    let stmts = split_pg("-- one\n-- two\nselect 1;");
    assert_eq!(stmts.len(), 1);
    assert!(stmts[0].source.starts_with("-- one"));
    assert!(stmts[0].source.contains("-- two"));
  }

  #[test]
  fn blank_line_between_comments_keeps_only_the_attached_one() {
    let stmts = split_pg("-- leftover\n\n-- prepare\nselect 1;");
    assert_eq!(stmts.len(), 1);
    assert!(stmts[0].source.starts_with("-- prepare"));
    assert!(!stmts[0].source.contains("leftover"));
    assert_eq!(statement_at(&stmts, (0, 0)), None);
  }

  #[test]
  fn generic_dialect_still_splits_on_semicolons() {
    let stmts = split_script("select 1; select 2;", &GenericDialect {}).unwrap();
    assert_eq!(stmts.len(), 2);
  }

  #[test]
  fn execute_choices_include_neighbors_and_buffer() {
    let sql = "select 1;\nselect 2;\nselect 3;";
    let stmts = split_pg(sql);
    let choices = execute_choices(&stmts, (1, 0), sql);
    assert_eq!(choices.len(), 4);
    assert!(choices[1].current);
    assert!(choices.last().unwrap().buffer);
    assert!(choices.last().unwrap().label.contains("3 statements"));
  }

  #[test]
  fn explain_choices_omit_entire_buffer() {
    let sql = "select 1;\nselect 2;\nselect 3;";
    let stmts = split_pg(sql);
    let choices = explain_choices(&stmts, (1, 0));
    assert_eq!(choices.len(), 3);
    assert!(choices.iter().all(|choice| !choice.buffer));
    assert!(choices[1].current);
  }
}
