use std::collections::{HashMap, HashSet};
use std::ops::Range;

use sqlparser::{
  dialect::Dialect,
  tokenizer::{Token, TokenWithSpan, Tokenizer, Whitespace, Word},
};

use crate::{action::Action, cli::Driver, database::get_dialect};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placeholder {
  pub label: String,
  pub span: Range<usize>,
}

pub fn find_placeholders(sql: &str, driver: Driver) -> Vec<Placeholder> {
  let dialect = get_dialect(driver);
  find_placeholders_with_dialect(sql, driver, dialect.as_ref())
}

fn find_placeholders_with_dialect(
  sql: &str,
  driver: Driver,
  dialect: &dyn Dialect,
) -> Vec<Placeholder> {
  let tokens = match Tokenizer::new(dialect, sql).with_unescape(false).tokenize_with_location() {
    Ok(tokens) => tokens,
    Err(_) => return Vec::new(),
  };
  let mut placeholders = Vec::new();
  let mut question_index = 0usize;
  let mut index = 0usize;
  while index < tokens.len() {
    let token = &tokens[index];
    if is_skipped(&token.token) {
      index += 1;
      continue;
    }
    if let Token::Placeholder(text) = &token.token {
      if allows_dollar_n(driver) && is_dollar_n(text) {
        placeholders.push(Placeholder { label: text.clone(), span: token_span(sql, token) });
      } else if allows_question(driver) && text == "?" {
        question_index += 1;
        placeholders
          .push(Placeholder { label: format!("?{question_index}"), span: token_span(sql, token) });
      }
      index += 1;
      continue;
    }
    if matches!(token.token, Token::Colon)
      && let Some(word_token) = tokens.get(index + 1)
      && let Token::Word(word) = &word_token.token
      && is_named_parameter(word)
    {
      let start = location_to_offset(sql, token.span.start);
      let end = (location_to_offset(sql, word_token.span.start) + word.value.len()).min(sql.len());
      placeholders
        .push(Placeholder { label: format!(":{}", word.value), span: start..end.max(start) });
      index += 2;
      continue;
    }
    index += 1;
  }
  placeholders
}

pub fn parameter_fields(placeholders: &[Placeholder]) -> Vec<String> {
  let mut seen = HashSet::new();
  let mut fields = Vec::new();
  for placeholder in placeholders {
    if seen.insert(placeholder.label.clone()) {
      fields.push(placeholder.label.clone());
    }
  }
  fields
}

pub fn substitute(
  sql: &str,
  placeholders: &[Placeholder],
  values: &HashMap<String, String>,
) -> String {
  let mut out = sql.to_owned();
  let mut ordered: Vec<&Placeholder> = placeholders.iter().collect();
  ordered.sort_by_key(|placeholder| std::cmp::Reverse(placeholder.span.start));
  for placeholder in ordered {
    let Some(value) = values.get(&placeholder.label) else {
      continue;
    };
    if placeholder.span.end <= out.len() && placeholder.span.start <= placeholder.span.end {
      out.replace_range(placeholder.span.clone(), value);
    }
  }
  out
}

pub fn action_for_single_query(lines: Vec<String>, bypass: bool, driver: Driver) -> Action {
  let sql = lines.join("\n");
  if find_placeholders(&sql, driver).is_empty() {
    Action::Query(lines, false, bypass)
  } else {
    Action::ShowParameters { sql: lines, bypass, script: false }
  }
}

fn allows_dollar_n(driver: Driver) -> bool {
  matches!(driver, Driver::Postgres)
}

fn allows_question(driver: Driver) -> bool {
  match driver {
    Driver::MySql | Driver::Sqlite => true,
    #[cfg(feature = "duckdb")]
    Driver::DuckDb => true,
    _ => false,
  }
}

fn is_dollar_n(text: &str) -> bool {
  let mut chars = text.chars();
  if chars.next() != Some('$') {
    return false;
  }
  let rest: String = chars.collect();
  let mut digits = rest.chars();
  matches!(digits.next(), Some('1'..='9')) && digits.all(|ch| ch.is_ascii_digit())
}

fn is_named_parameter(word: &Word) -> bool {
  word.quote_style.is_none() && is_ident(&word.value)
}

fn is_ident(value: &str) -> bool {
  let mut chars = value.chars();
  match chars.next() {
    Some(first) if first.is_ascii_alphabetic() || first == '_' => {
      chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    },
    _ => false,
  }
}

fn is_skipped(token: &Token) -> bool {
  is_string_literal(token)
    || is_comment(token)
    || matches!(token, Token::Word(word) if word.quote_style.is_some())
}

fn is_comment(token: &Token) -> bool {
  matches!(
    token,
    Token::Whitespace(Whitespace::SingleLineComment { .. } | Whitespace::MultiLineComment(_))
  )
}

fn is_string_literal(token: &Token) -> bool {
  matches!(
    token,
    Token::SingleQuotedString(_)
      | Token::DoubleQuotedString(_)
      | Token::TripleSingleQuotedString(_)
      | Token::TripleDoubleQuotedString(_)
      | Token::DollarQuotedString(_)
      | Token::SingleQuotedByteStringLiteral(_)
      | Token::DoubleQuotedByteStringLiteral(_)
      | Token::TripleSingleQuotedByteStringLiteral(_)
      | Token::TripleDoubleQuotedByteStringLiteral(_)
      | Token::SingleQuotedRawStringLiteral(_)
      | Token::DoubleQuotedRawStringLiteral(_)
      | Token::TripleSingleQuotedRawStringLiteral(_)
      | Token::TripleDoubleQuotedRawStringLiteral(_)
      | Token::NationalStringLiteral(_)
      | Token::EscapedStringLiteral(_)
      | Token::UnicodeStringLiteral(_)
      | Token::HexStringLiteral(_)
  )
}

fn token_span(sql: &str, token: &TokenWithSpan) -> Range<usize> {
  let start = location_to_offset(sql, token.span.start);
  let rendered = token.token.to_string();
  let end = start.saturating_add(rendered.len()).min(sql.len());
  start..end.max(start)
}

fn location_to_offset(sql: &str, loc: sqlparser::tokenizer::Location) -> usize {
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

#[cfg(test)]
mod tests {
  use super::*;

  fn labels(sql: &str, driver: Driver) -> Vec<String> {
    find_placeholders(sql, driver).into_iter().map(|placeholder| placeholder.label).collect()
  }

  fn fields(sql: &str, driver: Driver) -> Vec<String> {
    parameter_fields(&find_placeholders(sql, driver))
  }

  fn fill(sql: &str, driver: Driver, pairs: &[(&str, &str)]) -> String {
    let placeholders = find_placeholders(sql, driver);
    let values: HashMap<String, String> =
      pairs.iter().map(|(label, value)| ((*label).to_owned(), (*value).to_owned())).collect();
    substitute(sql, &placeholders, &values)
  }

  #[test]
  fn postgres_dollar_n_is_a_parameter() {
    assert_eq!(labels("select $1::int", Driver::Postgres), ["$1"]);
    assert_eq!(fields("select $1, $1", Driver::Postgres), ["$1"]);
  }

  #[test]
  fn postgres_question_is_not_a_parameter() {
    assert!(labels("select col ? 'key' from t", Driver::Postgres).is_empty());
    assert!(labels("select col ?| array['a'] from t", Driver::Postgres).is_empty());
  }

  #[test]
  fn mysql_question_is_positional() {
    assert_eq!(labels("select * from t where a = ? and b = ?", Driver::MySql), ["?1", "?2"]);
    assert_eq!(fields("select * from t where a = ? and b = ?", Driver::MySql), ["?1", "?2"]);
  }

  #[test]
  fn jdbc_style_question_n_is_ignored() {
    assert!(labels("select * from t where a = ?1", Driver::MySql).is_empty());
    assert!(labels("select $1", Driver::MySql).is_empty());
  }

  #[test]
  fn named_colon_is_one_field() {
    assert_eq!(fields("select :id, :id from t", Driver::Postgres), [":id"]);
    assert_eq!(labels("select :id, :id from t", Driver::Postgres), [":id", ":id"]);
  }

  #[test]
  fn colon_cast_and_spaced_name_are_not_parameters() {
    assert!(labels("select 1::int", Driver::Postgres).is_empty());
    assert!(labels("select : id", Driver::Postgres).is_empty());
  }

  #[test]
  fn strings_and_comments_are_skipped() {
    assert!(labels("select '$1' -- $2\n from t", Driver::Postgres).is_empty());
    assert!(labels("select /* $1 */ 1", Driver::Postgres).is_empty());
    assert!(labels("select \"$1\"", Driver::Postgres).is_empty());
  }

  #[test]
  fn dollar_quoted_body_is_not_a_parameter() {
    assert!(labels("select $tag$ $1 $tag$", Driver::Postgres).is_empty());
  }

  #[test]
  fn dollar_zero_and_body_are_not_parameters() {
    assert!(labels("select $0, $body", Driver::Postgres).is_empty());
  }

  #[test]
  fn substitute_does_not_eat_dollar_ten() {
    let sql = "select $1, $10";
    assert_eq!(labels(sql, Driver::Postgres), ["$1", "$10"]);
    assert_eq!(fill(sql, Driver::Postgres, &[("$1", "a"), ("$10", "b")]), "select a, b");
  }

  #[test]
  fn substitute_inserts_fragments_as_typed() {
    assert_eq!(fill("select $1", Driver::Postgres, &[("$1", "'text'")]), "select 'text'");
    assert_eq!(fill("select $1", Driver::Postgres, &[("$1", "NULL")]), "select NULL");
    assert_eq!(fill("select $1", Driver::Postgres, &[("$1", "now()")]), "select now()");
  }

  #[test]
  fn tokenize_error_yields_no_placeholders() {
    assert!(find_placeholders("select $unterminated$", Driver::Postgres).is_empty());
  }

  #[test]
  fn action_for_single_query_prompts_on_postgres_dollar() {
    let action = action_for_single_query(vec!["select $1".into()], false, Driver::Postgres);
    assert!(matches!(action, Action::ShowParameters { bypass: false, script: false, .. }));
  }

  #[test]
  fn action_for_single_query_runs_plain_sql() {
    let action = action_for_single_query(vec!["select 1".into()], true, Driver::Postgres);
    assert_eq!(action, Action::Query(vec!["select 1".into()], false, true));
  }

  #[test]
  fn action_for_single_query_does_not_prompt_on_postgres_jsonb() {
    let action = action_for_single_query(vec!["select col ? 'k'".into()], false, Driver::Postgres);
    assert!(matches!(action, Action::Query(..)));
  }

  #[cfg(feature = "oracle")]
  #[test]
  fn oracle_uses_named_not_question() {
    assert_eq!(labels("select :id from t where x = ?", Driver::Oracle), [":id"]);
  }

  #[cfg(feature = "duckdb")]
  #[test]
  fn duckdb_uses_question() {
    assert_eq!(labels("select ?", Driver::DuckDb), ["?1"]);
  }
}
