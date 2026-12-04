use color_eyre::eyre::{Result, WrapErr, bail};

use crate::{
  cli::Driver,
  config::{FormatterConfig, FormatterEngine, IndentStyle},
};

pub fn query_lines(text: &str) -> Vec<String> {
  let lines = text.lines().map(str::to_string).collect::<Vec<_>>();
  if lines.is_empty() { vec![String::new()] } else { lines }
}

pub fn dialect_from_driver(driver: Driver) -> sqlformat::Dialect {
  match driver {
    Driver::Postgres => sqlformat::Dialect::PostgreSql,
    Driver::MySql | Driver::Sqlite => sqlformat::Dialect::Generic,
    #[cfg(feature = "oracle")]
    Driver::Oracle => sqlformat::Dialect::Generic,
    #[cfg(feature = "duckdb")]
    Driver::DuckDb => sqlformat::Dialect::Generic,
  }
}

pub fn parse_dialect(raw: &str, driver: Driver) -> Result<sqlformat::Dialect> {
  match raw.trim().to_ascii_lowercase().as_str() {
    "" => Ok(dialect_from_driver(driver)),
    "generic" => Ok(sqlformat::Dialect::Generic),
    "postgres" | "postgresql" | "redshift" => Ok(sqlformat::Dialect::PostgreSql),
    "sqlserver" | "mssql" | "tsql" => Ok(sqlformat::Dialect::SQLServer),
    other => {
      bail!("Unknown formatter dialect '{other}'; use generic, postgres, sqlserver, or leave empty")
    },
  }
}

pub fn sqlformat_options(
  cfg: &FormatterConfig,
  dialect: sqlformat::Dialect,
) -> sqlformat::FormatOptions<'_> {
  sqlformat::FormatOptions {
    indent: match cfg.indent {
      IndentStyle::Tabs => sqlformat::Indent::Tabs,
      IndentStyle::Spaces => sqlformat::Indent::Spaces(cfg.indent_width),
    },
    uppercase: Some(cfg.uppercase),
    lines_between_queries: cfg.lines_between_queries,
    inline: cfg.inline,
    max_inline_block: cfg.max_inline_block,
    max_inline_arguments: cfg.max_inline_arguments,
    max_inline_top_level: cfg.max_inline_top_level,
    joins_as_top_level: cfg.joins_as_top_level,
    dialect,
    ..sqlformat::FormatOptions::default()
  }
}

pub async fn format_query(sql: String, cfg: FormatterConfig, driver: Driver) -> Result<String> {
  if sql.trim().is_empty() {
    return Ok(sql);
  }
  match cfg.engine {
    FormatterEngine::Sqlformat => {
      let dialect = parse_dialect(&cfg.dialect, driver)?;
      tokio::task::spawn_blocking(move || {
        let options = sqlformat_options(&cfg, dialect);
        sqlformat::format(&sql, &sqlformat::QueryParams::None, &options)
      })
      .await
      .wrap_err("sqlformat task failed")
    },
    FormatterEngine::Command => format_via_command(sql, cfg).await,
    FormatterEngine::Sqruff => format_via_sqruff(sql, cfg, driver).await,
  }
}

async fn format_via_command(_sql: String, _cfg: FormatterConfig) -> Result<String> {
  bail!(
    "formatter engine 'command' is not available yet; stay on engine = \"sqlformat\" or wait for the command PR"
  )
}

async fn format_via_sqruff(_sql: String, _cfg: FormatterConfig, _driver: Driver) -> Result<String> {
  bail!(
    "formatter engine 'sqruff' is not available yet; use engine = \"command\" and command = \"sqruff fix -\" after the command PR, or stay on sqlformat"
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn query_lines_never_returns_empty() {
    assert_eq!(query_lines(""), vec![String::new()]);
    assert_eq!(query_lines("select 1"), vec!["select 1".to_string()]);
    assert_eq!(query_lines("select 1\n"), vec!["select 1".to_string()]);
    assert_eq!(
      query_lines("select 1\nselect 2\n"),
      vec!["select 1".to_string(), "select 2".to_string()]
    );
  }

  #[test]
  fn dialect_from_driver_maps_supported_drivers() {
    assert_eq!(dialect_from_driver(Driver::Postgres), sqlformat::Dialect::PostgreSql);
    assert_eq!(dialect_from_driver(Driver::MySql), sqlformat::Dialect::Generic);
    assert_eq!(dialect_from_driver(Driver::Sqlite), sqlformat::Dialect::Generic);
    #[cfg(feature = "oracle")]
    assert_eq!(dialect_from_driver(Driver::Oracle), sqlformat::Dialect::Generic);
    #[cfg(feature = "duckdb")]
    assert_eq!(dialect_from_driver(Driver::DuckDb), sqlformat::Dialect::Generic);
  }

  #[test]
  fn parse_dialect_accepts_aliases_and_rejects_unknown() {
    assert_eq!(parse_dialect("", Driver::Postgres).unwrap(), sqlformat::Dialect::PostgreSql);
    assert_eq!(parse_dialect("postgres", Driver::MySql).unwrap(), sqlformat::Dialect::PostgreSql);
    assert_eq!(
      parse_dialect("sqlserver", Driver::Postgres).unwrap(),
      sqlformat::Dialect::SQLServer
    );
    assert_eq!(parse_dialect("generic", Driver::Postgres).unwrap(), sqlformat::Dialect::Generic);
    let err = parse_dialect("mysql", Driver::Postgres).unwrap_err();
    assert!(err.to_string().contains("mysql"), "{err:#}");
  }

  #[test]
  fn sqlformat_options_use_functional_update() {
    let cfg = FormatterConfig {
      indent: IndentStyle::Tabs,
      uppercase: false,
      joins_as_top_level: true,
      max_inline_arguments: Some(80),
      ..Default::default()
    };
    let options = sqlformat_options(&cfg, sqlformat::Dialect::PostgreSql);
    assert!(matches!(options.indent, sqlformat::Indent::Tabs));
    assert_eq!(options.uppercase, Some(false));
    assert!(options.joins_as_top_level);
    assert_eq!(options.max_inline_arguments, Some(80));
    assert_eq!(options.dialect, sqlformat::Dialect::PostgreSql);
    assert_eq!(options.ignore_case_convert, None);
  }

  #[tokio::test]
  async fn format_query_pretty_prints_postgres_sql() {
    let formatted = format_query(
      "select a,b from t where a=1".to_string(),
      FormatterConfig::default(),
      Driver::Postgres,
    )
    .await
    .unwrap();
    assert!(formatted.to_lowercase().contains("select"), "{formatted}");
    assert!(formatted.contains('\n'), "{formatted}");
  }

  #[tokio::test]
  async fn format_query_no_ops_whitespace() {
    let cfg = FormatterConfig::default();
    assert_eq!(
      format_query("   ".to_string(), cfg.clone(), Driver::Postgres).await.unwrap(),
      "   "
    );
    assert_eq!(format_query(String::new(), cfg, Driver::Postgres).await.unwrap(), "");
  }

  #[tokio::test]
  async fn unknown_dialect_errors_before_formatting() {
    let cfg = FormatterConfig { dialect: "mysql".to_string(), ..Default::default() };
    let err = format_query("select 1".to_string(), cfg, Driver::Postgres).await.unwrap_err();
    assert!(err.to_string().contains("mysql"), "{err:#}");
  }

  #[tokio::test]
  async fn command_and_sqruff_engines_error_until_later_prs() {
    let command = FormatterConfig { engine: FormatterEngine::Command, ..Default::default() };
    let err = format_query("select 1".to_string(), command, Driver::Postgres).await.unwrap_err();
    assert!(err.to_string().contains("command"), "{err:#}");

    let sqruff = FormatterConfig { engine: FormatterEngine::Sqruff, ..Default::default() };
    let err = format_query("select 1".to_string(), sqruff, Driver::Postgres).await.unwrap_err();
    assert!(err.to_string().contains("sqruff"), "{err:#}");
  }
}
