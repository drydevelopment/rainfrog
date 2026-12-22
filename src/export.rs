use color_eyre::eyre::Result;
use serde_json::{Map, Value};

use crate::{
  action::ExportFormat,
  database::{Rows, header_to_vec},
};

/// Hang-confirm only at this many rows or more. Smaller grids write immediately.
pub const EXPORT_CONFIRM_ROWS: i64 = 10_000;

pub fn export_needs_confirm(row_count: i64) -> bool {
  row_count >= EXPORT_CONFIRM_ROWS
}

pub fn export_extension(format: ExportFormat) -> &'static str {
  match format {
    ExportFormat::CSV => "csv",
    ExportFormat::JSON => "json",
  }
}

pub fn export_rows(rows: &Rows, format: ExportFormat, headers: bool) -> Result<Vec<u8>> {
  match format {
    ExportFormat::CSV => export_csv(rows, headers),
    ExportFormat::JSON => export_json(rows, headers),
  }
}

fn export_csv(rows: &Rows, headers: bool) -> Result<Vec<u8>> {
  let mut buf = Vec::new();
  {
    let mut writer = csv::Writer::from_writer(&mut buf);
    if headers {
      writer.write_record(header_to_vec(&rows.headers))?;
    }
    for row in &rows.rows {
      writer.write_record(row)?;
    }
    writer.flush()?;
  }
  Ok(buf)
}

fn export_json(rows: &Rows, headers: bool) -> Result<Vec<u8>> {
  let value = if headers {
    let names = header_to_vec(&rows.headers);
    let objects: Vec<Value> = rows
      .rows
      .iter()
      .map(|row| {
        let mut map = Map::new();
        for (name, cell) in names.iter().zip(row.iter()) {
          map.insert(name.clone(), Value::String(cell.clone()));
        }
        Value::Object(map)
      })
      .collect();
    Value::Array(objects)
  } else {
    serde_json::to_value(&rows.rows)?
  };
  Ok(serde_json::to_vec_pretty(&value)?)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::database::Header;

  fn grid() -> Rows {
    Rows {
      headers: vec![
        Header { name: "id".into(), type_name: "int".into() },
        Header { name: "note".into(), type_name: "text".into() },
      ],
      rows: vec![
        vec!["1".into(), "hello, \"world\"".into()],
        vec!["2".into(), "café 日本語".into()],
      ],
      rows_affected: None,
    }
  }

  fn empty_grid() -> Rows {
    Rows {
      headers: vec![Header { name: "id".into(), type_name: "int".into() }],
      rows: vec![],
      rows_affected: None,
    }
  }

  #[test]
  fn csv_quotes_commas_and_quotes_and_keeps_unicode() {
    let bytes = export_rows(&grid(), ExportFormat::CSV, true).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.starts_with("id,note\n") || text.starts_with("id,note\r\n"));
    assert!(text.contains("\"hello, \"\"world\"\"\""));
    assert!(text.contains("café 日本語"));
  }

  #[test]
  fn json_is_an_array_of_objects_with_string_values() {
    let bytes = export_rows(&grid(), ExportFormat::JSON, true).unwrap();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
      value,
      serde_json::json!([
        { "id": "1", "note": "hello, \"world\"" },
        { "id": "2", "note": "café 日本語" }
      ])
    );
  }

  #[test]
  fn empty_grid_csv_is_header_only_and_json_is_empty_array() {
    let csv =
      String::from_utf8(export_rows(&empty_grid(), ExportFormat::CSV, true).unwrap()).unwrap();
    assert!(csv.starts_with("id\n") || csv.starts_with("id\r\n"));
    let json: Value =
      serde_json::from_slice(&export_rows(&empty_grid(), ExportFormat::JSON, true).unwrap())
        .unwrap();
    assert_eq!(json, serde_json::json!([]));
  }

  #[test]
  fn duplicate_json_headers_last_key_wins() {
    let rows = Rows {
      headers: vec![
        Header { name: "n".into(), type_name: "text".into() },
        Header { name: "n".into(), type_name: "text".into() },
      ],
      rows: vec![vec!["first".into(), "second".into()]],
      rows_affected: None,
    };
    let value: Value =
      serde_json::from_slice(&export_rows(&rows, ExportFormat::JSON, true).unwrap()).unwrap();
    assert_eq!(value, serde_json::json!([{ "n": "second" }]));
  }

  #[test]
  fn extension_matches_format() {
    assert_eq!(export_extension(ExportFormat::CSV), "csv");
    assert_eq!(export_extension(ExportFormat::JSON), "json");
  }

  #[test]
  fn csv_headers_off_skips_the_header_row() {
    let text = String::from_utf8(export_rows(&grid(), ExportFormat::CSV, false).unwrap()).unwrap();
    let first = text.lines().next().expect("csv should have a data row");
    assert!(!first.contains("id"), "{first}");
    assert!(!first.contains("note"), "{first}");
    assert!(first.starts_with('1'), "{first}");
  }

  #[test]
  fn json_headers_off_is_an_array_of_arrays() {
    let value: Value =
      serde_json::from_slice(&export_rows(&grid(), ExportFormat::JSON, false).unwrap()).unwrap();
    assert_eq!(value, serde_json::json!([["1", "hello, \"world\""], ["2", "café 日本語"]]));
  }

  #[test]
  fn empty_grid_headers_off_is_empty_csv_and_empty_json_array() {
    let csv =
      String::from_utf8(export_rows(&empty_grid(), ExportFormat::CSV, false).unwrap()).unwrap();
    assert!(!csv.contains("id"));
    let json: Value =
      serde_json::from_slice(&export_rows(&empty_grid(), ExportFormat::JSON, false).unwrap())
        .unwrap();
    assert_eq!(json, serde_json::json!([]));
  }

  #[test]
  fn hang_confirm_starts_at_ten_thousand_rows() {
    assert!(!export_needs_confirm(0));
    assert!(!export_needs_confirm(9_999));
    assert!(export_needs_confirm(10_000));
    assert!(export_needs_confirm(10_001));
  }
}
