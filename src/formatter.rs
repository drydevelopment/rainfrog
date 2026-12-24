use std::{io::ErrorKind, path::PathBuf, process::Stdio, time::Duration};

use color_eyre::eyre::{Result, WrapErr, bail, eyre};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
      bail!(
        "Unknown formatter dialect '{other}'; use generic, postgres, sqlserver, or leave empty"
      );
    },
  }
}

/// Format SQL for a read-only preview. Always uses `sqlformat` (never the
/// command engine) so callers can stay synchronous.
pub fn format_preview(sql: &str, cfg: &FormatterConfig, driver: Driver) -> String {
  if sql.trim().is_empty() {
    return sql.to_owned();
  }
  let dialect = parse_dialect(&cfg.dialect, driver).unwrap_or_else(|_| dialect_from_driver(driver));
  let options = sqlformat_options(cfg, dialect);
  sqlformat::format(sql, &sqlformat::QueryParams::None, &options)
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

struct ExternalCommand {
  program: String,
  args: Vec<String>,
}

fn parse_command(raw: &str) -> Result<ExternalCommand> {
  let mut parts = raw.split_whitespace();
  let program = parts.next().ok_or_else(|| eyre!("formatter.command is empty"))?.to_string();
  Ok(ExternalCommand { program, args: parts.map(str::to_string).collect() })
}

fn truncate_utf8(bytes: &[u8], max: usize) -> String {
  let text = String::from_utf8_lossy(bytes);
  if text.len() <= max {
    return text.into_owned();
  }
  let mut end = max;
  while end > 0 && !text.is_char_boundary(end) {
    end -= 1;
  }
  format!("{}…", &text[..end])
}

async fn format_via_command(sql: String, cfg: FormatterConfig) -> Result<String> {
  if cfg.command.trim().is_empty() {
    bail!("formatter.engine is 'command' but formatter.command is empty");
  }
  let cmd = parse_command(&cfg.command)?;
  let timeout = Duration::from_millis(cfg.timeout_ms.max(1));
  let cwd = if cfg.working_dir.trim().is_empty() {
    std::env::current_dir().wrap_err("Failed to resolve working directory")?
  } else {
    PathBuf::from(&cfg.working_dir)
  };

  log::info!("formatting query via command '{}'", cmd.program);
  log::debug!(
    "formatter command sql_len={} timeout_ms={} cwd={}",
    sql.len(),
    cfg.timeout_ms,
    cwd.display()
  );

  let mut child = tokio::process::Command::new(&cmd.program)
    .args(&cmd.args)
    .current_dir(&cwd)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .wrap_err_with(|| format!("Failed to launch formatter '{}'", cmd.program))?;

  let mut stdin = child.stdin.take().ok_or_else(|| eyre!("formatter stdin not piped"))?;
  let mut stdout = child.stdout.take().ok_or_else(|| eyre!("formatter stdout not piped"))?;
  let mut stderr = child.stderr.take().ok_or_else(|| eyre!("formatter stderr not piped"))?;

  // Bound write + read + wait under one timeout. A child that never reads stdin
  // (full pipe) OR a child that prints, closes stdout/stderr, then hangs
  // must not leave pending_format stuck on unbounded wait().
  // stdin/stdout/stderr are taken first. Nested select keeps `child` in the
  // timeout/wait arms only (the pipe future does not borrow `child`).
  let write_read = async {
    // A child that exits (or closes stdin) before consuming SQL yields EPIPE.
    // Treat that as "write finished" and still read stderr + wait(), so the
    // user sees the formatter's exit and message instead of Broken pipe.
    match stdin.write_all(sql.as_bytes()).await {
      Ok(()) => {},
      Err(err) if err.kind() == ErrorKind::BrokenPipe => {},
      Err(err) => Err(err).wrap_err("Failed to write SQL to formatter stdin")?,
    }
    drop(stdin);
    let mut out = Vec::new();
    let mut err = Vec::new();
    tokio::try_join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err))
      .wrap_err("Failed to read formatter stdout/stderr")?;
    Ok::<_, color_eyre::eyre::Report>((out, err))
  };

  let timeout_f = tokio::time::sleep(timeout);
  tokio::pin!(timeout_f);

  let (out, _err) = tokio::select! {
    _ = &mut timeout_f => {
      let _ = child.start_kill();
      let _ = child.wait().await;
      bail!(
        "formatter '{}' timed out after {} ms",
        cmd.program, cfg.timeout_ms
      );
    }
    io_result = write_read => {
      let (out, err) = io_result?;
      let status = tokio::select! {
        _ = &mut timeout_f => {
          let _ = child.start_kill();
          let _ = child.wait().await;
          bail!(
            "formatter '{}' timed out after {} ms",
            cmd.program, cfg.timeout_ms
          );
        }
        status = child.wait() => {
          status.wrap_err_with(|| format!("Failed to wait for formatter '{}'", cmd.program))?
        }
      };
      if !status.success() {
        let stderr = truncate_utf8(&err, 4 * 1024);
        bail!("formatter '{}' exited with {}: {}", cmd.program, status, stderr);
      }
      (out, err)
    }
  };

  let stdout = String::from_utf8(out).wrap_err("formatter wrote invalid UTF-8 to stdout")?;
  if stdout.is_empty() && !sql.trim().is_empty() {
    bail!("formatter '{}' succeeded but wrote empty stdout", cmd.program);
  }
  Ok(stdout)
}

async fn format_via_sqruff(_sql: String, _cfg: FormatterConfig, _driver: Driver) -> Result<String> {
  bail!(
    "formatter engine 'sqruff' is not available yet; use engine = \"command\" and command = \"sqruff fix -\", or stay on sqlformat"
  );
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn format_preview_uses_sqlformat_even_for_command_engine() {
    let cfg = FormatterConfig {
      engine: FormatterEngine::Command,
      command: "false".to_owned(),
      uppercase: true,
      ..FormatterConfig::default()
    };
    let formatted = format_preview("select 1", &cfg, Driver::Postgres);
    assert!(formatted.to_ascii_uppercase().contains("SELECT"), "{formatted}");
  }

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
  async fn empty_command_errors_at_format_time() {
    let cfg = FormatterConfig { engine: FormatterEngine::Command, ..Default::default() };
    let err = format_query("select 1".to_string(), cfg, Driver::Postgres).await.unwrap_err();
    assert!(err.to_string().contains("empty"), "{err:#}");
  }

  #[tokio::test]
  async fn sqruff_engine_errors_until_later_pr() {
    let cfg = FormatterConfig { engine: FormatterEngine::Sqruff, ..Default::default() };
    let err = format_query("select 1".to_string(), cfg, Driver::Postgres).await.unwrap_err();
    assert!(err.to_string().contains("sqruff"), "{err:#}");
    assert!(err.to_string().contains("command"), "{err:#}");
  }

  #[tokio::test]
  async fn empty_sql_does_not_spawn_a_missing_command() {
    let cfg = FormatterConfig {
      engine: FormatterEngine::Command,
      command: "rainfrog-missing-formatter".to_string(),
      ..Default::default()
    };
    assert_eq!(format_query("   ".to_string(), cfg, Driver::Postgres).await.unwrap(), "   ");
  }

  #[test]
  fn parse_command_splits_on_whitespace() {
    let cmd = parse_command("sqlfluff format --dialect postgres -").unwrap();
    assert_eq!(cmd.program, "sqlfluff");
    assert_eq!(cmd.args, ["format", "--dialect", "postgres", "-"]);
    assert!(parse_command("").is_err());
  }

  fn command_cfg(command: impl Into<String>) -> FormatterConfig {
    FormatterConfig {
      engine: FormatterEngine::Command,
      command: command.into(),
      timeout_ms: 5_000,
      ..Default::default()
    }
  }

  #[cfg(unix)]
  fn sh_script(dir: &std::path::Path, name: &str, body: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    format!("sh {}", path.display())
  }

  #[cfg(unix)]
  fn assert_pid_gone(pidfile: &std::path::Path) {
    let pid = std::fs::read_to_string(pidfile)
      .unwrap_or_else(|err| panic!("missing pidfile {}: {err}", pidfile.display()));
    let pid = pid.trim();
    assert!(!pid.is_empty(), "empty pidfile {}", pidfile.display());
    let alive = std::process::Command::new("kill")
      .args(["-0", pid])
      .stderr(std::process::Stdio::null())
      .status()
      .unwrap()
      .success();
    assert!(!alive, "child pid {pid} still running");
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn command_engine_formats_via_stdin_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let command = sh_script(dir.path(), "ok.sh", "tr '[:lower:]' '[:upper:]'");
    let formatted =
      format_query("select 1".to_string(), command_cfg(command), Driver::Postgres).await.unwrap();
    assert_eq!(formatted, "SELECT 1");
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn command_engine_reports_nonzero_exit_and_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let command = sh_script(dir.path(), "fail.sh", "printf 'boom\\n' >&2\nexit 2");
    // Child never reads stdin. A large write is more likely to hit EPIPE after
    // exit; still report the child's status and stderr, not Broken pipe.
    let sql = format!("-- {}\nselect 1", "x".repeat(64 * 1024));
    let err = format_query(sql, command_cfg(command), Driver::Postgres).await.unwrap_err();
    let message = err.to_string();
    assert!(message.contains("exit"), "{err:#}");
    assert!(message.contains("boom"), "{err:#}");
    assert!(!message.to_lowercase().contains("broken pipe"), "{err:#}");
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn command_engine_reports_missing_binary() {
    let missing = std::env::temp_dir().join(format!(
      "rainfrog-missing-formatter-{}-{}",
      std::process::id(),
      std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    let cfg = command_cfg(missing.to_string_lossy().into_owned());
    let err = format_query("select 1".to_string(), cfg, Driver::Postgres).await.unwrap_err();
    assert_eq!(
      err.downcast_ref::<std::io::Error>().map(std::io::Error::kind),
      Some(std::io::ErrorKind::NotFound)
    );
    assert!(format!("{err:#}").contains("Failed to launch formatter"), "{err:#}");
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn command_engine_rejects_empty_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let command = sh_script(dir.path(), "empty.sh", "cat >/dev/null");
    let err = format_query("select 1".to_string(), command_cfg(command), Driver::Postgres)
      .await
      .unwrap_err();
    assert!(err.to_string().contains("empty stdout"), "{err:#}");
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn command_engine_uses_working_dir() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".sqlfluff"), "[sqlfluff]\ndialect = postgres\n").unwrap();
    let command = sh_script(
      dir.path(),
      "cwd.sh",
      "if [ -f .sqlfluff ]; then cat; else printf 'missing\\n' >&2; exit 1; fi",
    );
    let cfg = FormatterConfig {
      engine: FormatterEngine::Command,
      command,
      working_dir: dir.path().to_string_lossy().into_owned(),
      timeout_ms: 5_000,
      ..Default::default()
    };
    let formatted = format_query("select 1".to_string(), cfg, Driver::Postgres).await.unwrap();
    assert_eq!(formatted, "select 1");
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn command_times_out_when_child_never_reads_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("pid");
    let command = sh_script(
      dir.path(),
      "hang-stdin.sh",
      &format!("echo $$ > {}\nexec sleep 30", pidfile.display()),
    );
    let cfg = FormatterConfig {
      engine: FormatterEngine::Command,
      command,
      timeout_ms: 300,
      ..Default::default()
    };
    let start = std::time::Instant::now();
    let err = format_query("select 1".to_string(), cfg, Driver::Postgres).await.unwrap_err();
    assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
    assert!(err.to_string().contains("timed out"), "{err:#}");
    assert_pid_gone(&pidfile);
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn command_times_out_when_child_prints_then_hangs() {
    // Close stdout/stderr after printing so read_to_end finishes and the hang
    // is child.wait() — the inner select arm.
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("pid");
    let command = sh_script(
      dir.path(),
      "hang-wait.sh",
      &format!(
        "echo $$ > {}\nprintf '%s\\n' 'select 1'\nexec 1>&-\nexec 2>&-\nexec sleep 30",
        pidfile.display()
      ),
    );
    let cfg = FormatterConfig {
      engine: FormatterEngine::Command,
      command,
      timeout_ms: 300,
      ..Default::default()
    };
    let start = std::time::Instant::now();
    let err = format_query("select 1".to_string(), cfg, Driver::Postgres).await.unwrap_err();
    assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
    assert!(err.to_string().contains("timed out"), "{err:#}");
    assert_pid_gone(&pidfile);
  }
}
