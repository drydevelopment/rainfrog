use std::{
  io::{self, Write},
  str::FromStr,
};

use clap::Parser;
use color_eyre::eyre::{self, Result};
use percent_encoding::percent_decode_str;
use serde::Deserialize;

use crate::{
  config::{Config, ConnectionDraft, ConnectionString, DatabaseConnection, StructuredConnection},
  keyring::Password,
  utils::version,
};

#[derive(Parser, Debug, Clone)]
#[command(author, version = version(), about)]
pub struct Cli {
  #[command(subcommand)]
  pub command: Option<CliCommand>,

  #[arg(
    short = 'M',
    long = "mouse",
    value_name = "MOUSE_MODE",
    help = "Whether to enable mouse event support. If enabled, your terminal's default mouse event handling will not work."
  )]
  pub mouse_mode: Option<bool>,

  #[arg(
    short = 'u',
    long = "url",
    value_name = "URL",
    help = "Full connection URL for the database, e.g. postgres://username:password@localhost:5432/dbname"
  )]
  pub connection_url: Option<String>,

  #[arg(long = "username", value_name = "USERNAME", help = "Username for database connection")]
  pub user: Option<String>,

  #[arg(long = "password", value_name = "PASSWORD", help = "Password for database connection")]
  pub password: Option<String>,

  #[arg(
    short = 'R',
    long = "reenter-password",
    action = clap::ArgAction::SetTrue,
    help = "Reenter the password for a saved database connection"
  )]
  pub reenter_password: bool,

  #[arg(long = "host", value_name = "HOST", help = "Host for database connection (ex. localhost)")]
  pub host: Option<String>,

  #[arg(long = "port", value_name = "PORT", help = "Port for database connection (ex. 5432)")]
  pub port: Option<u16>,

  #[arg(
    long = "database",
    value_name = "DATABASE",
    help = "Name of database for connection (ex. postgres)"
  )]
  pub database: Option<String>,

  #[arg(
    long = "driver",
    value_name = "DRIVER",
    help = "Driver for database connection (ex. postgres)"
  )]
  pub driver: Option<Driver>,

  #[arg(
    long = "enable-cleartext-plugin",
    action = clap::ArgAction::SetTrue,
    help = "Enable MySQL cleartext plugin"
  )]
  pub enable_cleartext_plugin: bool,

  #[arg(
    long = "ssl-required",
    action = clap::ArgAction::SetTrue,
    help = "Require an SSL/TLS connection (supported by PostgreSQL, MySQL, and Oracle)"
  )]
  pub ssl_required: bool,

  #[arg(skip)]
  pub connection_name: Option<String>,
}

#[derive(clap::Subcommand, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliCommand {
  /// Edit the config file (create it first if missing)
  Edit,
}

#[derive(Parser, Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
pub enum Driver {
  #[serde(alias = "postgres", alias = "POSTGRES")]
  Postgres,
  #[serde(alias = "mysql", alias = "MYSQL")]
  MySql,
  #[serde(alias = "sqlite", alias = "SQLITE")]
  Sqlite,
  #[cfg(feature = "oracle")]
  #[serde(alias = "oracle", alias = "ORACLE")]
  Oracle,
  #[cfg(feature = "duckdb")]
  #[serde(alias = "duckdb", alias = "DUCKDB")]
  DuckDb,
}

impl FromStr for Driver {
  type Err = eyre::Report;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    match s.to_lowercase().as_str() {
      "postgres" | "postgresql" => Ok(Driver::Postgres),
      "mysql" => Ok(Driver::MySql),
      "sqlite" => Ok(Driver::Sqlite),
      #[cfg(feature = "oracle")]
      "oracle" => Ok(Driver::Oracle),
      #[cfg(feature = "duckdb")]
      "duckdb" => Ok(Driver::DuckDb),
      _ => Err(eyre::Report::msg("Invalid driver")),
    }
  }
}

pub fn extract_driver_from_url(url: &str) -> Result<Driver> {
  let url = url.trim();
  if url.starts_with("jdbc:") {
    if let Some(driver_part) = url.split(':').nth(1) {
      driver_part.to_lowercase().parse()
    } else {
      Err(eyre::Report::msg("Invalid connection URL format"))
    }
  } else if let Some(pos) = url.find("://") {
    url[..pos].to_lowercase().parse()
  } else if url.ends_with(".duckdb") || url.ends_with(".ddb") {
    #[cfg(feature = "duckdb")]
    {
      return Ok(Driver::DuckDb);
    }
    #[allow(unreachable_code)] // because of cfg above
    Err(eyre::Report::msg("DuckDb is not supported on this architecture"))
  } else if url.ends_with(".sqlite") || url.ends_with(".sqlite3") {
    Ok(Driver::Sqlite)
  } else if url.ends_with(".db") {
    Err(eyre::Report::msg("File extension is ambiguous, please specify driver explicitly"))
  } else {
    Err(eyre::Report::msg("Invalid connection URL format"))
  }
}

/// Build a `Cli` from an unsaved Connection form. Always structured; needs a password.
pub fn connection_cli_from_draft(
  draft: &ConnectionDraft,
  password: Option<&Password>,
) -> Result<(Driver, Cli)> {
  let password = password
    .ok_or_else(|| eyre::Report::msg(format!("Password not in keychain for '{}'", draft.name)))?;
  let details = StructuredConnection {
    host: draft.host.clone(),
    port: draft.port,
    database: draft.database.clone(),
    username: draft.username.clone(),
  };
  let url = details.connection_string(draft.driver, password)?;
  Ok((
    draft.driver,
    Cli {
      command: None,
      mouse_mode: None,
      connection_url: Some(url),
      user: None,
      password: None,
      reenter_password: false,
      host: None,
      port: None,
      database: None,
      driver: Some(draft.driver),
      enable_cleartext_plugin: false,
      ssl_required: false,
      connection_name: Some(draft.name.clone()),
    },
  ))
}

/// Build a `Cli` for a named `[db]` profile. Structured connections need a
/// password; raw `connection_string` rows ignore it.
pub fn connection_cli(
  config: &Config,
  name: &str,
  password: Option<&Password>,
) -> Result<(Driver, Cli)> {
  let conn =
    config.db.get(name).ok_or_else(|| eyre::Report::msg(format!("Unknown connection '{name}'")))?;
  let url = match &conn.connection {
    ConnectionString::Raw { connection_string } => connection_string.clone(),
    ConnectionString::Structured { details } => {
      let password = password
        .ok_or_else(|| eyre::Report::msg(format!("Password not in keychain for '{name}'")))?;
      details.connection_string(conn.driver, password)?
    },
  };
  Ok((
    conn.driver,
    Cli {
      command: None,
      mouse_mode: None,
      connection_url: Some(url),
      user: None,
      password: None,
      reenter_password: false,
      host: None,
      port: None,
      database: None,
      driver: Some(conn.driver),
      enable_cleartext_plugin: conn.enable_cleartext_plugin.unwrap_or(false),
      ssl_required: false,
      connection_name: Some(name.to_owned()),
    },
  ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ConnectionUrlParts {
  driver: Driver,
  username: Option<String>,
  host: Option<String>,
  port: Option<u32>,
  database: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectionMatchLevel {
  User,
  HostPortDb,
}

/// If `url` uniquely matches a `[db]` profile, return that profile name.
///
/// Prefers host + port + database + username so two users on the same RDS
/// stay distinct. Falls back to a unique host + port + database hit when
/// username is missing or unmatched. Password and query string are ignored.
pub fn match_named_connection(config: &Config, url: &str) -> Option<String> {
  let url = url.trim();
  if url.is_empty() {
    return None;
  }
  let parts = connection_url_parts(url);
  unique_named_connection(config, url, parts.as_ref(), ConnectionMatchLevel::User).or_else(|| {
    unique_named_connection(config, url, parts.as_ref(), ConnectionMatchLevel::HostPortDb)
  })
}

fn unique_named_connection(
  config: &Config,
  url: &str,
  parts: Option<&ConnectionUrlParts>,
  level: ConnectionMatchLevel,
) -> Option<String> {
  let mut hits: Vec<&String> = config
    .db
    .iter()
    .filter(|(_, conn)| connection_matches_url(conn, url, parts, level))
    .map(|(name, _)| name)
    .collect();
  if hits.len() == 1 { hits.pop().cloned() } else { None }
}

fn connection_matches_url(
  conn: &DatabaseConnection,
  url: &str,
  url_parts: Option<&ConnectionUrlParts>,
  level: ConnectionMatchLevel,
) -> bool {
  if let ConnectionString::Raw { connection_string } = &conn.connection
    && connection_string.trim() == url
  {
    return true;
  }
  match (profile_url_parts(conn), url_parts) {
    (Some(profile), Some(url_parts)) => parts_match(&profile, url_parts, level),
    _ => false,
  }
}

fn profile_url_parts(conn: &DatabaseConnection) -> Option<ConnectionUrlParts> {
  match &conn.connection {
    ConnectionString::Structured { details } => Some(ConnectionUrlParts {
      driver: conn.driver,
      username: nonempty(&details.username),
      host: nonempty(&details.host),
      port: Some(details.port),
      database: nonempty(&details.database),
    }),
    ConnectionString::Raw { connection_string } => connection_url_parts(connection_string),
  }
}

fn parts_match(
  profile: &ConnectionUrlParts,
  url: &ConnectionUrlParts,
  level: ConnectionMatchLevel,
) -> bool {
  if profile.driver != url.driver {
    return false;
  }
  let host_ok = match (profile.host.as_deref(), url.host.as_deref()) {
    (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
    _ => false,
  };
  let port_ok = profile.port.is_some() && profile.port == url.port;
  let database_ok = match (profile.database.as_deref(), url.database.as_deref()) {
    (Some(a), Some(b)) => a == b,
    _ => false,
  };
  if !host_ok || !port_ok || !database_ok {
    return false;
  }
  match level {
    ConnectionMatchLevel::HostPortDb => true,
    ConnectionMatchLevel::User => match (profile.username.as_deref(), url.username.as_deref()) {
      (Some(a), Some(b)) => a == b,
      _ => false,
    },
  }
}

fn connection_url_parts(url: &str) -> Option<ConnectionUrlParts> {
  let url = url.trim();
  let driver = extract_driver_from_url(url).ok()?;
  match driver {
    Driver::Sqlite => {
      return Some(ConnectionUrlParts {
        driver,
        username: None,
        host: None,
        port: None,
        database: Some(url.to_owned()),
      });
    },
    #[cfg(feature = "duckdb")]
    Driver::DuckDb => {
      return Some(ConnectionUrlParts {
        driver,
        username: None,
        host: None,
        port: None,
        database: Some(url.to_owned()),
      });
    },
    #[cfg(feature = "oracle")]
    Driver::Oracle if url.to_ascii_lowercase().starts_with("jdbc:oracle:") => {
      return parse_oracle_jdbc_url(url);
    },
    _ => {},
  }

  let stripped = url.trim_start_matches("jdbc:");
  let rest = stripped.split_once("://")?.1;
  let (authority, path) = match rest.split_once('/') {
    Some((authority, path)) => (authority, Some(path)),
    None => (rest, None),
  };
  let authority = authority.split('?').next().unwrap_or(authority);
  let (userinfo, hostport) = match authority.rsplit_once('@') {
    Some((userinfo, hostport)) => (Some(userinfo), hostport),
    None => (None, authority),
  };
  let username = userinfo.and_then(|info| {
    let name = info.split(':').next().unwrap_or(info);
    nonempty(&percent_decode(name))
  });
  let (host, port) = parse_host_port(hostport)?;
  let database = path.and_then(|path| {
    let db = path.split('?').next().unwrap_or(path);
    let db = db.split('/').next().unwrap_or(db);
    nonempty(&percent_decode(db))
  });
  Some(ConnectionUrlParts {
    driver,
    username,
    host,
    port: port.or_else(|| default_port(driver)),
    database,
  })
}

fn parse_host_port(hostport: &str) -> Option<(Option<String>, Option<u32>)> {
  let (host, port) = if let Some(rest) = hostport.strip_prefix('[') {
    let (host, after) = rest.split_once(']')?;
    let port = after.strip_prefix(':').filter(|p| !p.is_empty()).and_then(|p| p.parse().ok());
    (host.to_owned(), port)
  } else if let Some((host, port)) = hostport.rsplit_once(':')
    && let Ok(port) = port.parse::<u32>()
  {
    (host.to_owned(), Some(port))
  } else {
    (hostport.to_owned(), None)
  };
  Some((nonempty(&host), port))
}

fn default_port(driver: Driver) -> Option<u32> {
  match driver {
    Driver::Postgres => Some(5432),
    Driver::MySql => Some(3306),
    Driver::Sqlite => None,
    #[cfg(feature = "oracle")]
    Driver::Oracle => Some(1521),
    #[cfg(feature = "duckdb")]
    Driver::DuckDb => None,
  }
}

fn nonempty(value: &str) -> Option<String> {
  let trimmed = value.trim();
  if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
}

fn percent_decode(value: &str) -> String {
  percent_decode_str(value).decode_utf8_lossy().into_owned()
}

#[cfg(feature = "oracle")]
fn parse_oracle_jdbc_url(url: &str) -> Option<ConnectionUrlParts> {
  let rest = url.split_once(':')?.1; // oracle:thin:...
  let rest = rest.split_once(':').map(|(_, rest)| rest).unwrap_or(rest);
  let rest = rest.strip_prefix("thin:").unwrap_or(rest);
  let (userinfo, hostpart) = match rest.rsplit_once('@') {
    Some((userinfo, hostpart)) => (Some(userinfo), hostpart),
    None => (None, rest),
  };
  let username = userinfo.and_then(|info| {
    let name = info.split('/').next().unwrap_or(info);
    nonempty(&percent_decode(name))
  });
  let hostpart = hostpart.trim_start_matches('/');
  let (hostport, database) = match hostpart.split_once('/') {
    Some((hostport, database)) => {
      let database = database.split('?').next().unwrap_or(database);
      (hostport, nonempty(&percent_decode(database)))
    },
    None => (hostpart.split('?').next().unwrap_or(hostpart), None),
  };
  let (host, port) = parse_host_port(hostport)?;
  Some(ConnectionUrlParts {
    driver: Driver::Oracle,
    username,
    host,
    port: port.or(Some(1521)),
    database,
  })
}

pub fn prompt_for_database_selection(
  config: &Config,
) -> Result<Option<(DatabaseConnection, String)>> {
  match config.db.len() {
    0 => Ok(None),
    1 => {
      Ok(Some(config.db.iter().map(|(name, db)| (db.clone(), name.to_string())).next().unwrap()))
    },
    _ => {
      let defaults: Vec<_> = config.db.iter().filter(|(_, d)| d.default).collect();
      match defaults.len() {
        0 => {
          let mut db_names: Vec<&str> = config.db.keys().map(|n| n.as_str()).collect();
          db_names.sort();
          for (i, name) in db_names.iter().enumerate() {
            println!("[{i}] {name}");
          }
          print!("Input index of desired database: ");

          let mut index = String::new();
          io::stdout().flush()?;
          io::stdin().read_line(&mut index)?;

          let index: usize = index.trim().parse()?;

          if index >= db_names.len() {
            Err(eyre::Report::msg("Database index not recognized"))
          } else {
            let name = db_names[index].to_string();
            Ok(Some((config.db[&name].clone(), name)))
          }
        },
        1 => Ok(Some((defaults[0].1.clone(), defaults[0].0.clone()))),
        _ => Err(eyre::Report::msg("Multiple default database connections defined")),
      }
    },
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn extracts_driver_from_standard_urls() {
    let cases = [
      ("postgres://username:password@localhost:5432/dbname", Driver::Postgres),
      ("postgresql://readonly@reports.example.com/reporting?sslmode=require", Driver::Postgres),
      ("postgres://user:pass@[2001:db8::1]:5432/app", Driver::Postgres),
      ("postgresql://user@/analytics?host=/var/run/postgresql", Driver::Postgres),
      ("POSTGRES://localhost/dbname", Driver::Postgres),
      ("mysql://localhost/dbname", Driver::MySql),
      ("mysql://app:pw@192.168.10.10:3307/metrics?useSSL=false", Driver::MySql),
      ("mysql://reader:secret@db.example.com/app?charset=utf8mb4", Driver::MySql),
      ("sqlite:///tmp/data.sqlite", Driver::Sqlite),
      ("sqlite:///var/lib/sqlite/app.sqlite3", Driver::Sqlite),
      ("sqlite://localhost/var/data.sqlite?mode=ro", Driver::Sqlite),
      #[cfg(feature = "oracle")]
      ("oracle://scott:tiger@//prod-db.example.com:1521/ORCLPDB1", Driver::Oracle),
      #[cfg(feature = "oracle")]
      ("oracle://user:pass@db-host/service_name", Driver::Oracle),
      #[cfg(feature = "duckdb")]
      ("duckdb:///var/tmp/cache.duckdb", Driver::DuckDb),
    ];

    for (url, expected) in cases {
      let actual =
        extract_driver_from_url(url).unwrap_or_else(|err| panic!("url: {url}, err: {err}"));
      assert_eq!(actual, expected, "url: {url}");
    }
  }

  #[test]
  fn extracts_driver_from_jdbc_urls() {
    let cases = [
      ("jdbc:postgresql://localhost:5432/dbname", Driver::Postgres),
      (
        "jdbc:postgresql://readonly@reports.example.com:5432/reporting?sslmode=require",
        Driver::Postgres,
      ),
      ("jdbc:mysql://localhost:3306/dbname", Driver::MySql),
      ("jdbc:mysql:loadbalance://db1.example.com:3306,db2.example.com:3306/app", Driver::MySql),
      ("jdbc:sqlite://localhost/path", Driver::Sqlite),
      ("jdbc:sqlite:/var/lib/sqlite/cache.sqlite3", Driver::Sqlite),
      #[cfg(feature = "oracle")]
      ("jdbc:oracle:thin:@localhost:1521/dbname", Driver::Oracle),
      #[cfg(feature = "oracle")]
      ("jdbc:oracle:oci:@//prod-host:1521/ORCLCDB.localdomain", Driver::Oracle),
      #[cfg(feature = "duckdb")]
      ("jdbc:duckdb:/var/lib/duckdb/cache.duckdb", Driver::DuckDb),
    ];

    for (url, expected) in cases {
      let actual =
        extract_driver_from_url(url).unwrap_or_else(|err| panic!("url: {url}, err: {err}"));
      assert_eq!(actual, expected, "url: {url}");
    }
  }

  #[test]
  fn extracts_driver_from_file_extensions() {
    let sqlite_paths = [
      "/tmp/app.sqlite",
      "/tmp/app.sqlite3",
      "./relative/state.sqlite",
      r"C:\data\inventory.sqlite3",
    ];
    for path in sqlite_paths {
      assert_eq!(
        extract_driver_from_url(path).unwrap_or_else(|err| panic!("url: {path}, err: {err}")),
        Driver::Sqlite,
        "url: {path}"
      );
    }

    #[cfg(feature = "duckdb")]
    {
      let duckdb_paths = ["/tmp/data.duckdb", "/tmp/data.ddb", "./var/cache/session.duckdb"];
      for path in duckdb_paths {
        assert_eq!(
          extract_driver_from_url(path).unwrap_or_else(|err| panic!("url: {path}, err: {err}")),
          Driver::DuckDb,
          "url: {path}"
        );
      }
    }

    #[cfg(not(feature = "duckdb"))]
    {
      assert!(extract_driver_from_url("/tmp/data.duckdb").is_err());
    }

    let err = extract_driver_from_url("/tmp/unknown.db").unwrap_err();
    assert!(err.to_string().contains("ambiguous"));
  }

  #[test]
  fn trims_whitespace_before_parsing() {
    let cases = [
      ("  mysql://user@localhost/db  ", Driver::MySql),
      ("\tpostgres://readonly@reports/db\n", Driver::Postgres),
      (" \nsqlite:///tmp/cache.sqlite3\t", Driver::Sqlite),
    ];

    for (url, expected) in cases {
      let actual =
        extract_driver_from_url(url).unwrap_or_else(|err| panic!("url: {url:?}, err: {err}"));
      assert_eq!(actual, expected, "url: {url:?}");
    }
  }

  #[test]
  fn errors_on_invalid_format() {
    for url in ["localhost:5432/db", "postgresql:/localhost/db", "oracle//prod-host:1521/service"] {
      let err = extract_driver_from_url(url).unwrap_err();
      assert!(
        err.to_string().contains("Invalid connection URL format"),
        "Unexpected error for {url}: {err}"
      );
    }
  }

  #[cfg(not(feature = "oracle"))]
  #[test]
  fn oracle_driver_is_unavailable_without_feature() {
    assert!("oracle".parse::<Driver>().is_err());
    assert!(extract_driver_from_url("oracle://localhost/database").is_err());
  }

  fn named_config() -> Config {
    use crate::config::StructuredConnection;
    let mut config = Config::default();
    config.db.insert(
      "wastebits-local".to_owned(),
      DatabaseConnection {
        driver: Driver::Postgres,
        connection: ConnectionString::Structured {
          details: StructuredConnection {
            host: "localhost".to_owned(),
            port: 5433,
            database: "wastebits".to_owned(),
            username: "doug".to_owned(),
          },
        },
        default: true,
        enable_cleartext_plugin: None,
      },
    );
    config.db.insert(
      "raw-sqlite".to_owned(),
      DatabaseConnection {
        driver: Driver::Sqlite,
        connection: ConnectionString::Raw {
          connection_string: "sqlite:///tmp/app.sqlite".to_owned(),
        },
        default: false,
        enable_cleartext_plugin: None,
      },
    );
    config
  }

  #[test]
  fn connection_cli_reconstructs_structured_url_from_password() {
    let config = named_config();
    let (driver, cli) =
      connection_cli(&config, "wastebits-local", Some(&Password::new("s3cret"))).unwrap();
    assert_eq!(driver, Driver::Postgres);
    assert_eq!(cli.connection_name.as_deref(), Some("wastebits-local"));
    assert_eq!(
      cli.connection_url.as_deref(),
      Some("postgresql://doug:s3cret@localhost:5433/wastebits")
    );
  }

  #[test]
  fn connection_cli_raw_string_does_not_need_a_password() {
    let config = named_config();
    let (driver, cli) = connection_cli(&config, "raw-sqlite", None).unwrap();
    assert_eq!(driver, Driver::Sqlite);
    assert_eq!(cli.connection_url.as_deref(), Some("sqlite:///tmp/app.sqlite"));
  }

  #[test]
  fn connection_cli_errors_on_unknown_name() {
    let err = connection_cli(&named_config(), "missing", None).unwrap_err();
    assert!(err.to_string().contains("Unknown connection 'missing'"));
  }

  #[test]
  fn connection_cli_errors_when_structured_password_is_missing() {
    let err = connection_cli(&named_config(), "wastebits-local", None).unwrap_err();
    assert!(err.to_string().contains("Password not in keychain"));
  }

  fn wastebits_config() -> Config {
    use crate::config::StructuredConnection;
    let mut config = Config::default();
    let insert = |config: &mut Config, name: &str, host: &str, port: u32, username: &str| {
      config.db.insert(
        name.to_owned(),
        DatabaseConnection {
          driver: Driver::Postgres,
          connection: ConnectionString::Structured {
            details: StructuredConnection {
              host: host.to_owned(),
              port,
              database: "wastebits".to_owned(),
              username: username.to_owned(),
            },
          },
          default: name == "wastebits-local",
          enable_cleartext_plugin: None,
        },
      );
    };
    insert(&mut config, "wastebits-local", "localhost", 5433, "postgres");
    insert(
      &mut config,
      "wastebits-admin-prod",
      "wastebits.cnf7fftxgp3v.us-west-2.rds.amazonaws.com",
      5432,
      "wastebits",
    );
    insert(
      &mut config,
      "wastebits-dyoder-prod",
      "wastebits.cnf7fftxgp3v.us-west-2.rds.amazonaws.com",
      5432,
      "dyoder",
    );
    config.db.insert(
      "raw-sqlite".to_owned(),
      DatabaseConnection {
        driver: Driver::Sqlite,
        connection: ConnectionString::Raw {
          connection_string: "sqlite:///tmp/app.sqlite".to_owned(),
        },
        default: false,
        enable_cleartext_plugin: None,
      },
    );
    config
  }

  #[test]
  fn match_named_connection_selects_local_url() {
    let config = wastebits_config();
    assert_eq!(
      match_named_connection(&config, "postgres://postgres:s3cret@localhost:5433/wastebits")
        .as_deref(),
      Some("wastebits-local")
    );
    assert_eq!(
      match_named_connection(
        &config,
        "postgresql://postgres:s3cret@localhost:5433/wastebits?sslmode=require"
      )
      .as_deref(),
      Some("wastebits-local")
    );
  }

  #[test]
  fn match_named_connection_distinguishes_users_on_the_same_host() {
    let config = wastebits_config();
    let host = "wastebits.cnf7fftxgp3v.us-west-2.rds.amazonaws.com";
    assert_eq!(
      match_named_connection(&config, &format!("postgres://wastebits:pw@{host}:5432/wastebits"))
        .as_deref(),
      Some("wastebits-admin-prod")
    );
    assert_eq!(
      match_named_connection(&config, &format!("postgres://dyoder:pw@{host}:5432/wastebits"))
        .as_deref(),
      Some("wastebits-dyoder-prod")
    );
  }

  #[test]
  fn match_named_connection_falls_back_to_unique_host_port_database() {
    let config = wastebits_config();
    assert_eq!(
      match_named_connection(&config, "postgres://localhost:5433/wastebits").as_deref(),
      Some("wastebits-local")
    );
  }

  #[test]
  fn match_named_connection_is_none_when_host_port_database_is_ambiguous() {
    let config = wastebits_config();
    let host = "wastebits.cnf7fftxgp3v.us-west-2.rds.amazonaws.com";
    assert_eq!(
      match_named_connection(&config, &format!("postgres://other@{host}:5432/wastebits")),
      None
    );
    assert_eq!(match_named_connection(&config, &format!("postgres://{host}:5432/wastebits")), None);
  }

  #[test]
  fn match_named_connection_matches_raw_sqlite_url() {
    let config = wastebits_config();
    assert_eq!(
      match_named_connection(&config, "sqlite:///tmp/app.sqlite").as_deref(),
      Some("raw-sqlite")
    );
  }

  #[test]
  fn match_named_connection_ignores_unknown_urls() {
    let config = wastebits_config();
    assert_eq!(match_named_connection(&config, "postgres://nobody@localhost:9999/other"), None);
    assert_eq!(match_named_connection(&config, ""), None);
  }
}
