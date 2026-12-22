use sqlparser::{ast::Statement, parser::Parser};

use crate::{
  cli::Driver,
  database::{get_dialect, has_analyze_option},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplainWrap {
  Sql(String),
  Unsupported(&'static str),
}

pub fn wrap_explain(sql: &str, driver: Driver, analyze: bool) -> ExplainWrap {
  match driver {
    #[cfg(feature = "oracle")]
    Driver::Oracle => {
      return ExplainWrap::Unsupported("EXPLAIN is not supported for Oracle");
    },
    Driver::Sqlite if analyze => {
      return ExplainWrap::Unsupported("EXPLAIN ANALYZE is not supported for SQLite");
    },
    _ => {},
  }

  if looks_like_explain(sql) {
    if !analyze || explain_already_analyzes(sql, driver) {
      return ExplainWrap::Sql(sql.to_owned());
    }
    return ExplainWrap::Sql(inject_analyze(sql));
  }

  let prefix = match driver {
    Driver::Sqlite => "EXPLAIN QUERY PLAN ",
    _ if analyze => "EXPLAIN ANALYZE ",
    _ => "EXPLAIN ",
  };
  ExplainWrap::Sql(format!("{prefix}{sql}"))
}

fn parse_first_statement(sql: &str, driver: Driver) -> Option<Statement> {
  Parser::parse_sql(&*get_dialect(driver), sql).ok()?.into_iter().next()
}

fn explain_already_analyzes(sql: &str, driver: Driver) -> bool {
  match parse_first_statement(sql, driver) {
    Some(Statement::Explain { analyze, options, .. }) => {
      analyze || has_analyze_option(options.as_deref())
    },
    _ => source_has_analyze(sql),
  }
}

fn looks_like_explain(sql: &str) -> bool {
  first_keyword(sql).is_some_and(|word| word.eq_ignore_ascii_case("explain"))
}

fn source_has_analyze(sql: &str) -> bool {
  let Some((_, after_explain)) = split_first_keyword(sql) else {
    return false;
  };
  let rest = skip_trivia(after_explain);
  if let Some(inner) = rest.strip_prefix('(') {
    let inner = skip_trivia(inner);
    return keyword_at(inner, "analyze") || keyword_at(inner, "analyse");
  }
  keyword_at(rest, "analyze") || keyword_at(rest, "analyse")
}

fn inject_analyze(sql: &str) -> String {
  match split_first_keyword(sql) {
    Some((before, after)) => format!("{before}EXPLAIN ANALYZE{after}"),
    None => format!("EXPLAIN ANALYZE {sql}"),
  }
}

fn first_keyword(sql: &str) -> Option<&str> {
  let rest = skip_trivia(sql);
  let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
  if end == 0 { None } else { Some(&rest[..end]) }
}

fn split_first_keyword(sql: &str) -> Option<(&str, &str)> {
  let rest = skip_trivia(sql);
  let offset = sql.len() - rest.len();
  let word = first_keyword(sql)?;
  Some((&sql[..offset], &sql[offset + word.len()..]))
}

fn keyword_at(sql: &str, keyword: &str) -> bool {
  sql.len() >= keyword.len()
    && sql[..keyword.len()].eq_ignore_ascii_case(keyword)
    && sql.as_bytes().get(keyword.len()).is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_')
}

fn skip_trivia(sql: &str) -> &str {
  let mut rest = sql;
  loop {
    rest = rest.trim_start();
    if rest.starts_with("--") {
      rest = rest.split_once('\n').map(|(_, tail)| tail).unwrap_or("");
      continue;
    }
    if let Some(after) = rest.strip_prefix("/*") {
      rest = after.split_once("*/").map(|(_, tail)| tail).unwrap_or("");
      continue;
    }
    break;
  }
  rest
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::cli::Driver;

  fn sql(wrap: ExplainWrap) -> String {
    match wrap {
      ExplainWrap::Sql(sql) => sql,
      ExplainWrap::Unsupported(reason) => panic!("expected SQL, got unsupported: {reason}"),
    }
  }

  fn unsupported(wrap: ExplainWrap) -> &'static str {
    match wrap {
      ExplainWrap::Unsupported(reason) => reason,
      ExplainWrap::Sql(sql) => panic!("expected unsupported, got SQL: {sql}"),
    }
  }

  #[test]
  fn postgres_prefixes_explain_and_analyze() {
    assert_eq!(sql(wrap_explain("SELECT 1", Driver::Postgres, false)), "EXPLAIN SELECT 1");
    assert_eq!(sql(wrap_explain("SELECT 1", Driver::Postgres, true)), "EXPLAIN ANALYZE SELECT 1");
  }

  #[test]
  fn mysql_prefixes_like_postgres() {
    assert_eq!(sql(wrap_explain("SELECT 1", Driver::MySql, false)), "EXPLAIN SELECT 1");
    assert_eq!(sql(wrap_explain("SELECT 1", Driver::MySql, true)), "EXPLAIN ANALYZE SELECT 1");
  }

  #[cfg(feature = "duckdb")]
  #[test]
  fn duckdb_prefixes_like_postgres() {
    assert_eq!(sql(wrap_explain("SELECT 1", Driver::DuckDb, false)), "EXPLAIN SELECT 1");
    assert_eq!(sql(wrap_explain("SELECT 1", Driver::DuckDb, true)), "EXPLAIN ANALYZE SELECT 1");
  }

  #[test]
  fn sqlite_uses_query_plan_and_rejects_analyze() {
    assert_eq!(sql(wrap_explain("SELECT 1", Driver::Sqlite, false)), "EXPLAIN QUERY PLAN SELECT 1");
    assert_eq!(
      unsupported(wrap_explain("SELECT 1", Driver::Sqlite, true)),
      "EXPLAIN ANALYZE is not supported for SQLite"
    );
  }

  #[cfg(feature = "oracle")]
  #[test]
  fn oracle_is_unsupported() {
    assert_eq!(
      unsupported(wrap_explain("SELECT 1", Driver::Oracle, false)),
      "EXPLAIN is not supported for Oracle"
    );
    assert_eq!(
      unsupported(wrap_explain("SELECT 1", Driver::Oracle, true)),
      "EXPLAIN is not supported for Oracle"
    );
  }

  #[test]
  fn already_explain_does_not_double_wrap() {
    assert_eq!(sql(wrap_explain("EXPLAIN SELECT 1", Driver::Postgres, false)), "EXPLAIN SELECT 1");
    assert_eq!(
      sql(wrap_explain("EXPLAIN QUERY PLAN SELECT 1", Driver::Sqlite, false)),
      "EXPLAIN QUERY PLAN SELECT 1"
    );
  }

  #[test]
  fn shift_f10_injects_analyze_without_a_second_explain() {
    assert_eq!(
      sql(wrap_explain("EXPLAIN SELECT 1", Driver::Postgres, true)),
      "EXPLAIN ANALYZE SELECT 1"
    );
    assert_eq!(
      sql(wrap_explain("explain select 1", Driver::Postgres, true)),
      "EXPLAIN ANALYZE select 1"
    );
    assert_eq!(
      sql(wrap_explain("EXPLAIN (FORMAT TEXT) SELECT 1", Driver::Postgres, true)),
      "EXPLAIN ANALYZE (FORMAT TEXT) SELECT 1"
    );
  }

  #[test]
  fn already_analyze_is_left_alone() {
    assert_eq!(
      sql(wrap_explain("EXPLAIN ANALYZE SELECT 1", Driver::Postgres, true)),
      "EXPLAIN ANALYZE SELECT 1"
    );
    assert_eq!(
      sql(wrap_explain("EXPLAIN (ANALYZE) SELECT 1", Driver::Postgres, true)),
      "EXPLAIN (ANALYZE) SELECT 1"
    );
  }

  #[test]
  fn parse_failure_still_prefixes() {
    assert_eq!(sql(wrap_explain("not sql !!!", Driver::Postgres, false)), "EXPLAIN not sql !!!");
  }

  #[test]
  fn leading_trivia_is_preserved_when_already_explain() {
    let sql_text = "-- plan me\nEXPLAIN SELECT 1";
    assert_eq!(sql(wrap_explain(sql_text, Driver::Postgres, false)), sql_text);
  }
}
