use std::collections::VecDeque;

use color_eyre::eyre::{self, Result};
use crossterm::event::{KeyEvent, MouseEventKind};
use ratatui::{prelude::*, symbols::scrollbar, widgets::*};
use ratatui_textarea::{Input, Key};
use sqlparser::ast::Statement;
use tokio::sync::mpsc::UnboundedSender;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{
  Frame,
  scroll_table::{COLUMN_SPACING, ScrollDirection, ScrollTable, SelectionMode},
};
use crate::{
  action::Action,
  app::{
    AppState, DataPaneView, ExecutionLogLine, LogStatus, format_duration, format_footer_key_hint,
  },
  components::Component,
  config::Config,
  database::{Rows, statement_type_string},
  export::{export_extension, export_rows},
  focus::Focus,
  theme::Theme,
  utils::get_export_dir,
};

const MAX_COLUMN_WIDTH: u16 = 36;
const TITLE_CELL_PREVIEW_MAX_CHARS: usize = 96;

/// Padding and divider passed to the result-set `Tabs` widget. Matches Query tabs.
const RESULT_TAB_PADDING_LEFT: &str = " ";
const RESULT_TAB_PADDING_RIGHT: &str = "";
const RESULT_TAB_DIVIDER: &str = " ";

/// Hard cap so a long script cannot unbounded-grow RAM. Oldest tab is dropped.
const MAX_RESULT_TABS: usize = 10;
const RESULT_TAB_LABEL_MAX_COLS: usize = 24;

const TITLE_ICON: &str = " 󰆼 ";
const TITLE_RESULTS: &str = "Results";
const TITLE_DIVIDER: &str = " | ";
const RESULT_TAB_LEFT_CHEVRON: &str = "‹ ";
const RESULT_TAB_RIGHT_CHEVRON: &str = " ›";

fn row_number_width(row_count: usize) -> u16 {
  let digits = row_count.max(1).ilog10() + 1;
  (digits as u16).saturating_add(1).max(2)
}

fn is_single_column_explain(statement_type: &Option<Statement>, rows: &Rows) -> bool {
  matches!(statement_type, Some(Statement::Explain { .. })) && rows.headers.len() < 2
}

fn explain_plan_lines(rows: &Rows) -> Vec<String> {
  rows.rows.iter().map(|row| row.first().cloned().unwrap_or_default()).collect()
}

/// Collapse SQL to one line, strip `<>`, and truncate to ~24 columns.
fn format_result_tab_label(sql: &str, fallback_n: usize) -> String {
  let collapsed = sql.split_whitespace().collect::<Vec<_>>().join(" ");
  let stripped: String = collapsed.chars().filter(|&c| c != '<' && c != '>').collect();
  if stripped.is_empty() {
    return format!("Result {fallback_n}");
  }
  truncate_tab_label(&stripped, RESULT_TAB_LABEL_MAX_COLS)
}

fn truncate_tab_label(text: &str, max_cols: usize) -> String {
  if UnicodeWidthStr::width(text) <= max_cols {
    return text.to_owned();
  }
  if max_cols == 0 {
    return String::new();
  }
  let ellipsis = "…";
  let ellipsis_width = UnicodeWidthStr::width(ellipsis);
  let target = max_cols.saturating_sub(ellipsis_width);
  let mut used = 0_usize;
  let mut end = 0_usize;
  for (idx, grapheme) in text.grapheme_indices(true) {
    let grapheme_width = grapheme.width();
    if used.saturating_add(grapheme_width) > target {
      break;
    }
    used = used.saturating_add(grapheme_width);
    end = idx + grapheme.len();
  }
  let mut out = text[..end].to_owned();
  out.push_str(ellipsis);
  out
}

#[allow(clippy::large_enum_variant)]
#[derive(Default)]
pub enum DataState<'a> {
  #[default]
  Blank,
  Loading,
  NoResults,
  HasResults(Rows),
  Explain(Text<'a>),
  Error(eyre::Report),
  Cancelled,
  RowsAffected(u64),
  StatementCompleted(Statement),
}

#[derive(Clone, Debug)]
pub struct ExplainOffsets {
  pub y_offset: u16,
  pub x_offset: u16,
}

pub trait SettableDataTable<'a> {
  /// Apply query results. Returns `true` when a result tab was appended
  /// (including when the cap dropped the oldest so the count stays at 10).
  fn set_data_state(
    &mut self,
    data: Option<Result<Rows>>,
    statement_type: Option<Statement>,
  ) -> bool;
  fn set_tab_sql(&mut self, sql: Option<&str>);
  fn set_loading(&mut self);
  fn set_cancelled(&mut self);
  fn result_tab_count(&self) -> usize;
  fn dismiss_overlay(&mut self);
  fn clear_result_tabs(&mut self);
}

pub trait DataComponent<'a>: Component + SettableDataTable<'a> {}
impl<'a, T> DataComponent<'a> for T where T: Component + SettableDataTable<'a> {}

struct ResultTab<'a> {
  label: String,
  state: DataState<'a>,
  scrollable: ScrollTable<'a>,
  explain_scroll: Option<ExplainOffsets>,
  explain_width: u16,
  explain_height: u16,
  explain_max_x_offset: u16,
  explain_max_y_offset: u16,
}

impl<'a> ResultTab<'a> {
  fn empty() -> Self {
    Self {
      label: String::new(),
      state: DataState::Blank,
      scrollable: ScrollTable::default(),
      explain_scroll: None,
      explain_width: 0,
      explain_height: 0,
      explain_max_x_offset: 0,
      explain_max_y_offset: 0,
    }
  }
}

/// Maps a click column to a result tab using the same layout as ratatui `Tabs`
/// with `padding(" ", "")` and `divider(" ")`.
fn result_tab_at(tabs_area: Rect, titles: &[impl AsRef<str>], column: u16) -> Option<usize> {
  if column < tabs_area.left() || column >= tabs_area.right() {
    return None;
  }
  let mut x = tabs_area.left();
  let last = titles.len().saturating_sub(1);
  for (i, title) in titles.iter().enumerate() {
    if x >= tabs_area.right() {
      break;
    }
    let mut width = UnicodeWidthStr::width(RESULT_TAB_PADDING_LEFT)
      .saturating_add(UnicodeWidthStr::width(title.as_ref()))
      .saturating_add(UnicodeWidthStr::width(RESULT_TAB_PADDING_RIGHT));
    if i != last {
      width = width.saturating_add(UnicodeWidthStr::width(RESULT_TAB_DIVIDER));
    }
    let end = x.saturating_add(width as u16).min(tabs_area.right());
    if column < end {
      return Some(i);
    }
    x = end;
  }
  None
}

fn title_span_width(text: &str) -> u16 {
  UnicodeWidthStr::width(text) as u16
}

/// Hit boxes for `Results` (including the nerd-font icon) and `Output` on the
/// Data pane Block title row (`area.y`, after the left border).
fn data_title_hit_rects(area: Rect, output_label: &str) -> (Rect, Rect) {
  let y = area.y;
  let mut x = area.x.saturating_add(1);
  let results_width = title_span_width(TITLE_ICON).saturating_add(title_span_width(TITLE_RESULTS));
  let results = Rect::new(x, y, results_width, 1);
  x = x.saturating_add(results_width).saturating_add(title_span_width(TITLE_DIVIDER));
  let output = Rect::new(x, y, title_span_width(output_label), 1);
  (results, output)
}

fn output_title_label(app_state: &AppState) -> String {
  match app_state.script_progress {
    Some((current, total)) => format!("Output {current}/{total}"),
    None => "Output".to_owned(),
  }
}

fn tab_segment_width(title: &str, trailing_divider: bool) -> usize {
  let mut width = UnicodeWidthStr::width(RESULT_TAB_PADDING_LEFT)
    .saturating_add(UnicodeWidthStr::width(title))
    .saturating_add(UnicodeWidthStr::width(RESULT_TAB_PADDING_RIGHT));
  if trailing_divider {
    width = width.saturating_add(UnicodeWidthStr::width(RESULT_TAB_DIVIDER));
  }
  width
}

fn result_tab_window_width(titles: &[impl AsRef<str>], start: usize, end: usize) -> usize {
  let mut used = 0usize;
  if start > 0 {
    used = used.saturating_add(UnicodeWidthStr::width(RESULT_TAB_LEFT_CHEVRON));
  }
  if end > start {
    let last = end.saturating_sub(1);
    for (i, title) in titles.iter().enumerate().take(end).skip(start) {
      used = used.saturating_add(tab_segment_width(title.as_ref(), i != last));
    }
  }
  if end < titles.len() {
    used = used.saturating_add(UnicodeWidthStr::width(RESULT_TAB_RIGHT_CHEVRON));
  }
  used
}

/// Visible `[start, end)` that always includes `selected`. Grows left first so
/// the newest tab stays the rightmost visible tab when it is selected.
fn result_tab_window(titles: &[impl AsRef<str>], selected: usize, width: u16) -> (usize, usize) {
  let len = titles.len();
  if len == 0 {
    return (0, 0);
  }
  let selected = selected.min(len.saturating_sub(1));
  let mut start = selected;
  let mut end = selected.saturating_add(1);
  while start > 0 && result_tab_window_width(titles, start.saturating_sub(1), end) <= width as usize
  {
    start = start.saturating_sub(1);
  }
  while end < len && result_tab_window_width(titles, start, end.saturating_add(1)) <= width as usize
  {
    end = end.saturating_add(1);
  }
  (start, end)
}

#[derive(Default)]
pub struct Data<'a> {
  command_tx: Option<UnboundedSender<Action>>,
  config: Config,
  tabs: Vec<ResultTab<'a>>,
  selected: usize,
  overlay: DataState<'a>,
  view: DataPaneView,
  output_offset: u16,
  tab_strip: Option<Rect>,
  tab_start: usize,
  tab_end: usize,
  left_chevron: Option<Rect>,
  right_chevron: Option<Rect>,
  results_title: Option<Rect>,
  output_title: Option<Rect>,
  next_tab_number: usize,
  pending_tab_sql: Option<String>,
}

fn error_text(error: &eyre::Report) -> String {
  format!("{error:#}")
}

fn format_execution_log(lines: &[ExecutionLogLine], theme: &Theme) -> Text<'static> {
  let mut out = Vec::new();
  for line in lines {
    match line {
      ExecutionLogLine::Separator(text) => {
        out.push(Line::from(Span::styled(text.clone(), Style::default().fg(theme.muted))));
      },
      ExecutionLogLine::Entry(entry) => {
        let time = entry.timestamp.format("%H:%M:%S");
        out.push(Line::from(vec![
          Span::styled(format!("[{time}] "), Style::new().dim()),
          Span::raw(entry.sql_preview.clone()),
        ]));
        let duration = format_duration(entry.duration);
        match &entry.status {
          LogStatus::Ok => {
            let rows = match entry.rows {
              Some(1) => "1 row".to_owned(),
              Some(n) => format!("{n} rows"),
              None => "ok".to_owned(),
            };
            out.push(Line::from(Span::styled(
              format!("           {rows}  {duration}"),
              Style::default().fg(theme.ok),
            )));
          },
          LogStatus::Error(message) => {
            out.push(Line::from(Span::styled(
              format!("           ERROR: {message}  {duration}"),
              Style::default().fg(theme.error),
            )));
          },
        }
      },
    }
  }
  Text::from(out)
}

impl<'a> Data<'a> {
  pub fn new() -> Self {
    Data {
      command_tx: None,
      view: DataPaneView::Results,
      output_offset: 0,
      config: Config::default(),
      tabs: Vec::new(),
      selected: 0,
      overlay: DataState::Blank,
      tab_strip: None,
      tab_start: 0,
      tab_end: 0,
      left_chevron: None,
      right_chevron: None,
      results_title: None,
      output_title: None,
      next_tab_number: 1,
      pending_tab_sql: None,
    }
  }

  fn should_show_overlay(&self) -> bool {
    match &self.overlay {
      DataState::Loading | DataState::Error(_) | DataState::Cancelled => true,
      DataState::RowsAffected(_) | DataState::StatementCompleted(_) | DataState::Blank => {
        self.tabs.is_empty()
      },
      DataState::HasResults(_) | DataState::NoResults | DataState::Explain(_) => false,
    }
  }

  fn selected_tab_mut(&mut self) -> Option<&mut ResultTab<'a>> {
    self.tabs.get_mut(self.selected)
  }

  fn tab_titles(&self) -> Vec<String> {
    self.tabs.iter().map(|tab| tab.label.clone()).collect()
  }

  fn visible_tab_titles(&self) -> Vec<String> {
    let start = self.tab_start.min(self.tabs.len());
    let end = self.tab_end.min(self.tabs.len()).max(start);
    self.tabs[start..end].iter().map(|tab| tab.label.clone()).collect()
  }

  fn store_title_hits(&mut self, area: Rect, app_state: &AppState) {
    let (results, output) = data_title_hit_rects(area, &output_title_label(app_state));
    self.results_title = Some(results);
    self.output_title = Some(output);
  }

  fn clear_strip_hits(&mut self) {
    self.tab_strip = None;
    self.left_chevron = None;
    self.right_chevron = None;
    self.tab_start = 0;
    self.tab_end = 0;
  }

  fn focus_data_if_needed(app_state: &AppState) -> Option<Action> {
    if app_state.focus == Focus::Data { None } else { Some(Action::FocusData) }
  }

  fn push_result_tab(&mut self, mut tab: ResultTab<'a>) {
    if self.next_tab_number < 1 {
      self.next_tab_number = 1;
    }
    if tab.label.is_empty() {
      let fallback_n = self.next_tab_number;
      tab.label = match self.pending_tab_sql.take() {
        Some(sql) => format_result_tab_label(&sql, fallback_n),
        None => format!("Result {fallback_n}"),
      };
    } else {
      self.pending_tab_sql = None;
    }
    self.next_tab_number = self.next_tab_number.saturating_add(1);
    if self.tabs.len() >= MAX_RESULT_TABS {
      self.tabs.remove(0);
    }
    self.tabs.push(tab);
    self.selected = self.tabs.len() - 1;
    self.overlay = DataState::Blank;
  }

  fn select_result_tab(&mut self, index: usize) {
    if index < self.tabs.len() {
      self.selected = index;
      self.overlay = DataState::Blank;
    }
  }

  fn select_prev_result_tab(&mut self) {
    let count = self.tabs.len();
    if count <= 1 {
      return;
    }
    self.selected = if self.selected == 0 { count - 1 } else { self.selected - 1 };
    self.overlay = DataState::Blank;
  }

  fn select_next_result_tab(&mut self) {
    let count = self.tabs.len();
    if count <= 1 {
      return;
    }
    self.selected = (self.selected + 1) % count;
    self.overlay = DataState::Blank;
  }

  fn close_selected_result_tab(&mut self) {
    if self.tabs.is_empty() {
      return;
    }
    self.tabs.remove(self.selected);
    if self.tabs.is_empty() {
      self.selected = 0;
    } else if self.selected >= self.tabs.len() {
      self.selected = self.tabs.len() - 1;
    }
    self.overlay = DataState::Blank;
  }

  pub fn scroll(&mut self, direction: ScrollDirection) {
    if self.should_show_overlay() {
      return;
    }
    let Some(tab) = self.selected_tab_mut() else {
      return;
    };
    if let DataState::Explain(_) = tab.state {
      if let Some(offsets) = tab.explain_scroll.clone() {
        match direction {
          ScrollDirection::Up => {
            tab.explain_scroll = Some(ExplainOffsets {
              y_offset: offsets.y_offset.saturating_sub(1),
              x_offset: offsets.x_offset,
            });
          },
          ScrollDirection::Down => {
            tab.explain_scroll = Some(ExplainOffsets {
              y_offset: offsets.y_offset.saturating_add(1),
              x_offset: offsets.x_offset,
            });
          },
          ScrollDirection::Left => {
            tab.explain_scroll = Some(ExplainOffsets {
              y_offset: offsets.y_offset,
              x_offset: offsets.x_offset.saturating_sub(2),
            });
          },
          ScrollDirection::Right => {
            tab.explain_scroll = Some(ExplainOffsets {
              y_offset: offsets.y_offset,
              x_offset: offsets.x_offset.saturating_add(2),
            });
          },
        };
      }
    } else if let DataState::HasResults(_) = tab.state {
      tab.scrollable.scroll(direction);
    }
  }

  pub fn top(&mut self) {
    if self.should_show_overlay() {
      return;
    }
    let Some(tab) = self.selected_tab_mut() else {
      return;
    };
    if let DataState::Explain(_) = tab.state {
      match tab.explain_scroll {
        Some(ExplainOffsets { x_offset, .. }) => {
          tab.explain_scroll = Some(ExplainOffsets { y_offset: 0, x_offset });
        },
        _ => {
          tab.explain_scroll = Some(ExplainOffsets { y_offset: 0, x_offset: 0 });
        },
      }
    } else if let DataState::HasResults(_) = tab.state {
      tab.scrollable.top_row();
    }
  }

  pub fn bottom(&mut self) {
    if self.should_show_overlay() {
      return;
    }
    let Some(tab) = self.selected_tab_mut() else {
      return;
    };
    if let DataState::Explain(_) = tab.state {
      match tab.explain_scroll {
        Some(ExplainOffsets { x_offset, .. }) => {
          tab.explain_scroll =
            Some(ExplainOffsets { y_offset: tab.explain_max_y_offset, x_offset });
        },
        _ => {
          tab.explain_scroll =
            Some(ExplainOffsets { y_offset: tab.explain_max_y_offset, x_offset: 0 });
        },
      }
    } else if let DataState::HasResults(_) = tab.state {
      tab.scrollable.bottom_row();
    }
  }

  pub fn left(&mut self) {
    if self.should_show_overlay() {
      return;
    }
    let Some(tab) = self.selected_tab_mut() else {
      return;
    };
    if let DataState::Explain(_) = tab.state {
      match tab.explain_scroll {
        Some(ExplainOffsets { y_offset, .. }) => {
          tab.explain_scroll = Some(ExplainOffsets { y_offset, x_offset: 0 });
        },
        _ => {
          tab.explain_scroll = Some(ExplainOffsets { y_offset: 0, x_offset: 0 });
        },
      }
    } else if let DataState::HasResults(_) = tab.state {
      tab.scrollable.first_column();
    }
  }

  pub fn right(&mut self) {
    if self.should_show_overlay() {
      return;
    }
    let Some(tab) = self.selected_tab_mut() else {
      return;
    };
    if let DataState::Explain(_) = tab.state {
      match tab.explain_scroll {
        Some(ExplainOffsets { y_offset, .. }) => {
          tab.explain_scroll =
            Some(ExplainOffsets { y_offset, x_offset: tab.explain_max_x_offset });
        },
        _ => {
          tab.explain_scroll =
            Some(ExplainOffsets { y_offset: 0, x_offset: tab.explain_max_x_offset });
        },
      }
    } else if let DataState::HasResults(_) = tab.state {
      tab.scrollable.last_column();
    }
  }

  fn column_widths(&self, rows: &Rows) -> Vec<u16> {
    if self.config.settings.data_compact_columns.unwrap_or(false) {
      Self::compact_column_widths(rows)
    } else {
      vec![MAX_COLUMN_WIDTH; rows.headers.len()]
    }
  }

  fn compact_column_widths(rows: &Rows) -> Vec<u16> {
    let column_count = rows.headers.len();
    if column_count == 0 {
      return Vec::new();
    }
    let mut widths = vec![0_usize; column_count];
    for (index, header) in rows.headers.iter().enumerate() {
      widths[index] =
        Self::cell_display_width(&header.name).max(Self::cell_display_width(&header.type_name));
    }
    for row in &rows.rows {
      for (index, value) in row.iter().enumerate().take(column_count) {
        widths[index] = widths[index].max(Self::cell_display_width(value));
      }
    }
    widths
      .into_iter()
      .map(|len| {
        let len_with_padding = len.saturating_add(1);
        let clamped = std::cmp::min(len_with_padding, MAX_COLUMN_WIDTH as usize);
        std::cmp::max(1, clamped) as u16
      })
      .collect()
  }

  fn cell_display_width(value: &str) -> usize {
    // stop once the cap is reached: a TEXT or JSON cell can be far longer than
    // any column we will ever draw, and only the capped value is used
    let mut width = 0_usize;
    for grapheme in value.graphemes(true) {
      width = width.saturating_add(grapheme.width());
      if width >= MAX_COLUMN_WIDTH as usize {
        return MAX_COLUMN_WIDTH as usize;
      }
    }
    width
  }

  fn clamp_render_text(value: &str, max_width: usize) -> String {
    if max_width == 0 || value.is_empty() {
      return String::new();
    }
    let mut width_seen = 0_usize;
    // measure per grapheme, not per char: a ZWJ sequence such as a family emoji
    // is one glyph whose width is less than the sum of its parts, and splitting
    // it would drop the rest of the value
    for (idx, grapheme) in value.grapheme_indices(true) {
      let grapheme_width = grapheme.width();
      if width_seen.saturating_add(grapheme_width) > max_width {
        return value[..idx].to_owned();
      }
      width_seen = width_seen.saturating_add(grapheme_width);
    }
    value.to_owned()
  }

  fn preview_text(value: &str, max_chars: usize) -> String {
    if max_chars == 0 || value.is_empty() {
      return String::new();
    }
    let mut chars_seen = 0_usize;
    for (idx, _) in value.char_indices() {
      if chars_seen == max_chars {
        let mut preview = value[..idx].to_owned();
        preview.push_str("...");
        return preview;
      }
      chars_seen = chars_seen.saturating_add(1);
    }
    value.to_owned()
  }

  fn selected_result_row_count(&self) -> Option<i64> {
    if self.should_show_overlay() {
      return None;
    }
    match self.tabs.get(self.selected).map(|tab| &tab.state) {
      Some(DataState::HasResults(rows)) => Some(rows.rows.len() as i64),
      _ => None,
    }
  }

  fn yank_visible(&mut self) -> Result<()> {
    let tx = self.command_tx.clone().unwrap();
    if self.should_show_overlay() {
      if let DataState::Error(err) = &self.overlay {
        tx.send(Action::CopyData(error_text(err)))?;
      }
      return Ok(());
    }
    let Some(tab) = self.tabs.get_mut(self.selected) else {
      return Ok(());
    };
    match &tab.state {
      DataState::HasResults(Rows { rows, .. }) => {
        let should_render_as_paragraph =
          rows.len() == 1 && rows.first().is_some_and(|row| row.len() == 1);
        if should_render_as_paragraph {
          let cell = rows.first().and_then(|row| row.first()).cloned().unwrap_or_default();
          tx.send(Action::CopyData(cell))?;
          tab.scrollable.transition_selection_mode(Some(SelectionMode::Copied));
        } else {
          let (x, y) = tab.scrollable.get_cell_offsets();
          let row = &rows[y];
          match tab.scrollable.get_selection_mode() {
            Some(SelectionMode::Row) => {
              let row_string = row.join(", ");
              tx.send(Action::CopyData(row_string))?;
              tab.scrollable.transition_selection_mode(Some(SelectionMode::Copied));
            },
            Some(SelectionMode::Cell) => {
              if tab.scrollable.is_gutter_selected() {
                tx.send(Action::CopyData((y + 1).to_string()))?;
                tab.scrollable.transition_selection_mode(Some(SelectionMode::Copied));
              } else if let Some(cell) = row.get(x) {
                tx.send(Action::CopyData(cell.clone()))?;
                tab.scrollable.transition_selection_mode(Some(SelectionMode::Copied));
              }
            },
            _ => {},
          }
        }
      },
      DataState::Explain(text) => {
        tx.send(Action::CopyData(text.to_string()))?;
        tab.scrollable.transition_selection_mode(Some(SelectionMode::Copied));
      },
      _ => {},
    }
    Ok(())
  }

  fn results_title_extra(&self) -> String {
    if self.should_show_overlay() {
      return String::new();
    }
    let Some(tab) = self.tabs.get(self.selected) else {
      return String::new();
    };
    if let DataState::HasResults(Rows { rows, .. }) = &tab.state {
      let (x, y) = tab.scrollable.get_cell_offsets();
      let row = rows.get(y);
      return match tab.scrollable.get_selection_mode() {
        Some(SelectionMode::Row) => {
          format!(" (row {} of {})", y.saturating_add(1), rows.len())
        },
        Some(SelectionMode::Cell) => {
          let cell = if tab.scrollable.is_gutter_selected() {
            (y.saturating_add(1)).to_string()
          } else {
            row
              .and_then(|row| row.get(x))
              .map(|c| Self::preview_text(c, TITLE_CELL_PREVIEW_MAX_CHARS))
              .unwrap_or_default()
          };
          format!(" (row {} of {}) - {} ", y.saturating_add(1), rows.len(), cell)
        },
        Some(SelectionMode::Copied) => format!(" ({} rows) - copied! ", rows.len()),
        _ => format!(" ({} rows)", rows.len()),
      };
    }
    if matches!(tab.scrollable.get_selection_mode(), Some(SelectionMode::Copied)) {
      " - copied! ".to_owned()
    } else {
      String::new()
    }
  }

  fn pane_title_line(&self, focus_hint: &str, extra: &str, app_state: &AppState) -> Line<'static> {
    let results_style =
      if self.view == DataPaneView::Results { Style::new().reversed() } else { Style::new().dim() };
    let output_style =
      if self.view == DataPaneView::Output { Style::new().reversed() } else { Style::new().dim() };
    let output_label = output_title_label(app_state);
    let mut spans = vec![
      Span::raw(TITLE_ICON),
      Span::styled(TITLE_RESULTS, results_style),
      Span::raw(TITLE_DIVIDER),
      Span::styled(output_label, output_style),
      Span::raw(focus_hint.to_owned()),
    ];
    if !extra.is_empty() {
      spans.push(Span::raw(extra.to_owned()));
    }
    Line::from(spans)
  }
}

impl<'a> SettableDataTable<'a> for Data<'a> {
  fn set_data_state(
    &mut self,
    data: Option<Result<Rows>>,
    statement_type: Option<Statement>,
  ) -> bool {
    let mut tab = ResultTab::empty();
    let appended = match data {
      Some(Ok(rows)) => {
        if rows.rows.is_empty() && rows.rows_affected.is_some_and(|n| n > 0) {
          self.overlay = DataState::RowsAffected(rows.rows_affected.unwrap());
          false
        } else if rows.rows.is_empty()
          && statement_type.is_some()
          && !matches!(statement_type, Some(Statement::Query(_)))
        {
          self.overlay = DataState::StatementCompleted(statement_type.unwrap());
          false
        } else if rows.rows.is_empty() {
          tab.state = DataState::NoResults;
          self.push_result_tab(tab);
          true
        } else if is_single_column_explain(&statement_type, &rows) {
          let lines = explain_plan_lines(&rows);
          tab.explain_width = lines.iter().fold(0_u16, |acc, line| acc.max(line.len() as u16));
          tab.explain_height = lines.len() as u16;
          tab.explain_scroll = Some(ExplainOffsets { y_offset: 0, x_offset: 0 });
          tab.state = DataState::Explain(Text::from_iter(lines));
          self.push_result_tab(tab);
          true
        } else {
          let row_spacing_enabled = self.config.settings.data_row_spacer.unwrap_or(false);
          let row_bottom_margin: u16 = if row_spacing_enabled { 1 } else { 0 };
          let header_height: u16 = 2;
          let data_row_offset = header_height.saturating_add(row_bottom_margin);
          let row_stride = 1_u16.saturating_add(row_bottom_margin);
          let gutter_width = row_number_width(rows.rows.len());
          let mut column_widths = vec![gutter_width];
          column_widths.extend(self.column_widths(&rows));
          let line_number = self.config.theme.line_number;
          let mut header_cells = vec![Cell::from(Text::from(vec![
            Line::styled("#", Style::default().fg(line_number)),
            Line::default(),
          ]))];
          header_cells.extend(rows.headers.iter().enumerate().map(|(index, h)| {
            let col_width =
              column_widths.get(index + 1).copied().unwrap_or(MAX_COLUMN_WIDTH) as usize;
            let header_name = Self::clamp_render_text(&h.name, col_width);
            let header_type = Self::clamp_render_text(&h.type_name, col_width);
            Cell::from(format!("{header_name}\n{header_type}"))
          }));
          let header_row =
            Row::new(header_cells).height(header_height).bottom_margin(row_bottom_margin);
          let gutter_digits = gutter_width as usize;
          let value_rows = rows.rows.iter().enumerate().map(|(row_index, r)| {
            let mut cells = vec![Cell::from(Span::styled(
              format!("{:>width$}", row_index + 1, width = gutter_digits),
              Style::default().fg(line_number),
            ))];
            cells.extend(r.iter().enumerate().map(|(index, value)| {
              let col_width =
                column_widths.get(index + 1).copied().unwrap_or(MAX_COLUMN_WIDTH) as usize;
              Cell::from(Self::clamp_render_text(value, col_width))
            }));
            Row::new(cells).bottom_margin(row_bottom_margin)
          });
          let buf_table = Table::new(value_rows, column_widths.clone())
            .header(header_row)
            .style(Style::default())
            .column_spacing(COLUMN_SPACING)
            .row_highlight_style(
              Style::default().fg(self.config.theme.selection).reversed().bold(),
            );
          tab.scrollable.set_table(
            buf_table,
            column_widths,
            rows.rows.len(),
            data_row_offset,
            row_stride,
            true,
          );
          tab.state = DataState::HasResults(rows);
          self.push_result_tab(tab);
          true
        }
      },
      Some(Err(e)) => {
        self.overlay = DataState::Error(e);
        false
      },
      _ => {
        if self.tabs.is_empty() {
          self.overlay = DataState::Blank;
        }
        false
      },
    };
    if !appended {
      self.pending_tab_sql = None;
    }
    appended
  }

  fn set_tab_sql(&mut self, sql: Option<&str>) {
    self.pending_tab_sql = sql.map(str::to_owned);
  }

  fn set_loading(&mut self) {
    self.overlay = DataState::Loading;
  }

  fn set_cancelled(&mut self) {
    self.overlay = DataState::Cancelled;
  }

  fn result_tab_count(&self) -> usize {
    self.tabs.len()
  }

  fn dismiss_overlay(&mut self) {
    self.overlay = DataState::Blank;
  }

  fn clear_result_tabs(&mut self) {
    self.tabs.clear();
    self.selected = 0;
    self.next_tab_number = 1;
    self.pending_tab_sql = None;
    self.overlay = DataState::Blank;
    self.view = DataPaneView::Results;
    self.output_offset = 0;
  }
}

impl Component for Data<'_> {
  fn footer_status(&self, _app_state: &AppState) -> Option<String> {
    Some(match self.view {
      DataPaneView::Results => "Results".to_owned(),
      DataPaneView::Output => "Output".to_owned(),
    })
  }

  fn register_action_handler(&mut self, tx: UnboundedSender<Action>) -> Result<()> {
    self.command_tx = Some(tx);
    Ok(())
  }

  fn register_config_handler(&mut self, config: Config) -> Result<()> {
    self.config = config;
    Ok(())
  }

  fn handle_mouse_events(
    &mut self,
    mouse: crossterm::event::MouseEvent,
    app_state: &AppState,
  ) -> Result<Option<Action>> {
    let position = Position::new(mouse.column, mouse.row);
    if matches!(mouse.kind, MouseEventKind::Up(_)) {
      if let Some(rect) = self.results_title
        && rect.contains(position)
      {
        self.view = DataPaneView::Results;
        return Ok(Self::focus_data_if_needed(app_state));
      }
      if let Some(rect) = self.output_title
        && rect.contains(position)
      {
        self.view = DataPaneView::Output;
        self.output_offset = u16::MAX;
        return Ok(Self::focus_data_if_needed(app_state));
      }
      if self.view == DataPaneView::Results && !self.tabs.is_empty() {
        if let Some(left) = self.left_chevron
          && left.contains(position)
          && self.tab_start > 0
        {
          self.select_result_tab(self.tab_start.saturating_sub(1));
          return Ok(Self::focus_data_if_needed(app_state));
        }
        if let Some(right) = self.right_chevron
          && right.contains(position)
          && self.tab_end < self.tabs.len()
        {
          self.select_result_tab(self.tab_end);
          return Ok(Self::focus_data_if_needed(app_state));
        }
        if let Some(strip) = self.tab_strip
          && strip.contains(position)
        {
          let titles = self.visible_tab_titles();
          if let Some(index) = result_tab_at(strip, &titles, mouse.column) {
            self.select_result_tab(self.tab_start.saturating_add(index));
            return Ok(Self::focus_data_if_needed(app_state));
          }
        }
      }
      if self.view == DataPaneView::Results
        && !self.should_show_overlay()
        && let Some(tab) = self.tabs.get_mut(self.selected)
        && matches!(tab.state, DataState::HasResults(_))
        && let Some(hit) = tab.scrollable.hit_test(mouse.column, mouse.row)
      {
        tab.scrollable.select_hit(hit);
        return Ok(Self::focus_data_if_needed(app_state));
      }
    }
    if app_state.focus != Focus::Data {
      return Ok(None);
    }
    match mouse.kind {
      MouseEventKind::ScrollDown => {
        self.scroll(ScrollDirection::Down);
      },
      MouseEventKind::ScrollUp => {
        self.scroll(ScrollDirection::Up);
      },
      MouseEventKind::ScrollLeft => {
        self.scroll(ScrollDirection::Left);
      },
      MouseEventKind::ScrollRight => {
        self.scroll(ScrollDirection::Right);
      },
      _ => {},
    };
    Ok(None)
  }

  fn handle_key_events(&mut self, key: KeyEvent, app_state: &AppState) -> Result<Option<Action>> {
    if app_state.focus != Focus::Data {
      return Ok(None);
    }
    let input = Input::from(key);
    if self.view == DataPaneView::Output {
      match input {
        Input { key: Key::Char('j'), .. } | Input { key: Key::Down, .. } => {
          self.output_offset = self.output_offset.saturating_add(1);
          return Ok(None);
        },
        Input { key: Key::Char('k'), .. } | Input { key: Key::Up, .. } => {
          self.output_offset = self.output_offset.saturating_sub(1);
          return Ok(None);
        },
        Input { key: Key::Char('G'), .. } => {
          self.output_offset = u16::MAX;
          return Ok(None);
        },
        Input { key: Key::Char('g'), .. } => {
          self.output_offset = 0;
          return Ok(None);
        },
        _ => {},
      }
    }
    match input {
      Input { key: Key::Char('F'), .. } => {
        self.command_tx.clone().unwrap().send(Action::ToggleDataFullscreen)?;
      },
      Input { key: Key::Char('P'), .. } => {
        if let Some(n) = self.selected_result_row_count() {
          self.command_tx.clone().unwrap().send(Action::RequestExportData(n))?;
        }
      },
      Input { key: Key::Right, .. } | Input { key: Key::Char('l'), .. } => {
        self.scroll(ScrollDirection::Right);
      },
      Input { key: Key::Left, .. } | Input { key: Key::Char('h'), .. } => {
        self.scroll(ScrollDirection::Left);
      },
      Input { key: Key::Down, .. } | Input { key: Key::Char('j'), .. } => {
        self.scroll(ScrollDirection::Down);
      },
      Input { key: Key::Up, .. } | Input { key: Key::Char('k'), .. } => {
        self.scroll(ScrollDirection::Up);
      },
      Input { key: Key::Char('e'), .. } | Input { key: Key::Char('w'), .. } => {
        if let Some(tab) = self.selected_tab_mut() {
          tab.scrollable.next_column();
        }
      },
      Input { key: Key::Char('b'), ctrl: false, .. } => {
        if let Some(tab) = self.selected_tab_mut() {
          tab.scrollable.prev_column();
        }
      },
      Input { key: Key::Char('g'), .. } => {
        self.top();
      },
      Input { key: Key::Char('G'), .. } => {
        self.bottom();
      },
      Input { key: Key::Char('0'), .. } => {
        self.left();
      },
      Input { key: Key::Char('$'), .. } => {
        self.right();
      },
      Input { key: Key::Char('{'), .. }
      | Input { key: Key::Char('b'), ctrl: true, .. }
      | Input { key: Key::PageUp, .. } => {
        if let Some(tab) = self.selected_tab_mut() {
          tab.scrollable.pg_up();
        }
      },
      Input { key: Key::Char('}'), .. }
      | Input { key: Key::Char('f'), ctrl: true, .. }
      | Input { key: Key::PageDown, .. } => {
        if let Some(tab) = self.selected_tab_mut() {
          tab.scrollable.pg_down();
        }
      },
      Input { key: Key::Char('v'), .. } => {
        if let Some(tab) = self.selected_tab_mut() {
          tab.scrollable.transition_selection_mode(Some(SelectionMode::Cell));
        }
      },
      Input { key: Key::Char('V'), .. } => {
        if let Some(tab) = self.selected_tab_mut() {
          tab.scrollable.transition_selection_mode(Some(SelectionMode::Row));
        }
      },
      Input { key: Key::Enter, .. } => {
        if let Some(tab) = self.selected_tab_mut() {
          match tab.scrollable.get_selection_mode() {
            Some(SelectionMode::Row) => {
              tab.scrollable.transition_selection_mode(Some(SelectionMode::Cell));
            },
            None | Some(SelectionMode::Copied) => {
              tab.scrollable.transition_selection_mode(Some(SelectionMode::Row));
            },
            _ => {},
          };
        }
      },
      Input { key: Key::Backspace, .. } => {
        if let Some(tab) = self.selected_tab_mut() {
          match tab.scrollable.get_selection_mode() {
            Some(SelectionMode::Row) => {
              tab.scrollable.transition_selection_mode(None);
            },
            Some(SelectionMode::Cell) => {
              tab.scrollable.transition_selection_mode(Some(SelectionMode::Row));
            },
            _ => {},
          };
        }
      },
      Input { key: Key::Char('y'), .. } => {
        self.yank_visible()?;
      },
      Input { key: Key::Char('Y'), .. } => {
        if let Some(n) = self.selected_result_row_count() {
          self.command_tx.clone().unwrap().send(Action::RequestYankAll(n))?;
        }
      },
      Input { key: Key::Esc, .. } => {
        if let Some(tab) = self.selected_tab_mut() {
          tab.scrollable.transition_selection_mode(None);
        }
      },
      _ => {},
    };
    Ok(None)
  }

  fn update(&mut self, action: Action, app_state: &AppState) -> Result<Option<Action>> {
    match action {
      Action::ShowDataOutput => {
        self.view = DataPaneView::Output;
        self.output_offset = u16::MAX;
      },
      Action::ShowDataResults => {
        self.view = DataPaneView::Results;
      },
      Action::PrevResultTab => {
        if self.view == DataPaneView::Results {
          self.select_prev_result_tab();
        }
      },
      Action::NextResultTab => {
        if self.view == DataPaneView::Results {
          self.select_next_result_tab();
        }
      },
      Action::CloseResultTab => {
        if self.view == DataPaneView::Results {
          self.close_selected_result_tab();
        }
      },
      Action::ExportData(format, headers) => {
        let rows = if self.should_show_overlay() {
          None
        } else {
          self.tabs.get(self.selected).and_then(|tab| match &tab.state {
            DataState::HasResults(rows) => Some(rows),
            _ => None,
          })
        };
        let Some(rows) = rows else {
          self.command_tx.clone().unwrap().send(Action::ExportDataFinished)?;
          return Ok(None);
        };
        let name = format!(
          "rainfrog_export_{}_rows_{}.{}",
          rows.rows.len(),
          chrono::Utc::now().timestamp(),
          export_extension(format)
        );
        let bytes = export_rows(rows, format, headers)?;
        let dir = get_export_dir();
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(name), bytes)?;
        self.command_tx.clone().unwrap().send(Action::ExportDataFinished)?;
      },
      Action::YankAll => {
        if self.should_show_overlay() {
          return Ok(None);
        }
        let yanked = {
          let Some(tab) = self.tabs.get(self.selected) else {
            return Ok(None);
          };
          let DataState::HasResults(rows) = &tab.state else {
            return Ok(None);
          };
          TableForYank::new(rows, app_state).yank()
        };
        self.command_tx.clone().unwrap().send(Action::CopyData(yanked))?;
        if let Some(tab) = self.selected_tab_mut() {
          tab.scrollable.transition_selection_mode(Some(SelectionMode::Copied));
        }
      },
      _ => {},
    }
    Ok(None)
  }

  fn draw(&mut self, f: &mut Frame<'_>, area: Rect, app_state: &AppState) -> Result<()> {
    let focused = app_state.focus == Focus::Data;
    let focus_hint = self
      .config
      .keybindings
      .hint_for_action(app_state.focus, &Action::FocusData, "<alt+3>")
      .map_or_else(String::new, |hint| format!(" {}", format_footer_key_hint(&hint)));
    self.store_title_hits(area, app_state);
    if self.view == DataPaneView::Output {
      self.clear_strip_hits();
      let block = Block::default()
        .borders(Borders::ALL)
        .border_style(app_state.theme.focused_border(focused))
        .title(self.pane_title_line(&focus_hint, "", app_state));
      let text = format_execution_log(&app_state.execution_log, &app_state.theme);
      let line_count = text.lines.len() as u16;
      let inner_height = block.inner(area).height;
      let max_offset = line_count.saturating_sub(inner_height);
      if self.output_offset == u16::MAX {
        self.output_offset = max_offset;
      } else {
        self.output_offset = self.output_offset.min(max_offset);
      }
      let paragraph = Paragraph::new(text).block(block).scroll((self.output_offset, 0));
      f.render_widget(paragraph, area);
      return Ok(());
    }

    let extra = self.results_title_extra();
    let block = Block::default()
      .borders(Borders::ALL)
      .border_style(app_state.theme.focused_border(focused))
      .title(self.pane_title_line(&focus_hint, &extra, app_state));
    let inner_area = block.inner(area);
    f.render_widget(block, area);

    let content = if self.tabs.is_empty() {
      self.clear_strip_hits();
      inner_area
    } else {
      let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Fill(1)])
        .split(inner_area);
      self.draw_result_tab_strip(f, chunks[0], app_state);
      chunks[1]
    };

    if self.should_show_overlay() {
      self.draw_overlay(f, content, app_state)?;
    } else if self.tabs.is_empty() {
      self.draw_blank(f, content)?;
    } else {
      self.clamp_explain_offsets(content);
      self.draw_selected_tab(f, content, app_state)?;
    }

    Ok(())
  }
}

impl<'a> Data<'a> {
  fn draw_result_tab_strip(&mut self, f: &mut Frame<'_>, area: Rect, app_state: &AppState) {
    let titles = self.tab_titles();
    let (start, end) = result_tab_window(&titles, self.selected, area.width);
    self.tab_start = start;
    self.tab_end = end;
    let show_left = start > 0;
    let show_right = end < titles.len();
    let mut constraints = Vec::new();
    if show_left {
      constraints.push(Constraint::Length(title_span_width(RESULT_TAB_LEFT_CHEVRON)));
    }
    constraints.push(Constraint::Fill(1));
    if show_right {
      constraints.push(Constraint::Length(title_span_width(RESULT_TAB_RIGHT_CHEVRON)));
    }
    let parts =
      Layout::default().direction(Direction::Horizontal).constraints(constraints).split(area);
    let mut part = 0usize;
    if show_left {
      self.left_chevron = Some(parts[part]);
      f.render_widget(
        Paragraph::new(RESULT_TAB_LEFT_CHEVRON).style(Style::new().fg(app_state.theme.muted)),
        parts[part],
      );
      part += 1;
    } else {
      self.left_chevron = None;
    }
    let strip = parts[part];
    self.tab_strip = Some(strip);
    if show_right {
      let right = part.saturating_add(1);
      self.right_chevron = Some(parts[right]);
      f.render_widget(
        Paragraph::new(RESULT_TAB_RIGHT_CHEVRON).style(Style::new().fg(app_state.theme.muted)),
        parts[right],
      );
    } else {
      self.right_chevron = None;
    }
    let visible = self.visible_tab_titles();
    let selected = self.selected.saturating_sub(start);
    let tabs = Tabs::new(visible)
      .highlight_style(Style::new().fg(app_state.theme.focus).reversed())
      .select(selected.min(end.saturating_sub(start).saturating_sub(1)))
      .padding(RESULT_TAB_PADDING_LEFT, RESULT_TAB_PADDING_RIGHT)
      .divider(RESULT_TAB_DIVIDER);
    f.render_widget(tabs, strip);
  }

  fn clamp_explain_offsets(&mut self, area: Rect) {
    let Some(tab) = self.selected_tab_mut() else {
      return;
    };
    tab.explain_max_x_offset = tab.explain_width.saturating_sub(area.width);
    tab.explain_max_y_offset = tab.explain_height.saturating_sub(area.height);
    if let Some(ExplainOffsets { y_offset, x_offset }) = tab.explain_scroll {
      tab.explain_scroll = Some(ExplainOffsets {
        y_offset: y_offset.min(tab.explain_max_y_offset),
        x_offset: x_offset.min(tab.explain_max_x_offset),
      });
    }
  }

  fn draw_blank(&self, f: &mut Frame<'_>, area: Rect) -> Result<()> {
    f.render_widget(
      Paragraph::new("Run a statement to see rows.")
        .style(Style::new().dim())
        .wrap(Wrap { trim: false }),
      area,
    );
    Ok(())
  }

  fn draw_overlay(&self, f: &mut Frame<'_>, area: Rect, app_state: &AppState) -> Result<()> {
    match &self.overlay {
      DataState::NoResults => {
        f.render_widget(Paragraph::new("No results.").wrap(Wrap { trim: false }), area);
      },
      DataState::StatementCompleted(statement) => {
        f.render_widget(
          Paragraph::new(format!(
            "{} statement completed",
            statement_type_string(Some(statement.clone()))
          ))
          .wrap(Wrap { trim: false }),
          area,
        );
      },
      DataState::RowsAffected(n) => {
        f.render_widget(
          Paragraph::new(format!("{} row{} affected", n, if *n == 1_u64 { "" } else { "s" }))
            .wrap(Wrap { trim: false }),
          area,
        );
      },
      DataState::Blank => {
        self.draw_blank(f, area)?;
      },
      DataState::Explain(_) | DataState::HasResults(_) => {},
      DataState::Error(e) => {
        f.render_widget(
          Paragraph::new(error_text(e))
            .style(Style::default().fg(app_state.theme.error))
            .wrap(Wrap { trim: true }),
          area,
        );
      },
      DataState::Loading => {
        let copy = match app_state.script_progress {
          Some((current, total)) => format!("Running {current}/{total}…"),
          None => "Loading…".to_owned(),
        };
        f.render_widget(
          Paragraph::new(Text::from(copy).fg(app_state.theme.ok)).wrap(Wrap { trim: false }),
          area,
        );
      },
      DataState::Cancelled => {
        f.render_widget(
          Paragraph::new(Text::from("Query cancelled.").fg(app_state.theme.warn))
            .wrap(Wrap { trim: false }),
          area,
        );
      },
    }
    Ok(())
  }

  fn draw_selected_tab(
    &mut self,
    f: &mut Frame<'_>,
    area: Rect,
    app_state: &AppState,
  ) -> Result<()> {
    let Some(tab) = self.tabs.get_mut(self.selected) else {
      return self.draw_blank(f, area);
    };
    match &tab.state {
      DataState::NoResults => {
        f.render_widget(Paragraph::new("No results.").wrap(Wrap { trim: false }), area);
      },
      DataState::Explain(text) => {
        let mut paragraph = Paragraph::new(text.clone());
        if let Some(offsets) = tab.explain_scroll.clone() {
          paragraph = paragraph.scroll((offsets.y_offset, offsets.x_offset));
          f.render_widget(paragraph, area);
          let vertical_scrollbar =
            Scrollbar::new(ScrollbarOrientation::VerticalRight).symbols(scrollbar::VERTICAL);
          let mut vertical_scrollbar_state = ScrollbarState::new(tab.explain_max_y_offset as usize)
            .position(offsets.y_offset as usize);
          let horizontal_scrollbar = Scrollbar::new(ScrollbarOrientation::HorizontalBottom)
            .symbols(scrollbar::HORIZONTAL)
            .thumb_symbol("▀");
          let mut horizontal_scrollbar_state =
            ScrollbarState::new(tab.explain_max_x_offset as usize)
              .position(offsets.x_offset as usize);
          match (tab.explain_max_x_offset, tab.explain_max_y_offset) {
            (0, 0) => {},
            (0, _) => {
              f.render_stateful_widget(vertical_scrollbar, area, &mut vertical_scrollbar_state);
            },
            (_, 0) => {
              f.render_stateful_widget(horizontal_scrollbar, area, &mut horizontal_scrollbar_state);
            },
            (_, _) => {
              f.render_stateful_widget(vertical_scrollbar, area, &mut vertical_scrollbar_state);
              f.render_stateful_widget(horizontal_scrollbar, area, &mut horizontal_scrollbar_state);
            },
          };
        } else {
          f.render_widget(paragraph, area);
        }
      },
      DataState::HasResults(rows) => {
        let should_render_as_paragraph = rows.headers.len() == 1
          && rows.rows.len() == 1
          && rows.rows.first().is_some_and(|row| row.len() == 1);
        if should_render_as_paragraph {
          let header = rows.headers.first();
          let column_name = header.map(|h| h.name.clone()).unwrap_or_else(|| "column".to_owned());
          let column_type =
            header.map(|h| h.type_name.clone()).unwrap_or_else(|| "unknown".to_owned());
          let value = rows.rows.first().and_then(|row| row.first()).cloned().unwrap_or_default();
          let paragraph_text = format!("{column_name}\n{column_type}\n\n{value}");
          f.render_widget(Paragraph::new(paragraph_text).wrap(Wrap { trim: false }), area);
        } else {
          tab.scrollable.draw(f, area, app_state)?;
        }
      },
      _ => {
        f.render_widget(
          Paragraph::new("Run a statement to see rows.")
            .style(Style::new().dim())
            .wrap(Wrap { trim: false }),
          area,
        );
      },
    }
    Ok(())
  }
}

struct TableForYank {
  sql: Vec<String>,
  table: Vec<VecDeque<String>>,
}

impl TableForYank {
  fn new(rows: &Rows, app_state: &AppState) -> Self {
    // history can be empty here: it is cleared with [D] in the history pane
    // while the results of the last query are still on screen
    let sql = app_state.history.first().map(|entry| entry.query_lines.clone()).unwrap_or_default();

    let headers: &Vec<String> = &rows.headers.iter().map(|h| h.name.clone()).collect();
    let rows = &rows.rows;

    let table = Self::to_columns(headers, rows);

    Self { sql, table }
  }

  fn yank(&mut self) -> String {
    let last_index = self.table.len() - 1;
    self
      .table
      .iter_mut()
      .enumerate()
      .for_each(|(index, col)| Self::format_column(col, index, last_index));

    let mut buff = String::new();

    for statement in &self.sql {
      buff.push_str(statement);
      buff.push('\n');
    }

    if !self.sql.is_empty() {
      buff.push('\n');
    }

    while let Some(col) = self.table.first() {
      if col.is_empty() {
        break;
      }

      for col in &mut self.table {
        if let Some(cell) = col.pop_front() {
          buff.push_str(&cell);
        }
      }
      buff.push('\n');
    }

    buff
  }

  fn format_column(col: &mut VecDeque<String>, index: usize, last_index: usize) {
    let width = col.iter().map(|s| s.width()).max().unwrap_or(1) + 1;

    let format_cell = |s: &str| {
      let prefix = if index == 0 { "" } else { "| " };
      let padding = if index == last_index {
        " ".repeat(0)
      } else {
        " ".repeat(width.saturating_sub(s.width()))
      };
      format!("{prefix}{s}{padding}")
    };

    col.iter_mut().for_each(|s| *s = format_cell(s));

    if let Some(header) = col.pop_front() {
      let div = if index == 0 {
        "-".repeat(width + if index == 0 { 0 } else { 1 })
      } else {
        format!("+{}", "-".repeat(width + 1))
      };
      col.push_front(div);
      col.push_front(header);
    }
  }

  fn to_columns(headers: &[String], rows: &[Vec<String>]) -> Vec<VecDeque<String>> {
    headers
      .iter()
      .enumerate()
      .map(|(i, h)| {
        let mut col: VecDeque<String> = VecDeque::from([h.clone()]);
        rows.iter().filter_map(|row| row.get(i)).cloned().for_each(|v| col.push_back(v));
        col
      })
      .collect()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::components::app_state_with_focus;
  use crate::database::Header;

  #[test]
  fn query_errors_are_rendered_and_copied_with_the_underlying_cause() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut data = Data::new();
    data.register_action_handler(tx).unwrap();
    let error = std::io::Error::new(std::io::ErrorKind::NotFound, "editor executable missing");
    data.set_data_state(
      Some(Err(eyre::Report::new(error).wrap_err("Failed to launch editor"))),
      None,
    );
    let state = app_state_with_focus(Focus::Data);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(100, 8)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    let expected = "Failed to launch editor: editor executable missing";
    assert!(rendered.contains(expected));

    data
      .handle_key_events(
        KeyEvent::new(crossterm::event::KeyCode::Char('y'), crossterm::event::KeyModifiers::NONE),
        &state,
      )
      .unwrap();
    assert_eq!(rx.try_recv().unwrap(), Action::CopyData(expected.into()));
  }

  #[test]
  fn compact_results_render_unicode_and_cap_long_values_without_losing_copied_data() {
    let family = "👨‍👩‍👧‍👦";
    let long = "日".repeat(50_000);
    let mut data = Data::new();
    let config: Config = toml::from_str("[settings]\ndata_compact_columns = true").unwrap();
    data.register_config_handler(config).unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    data.register_action_handler(tx).unwrap();
    data.set_data_state(
      Some(Ok(Rows {
        headers: vec![
          Header { name: "name".into(), type_name: "text".into() },
          Header { name: "value".into(), type_name: "text".into() },
        ],
        rows: vec![vec!["日本語".into(), family.into()], vec!["café".into(), long.clone()]],
        rows_affected: None,
      })),
      None,
    );
    let state = app_state_with_focus(Focus::Data);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let buffer = terminal.backend().buffer();
    let rendered: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains(family));
    assert!(rendered.contains("café"));
    // Wide characters occupy two cells. The second column starts after the
    // seven-cell compact name column and the configured inter-column spacing.
    let gutter = row_number_width(2);
    let name_x = 1 + gutter + COLUMN_SPACING;
    let japanese_row =
      (0..12).find(|&y| buffer.cell(Position::new(name_x, y)).unwrap().symbol() == "日").unwrap();
    assert_eq!(
      buffer.cell(Position::new(name_x + 7 + COLUMN_SPACING, japanese_row)).unwrap().symbol(),
      family
    );
    assert_eq!(buffer.content.iter().filter(|cell| cell.symbol() == "日").count(), 19);

    // Rendering truncates the long value; copying the selected cell preserves it.
    for code in [
      crossterm::event::KeyCode::Char('j'),
      crossterm::event::KeyCode::Char('w'),
      crossterm::event::KeyCode::Char('v'),
      crossterm::event::KeyCode::Char('y'),
    ] {
      data
        .handle_key_events(KeyEvent::new(code, crossterm::event::KeyModifiers::NONE), &state)
        .unwrap();
    }
    assert_eq!(rx.try_recv().unwrap(), Action::CopyData(long));
  }

  #[test]
  fn yank_all_includes_query_history_and_aligns_unicode_columns() {
    let mut state = app_state_with_focus(Focus::Data);
    state.history.push(crate::app::HistoryEntry {
      query_lines: vec!["select *".into(), "from t".into()],
      timestamp: chrono::Local::now(),
    });
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut data = Data::new();
    data.register_action_handler(tx).unwrap();
    data.set_data_state(
      Some(Ok(Rows {
        headers: vec![
          Header { name: "id".into(), type_name: "int".into() },
          Header { name: "name".into(), type_name: "text".into() },
          Header { name: "age".into(), type_name: "int".into() },
        ],
        rows: vec![
          vec!["1".into(), "café".into(), "30".into()],
          vec!["2".into(), "abcd".into(), "40".into()],
          vec!["3".into(), "日本語".into(), "50".into()],
        ],
        rows_affected: None,
      })),
      None,
    );
    data.update(Action::YankAll, &state).unwrap();
    assert_eq!(rx.try_recv().unwrap(), Action::CopyData("select *\nfrom t\n\nid | name   | age\n---+--------+-----\n1  | café   | 30\n2  | abcd   | 40\n3  | 日本語 | 50\n".into()));
  }

  #[test]
  fn yank_all_after_the_history_is_cleared_does_not_panic() {
    // [D] in the history pane clears the history while the results of the last
    // query are still displayed, so [Y] must not assume history is non-empty
    let app_state = crate::components::app_state_with_focus(Focus::Data);
    assert!(app_state.history.is_empty());

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut data = Data::new();
    data.register_action_handler(tx).unwrap();
    data.set_data_state(
      Some(Ok(Rows {
        headers: vec![Header { name: "id".to_owned(), type_name: "int4".to_owned() }],
        rows: vec![vec!["1".to_owned()], vec!["2".to_owned()]],
        rows_affected: None,
      })),
      None,
    );

    data.update(Action::YankAll, &app_state).unwrap();

    let Some(Action::CopyData(yanked)) = rx.try_recv().ok() else {
      panic!("expected the yanked table to be copied");
    };
    assert_eq!(yanked, "id\n---\n1\n2\n");
  }

  #[test]
  fn uppercase_f_requests_fullscreen_toggle() {
    let app_state = crate::components::app_state_with_focus(Focus::Data);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut data = Data::new();
    data.register_action_handler(tx).unwrap();

    data
      .handle_key_events(
        crossterm::event::KeyEvent::new(
          crossterm::event::KeyCode::Char('F'),
          crossterm::event::KeyModifiers::SHIFT,
        ),
        &app_state,
      )
      .unwrap();

    assert_eq!(rx.try_recv(), Ok(Action::ToggleDataFullscreen));
  }

  #[test]
  fn empty_results_use_sentence_case() {
    let mut data = Data::new();
    data
      .set_data_state(Some(Ok(Rows { headers: vec![], rows: vec![], rows_affected: None })), None);
    let state = app_state_with_focus(Focus::Data);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(60, 8)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("No results."));
    assert!(rendered.contains("Results"));
    assert!(rendered.contains("Output"));
  }

  #[test]
  fn output_log_colors_error_and_ok_lines() {
    let mut data = Data::new();
    data.view = DataPaneView::Output;
    let mut state = app_state_with_focus(Focus::Data);
    state.execution_log = vec![
      crate::app::ExecutionLogLine::Entry(crate::app::ExecutionLogEntry {
        timestamp: chrono::Local::now(),
        sql_preview: "select 1".into(),
        status: LogStatus::Ok,
        rows: Some(1),
        duration: chrono::Duration::milliseconds(12),
      }),
      crate::app::ExecutionLogLine::Entry(crate::app::ExecutionLogEntry {
        timestamp: chrono::Local::now(),
        sql_preview: "drop t".into(),
        status: LogStatus::Error("boom".into()),
        rows: None,
        duration: chrono::Duration::milliseconds(3),
      }),
    ];
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 10)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let buf = terminal.backend().buffer();
    let mut saw_green = false;
    let mut saw_red = false;
    for cell in buf.content.iter() {
      if cell.fg == Color::Green {
        saw_green = true;
      }
      if cell.fg == Color::Red {
        saw_red = true;
      }
    }
    let rendered: String = buf.content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("1 row"), "ok line missing: {rendered}");
    assert!(rendered.contains("ERROR"), "error line missing: {rendered}");
    assert!(saw_green, "ok status should use green");
    assert!(saw_red, "error status should use red");
  }

  #[test]
  fn script_progress_appears_in_the_output_title() {
    let mut data = Data::new();
    data.view = DataPaneView::Output;
    data.set_loading();
    let mut state = app_state_with_focus(Focus::Data);
    state.script_progress = Some((2, 5));
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(60, 8)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("2/5"), "script progress missing: {rendered}");
  }

  fn sample_grid(value: &str) -> Rows {
    Rows {
      headers: vec![
        Header { name: "n".into(), type_name: "int".into() },
        Header { name: "v".into(), type_name: "text".into() },
      ],
      rows: vec![vec!["1".into(), value.into()]],
      rows_affected: None,
    }
  }

  fn find_label_column(buf: &ratatui::buffer::Buffer, row: u16, label: &str) -> u16 {
    let width = buf.area.width;
    let needle: Vec<String> = label.chars().map(|c| c.to_string()).collect();
    let max_start = width.saturating_sub(needle.len() as u16);
    for start in 0..=max_start {
      if needle.iter().enumerate().all(|(i, ch)| {
        buf.cell(Position::new(start + i as u16, row)).is_some_and(|cell| cell.symbol() == ch)
      }) {
        return start;
      }
    }
    let rendered: String = (0..width).map(|x| buf[(x, row)].symbol()).collect();
    panic!("label {label:?} not found in row {row}: {rendered}");
  }

  fn mouse_up(column: u16, row: u16) -> crossterm::event::MouseEvent {
    crossterm::event::MouseEvent {
      kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
      column,
      row,
      modifiers: crossterm::event::KeyModifiers::NONE,
    }
  }

  #[test]
  fn two_selects_append_tabs_and_select_the_latest() {
    let mut data = Data::new();
    data.set_data_state(Some(Ok(sample_grid("one"))), None);
    data.set_data_state(Some(Ok(sample_grid("two"))), None);
    assert_eq!(data.result_tab_count(), 2);
    assert_eq!(data.selected, 1);
    assert_eq!(data.tabs[0].label, "Result 1");
    assert_eq!(data.tabs[1].label, "Result 2");
    match &data.tabs[1].state {
      DataState::HasResults(rows) => assert_eq!(rows.rows[0][1], "two"),
      _ => panic!("expected HasResults"),
    }
  }

  #[test]
  fn dml_and_error_after_select_leave_the_grid() {
    let mut data = Data::new();
    data.set_data_state(Some(Ok(sample_grid("keep"))), None);
    data.set_data_state(
      Some(Ok(Rows { headers: vec![], rows: vec![], rows_affected: Some(3) })),
      None,
    );
    assert_eq!(data.result_tab_count(), 1);
    match &data.tabs[0].state {
      DataState::HasResults(rows) => assert_eq!(rows.rows[0][1], "keep"),
      _ => panic!("expected HasResults"),
    }

    data.set_data_state(Some(Err(eyre::eyre!("boom"))), None);
    assert_eq!(data.result_tab_count(), 1);
    assert!(matches!(data.overlay, DataState::Error(_)));
  }

  #[test]
  fn zero_row_select_is_a_result_tab() {
    let mut data = Data::new();
    data
      .set_data_state(Some(Ok(Rows { headers: vec![], rows: vec![], rows_affected: None })), None);
    assert_eq!(data.result_tab_count(), 1);
    assert!(matches!(data.tabs[0].state, DataState::NoResults));
    let state = app_state_with_focus(Focus::Data);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(60, 8)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("No results."));
    assert!(rendered.contains("Result 1"));
  }

  #[test]
  fn result_tab_keys_wrap_and_close_selects_neighbor() {
    let mut data = Data::new();
    let state = app_state_with_focus(Focus::Data);
    data.set_data_state(Some(Ok(sample_grid("a"))), None);
    data.set_data_state(Some(Ok(sample_grid("b"))), None);
    data.set_data_state(Some(Ok(sample_grid("c"))), None);
    assert_eq!(data.selected, 2);

    data.update(Action::PrevResultTab, &state).unwrap();
    assert_eq!(data.selected, 1);
    data.update(Action::PrevResultTab, &state).unwrap();
    assert_eq!(data.selected, 0);
    data.update(Action::PrevResultTab, &state).unwrap();
    assert_eq!(data.selected, 2, "prev should wrap");
    data.update(Action::NextResultTab, &state).unwrap();
    assert_eq!(data.selected, 0, "next should wrap");

    data.update(Action::NextResultTab, &state).unwrap();
    assert_eq!(data.selected, 1);
    data.update(Action::CloseResultTab, &state).unwrap();
    assert_eq!(data.result_tab_count(), 2);
    assert_eq!(data.selected, 1, "close selects the right neighbor");
    assert_eq!(data.tabs[0].label, "Result 1");
    assert_eq!(data.tabs[1].label, "Result 3");

    data.update(Action::CloseResultTab, &state).unwrap();
    assert_eq!(data.selected, 0, "close last remaining on the right selects left");
    data.update(Action::CloseResultTab, &state).unwrap();
    assert_eq!(data.result_tab_count(), 0);
  }

  #[test]
  fn clear_result_tabs_drops_grids() {
    let mut data = Data::new();
    data.set_data_state(Some(Ok(sample_grid("one"))), None);
    data.set_data_state(Some(Ok(sample_grid("two"))), None);
    data.clear_result_tabs();
    assert_eq!(data.result_tab_count(), 0);
  }

  #[test]
  fn clicking_a_result_tab_selects_it() {
    let mut data = Data::new();
    data.set_data_state(Some(Ok(sample_grid("one"))), None);
    data.set_data_state(Some(Ok(sample_grid("two"))), None);
    let state = app_state_with_focus(Focus::Data);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let strip = data.tab_strip.expect("tab strip after draw");
    let column = find_label_column(terminal.backend().buffer(), strip.y, "Result 1");
    data.handle_mouse_events(mouse_up(column, strip.y), &state).unwrap();
    assert_eq!(data.selected, 0);
  }

  #[test]
  fn clicking_results_output_title_switches_view_from_editor() {
    let mut data = Data::new();
    data.set_data_state(Some(Ok(sample_grid("one"))), None);
    let editor = app_state_with_focus(Focus::Editor);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &editor).unwrap()).unwrap();
    let results = data.results_title.expect("Results title after draw");
    let output = data.output_title.expect("Output title after draw");
    let results_col = find_label_column(terminal.backend().buffer(), results.y, TITLE_RESULTS);
    let output_col = find_label_column(terminal.backend().buffer(), output.y, "Output");
    assert!(results.contains(Position::new(results_col, results.y)));
    assert!(output.contains(Position::new(output_col, output.y)));
    let extra_column = output.right().saturating_add(2);
    let action = data.handle_mouse_events(mouse_up(output.x, output.y), &editor).unwrap();
    assert!(matches!(action, Some(Action::FocusData)));
    assert!(matches!(data.view, DataPaneView::Output));
    let action = data.handle_mouse_events(mouse_up(results.x, results.y), &editor).unwrap();
    assert!(matches!(action, Some(Action::FocusData)));
    assert!(matches!(data.view, DataPaneView::Results));
    data.handle_mouse_events(mouse_up(extra_column, results.y), &editor).unwrap();
    assert!(matches!(data.view, DataPaneView::Results), "row-count extra is not a view target");
  }

  #[test]
  fn clicking_a_result_tab_from_editor_selects_it() {
    let mut data = Data::new();
    data.set_data_state(Some(Ok(sample_grid("one"))), None);
    data.set_data_state(Some(Ok(sample_grid("two"))), None);
    let editor = app_state_with_focus(Focus::Editor);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &editor).unwrap()).unwrap();
    let strip = data.tab_strip.expect("tab strip after draw");
    let column = find_label_column(terminal.backend().buffer(), strip.y, "Result 1");
    let action = data.handle_mouse_events(mouse_up(column, strip.y), &editor).unwrap();
    assert!(matches!(action, Some(Action::FocusData)));
    assert_eq!(data.selected, 0);
  }

  #[test]
  fn result_tab_window_keeps_selected_visible_and_packs_left() {
    let titles = ["SELECT 1", "SELECT 2", "SELECT 3", "SELECT 4", "SELECT 5"];
    // Each label is 8 + padding 1 = 9, plus divider 1 except last. Width 28 fits two tabs
    // plus a right chevron when selected is last: " SELECT 4 SELECT 5 ›" roughly.
    let (start, end) = result_tab_window(&titles, 4, 28);
    assert!(start > 0, "oldest tabs should be hidden");
    assert_eq!(end, 5);
    assert!(start <= 4 && 4 < end);

    let titles = ["Result 1", "Result 2", "Result 3"];
    let area = Rect::new(10, 2, 40, 1);
    let (start, end) = result_tab_window(&titles, 0, 40);
    assert_eq!((start, end), (0, 3));
    let visible = &titles[start..end];
    assert_eq!(result_tab_at(area, visible, 11), Some(0));
  }

  #[test]
  fn shifted_window_click_selects_visible_tab_not_index_zero() {
    let mut data = Data::new();
    for i in 1..=8 {
      data.set_tab_sql(Some(&format!("SELECT a_very_long_column_name_{i} FROM t")));
      data.set_data_state(Some(Ok(sample_grid(&i.to_string()))), None);
    }
    let state = app_state_with_focus(Focus::Data);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(48, 12)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    assert!(data.tab_start > 0, "narrow pane should hide oldest tabs");
    assert!(data.left_chevron.is_some());
    let left = data.left_chevron.expect("left chevron");
    let revealed = data.tab_start.saturating_sub(1);
    data.handle_mouse_events(mouse_up(left.x, left.y), &state).unwrap();
    assert_eq!(data.selected, revealed, "chevron selects the newly revealed tab");
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let strip = data.tab_strip.expect("tab strip after chevron");
    let visible = data.visible_tab_titles();
    if let Some(index) = result_tab_at(strip, &visible, strip.x.saturating_add(1)) {
      data.handle_mouse_events(mouse_up(strip.x.saturating_add(1), strip.y), &state).unwrap();
      assert_eq!(data.selected, data.tab_start.saturating_add(index));
      assert!(data.selected > 0, "click in a shifted strip must not select hidden tab 0");
    }
  }

  #[test]
  fn yank_uses_the_selected_tab() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut data = Data::new();
    data.register_action_handler(tx).unwrap();
    let mut state = app_state_with_focus(Focus::Data);
    state.history.push(crate::app::HistoryEntry {
      query_lines: vec!["select 1".into()],
      timestamp: chrono::Local::now(),
    });
    data.set_data_state(Some(Ok(sample_grid("one"))), None);
    data.set_data_state(Some(Ok(sample_grid("two"))), None);
    data.select_result_tab(0);
    data.update(Action::YankAll, &state).unwrap();
    let Action::CopyData(yanked) = rx.try_recv().unwrap() else {
      panic!("expected CopyData");
    };
    assert!(yanked.contains("one"), "{yanked}");
    assert!(!yanked.contains("two"), "{yanked}");
  }

  fn named_grid(values: &[&str]) -> Rows {
    Rows {
      headers: vec![
        Header { name: "n".into(), type_name: "int".into() },
        Header { name: "v".into(), type_name: "text".into() },
      ],
      rows: values
        .iter()
        .enumerate()
        .map(|(i, value)| vec![(i + 1).to_string(), (*value).to_owned()])
        .collect(),
      rows_affected: None,
    }
  }

  fn find_text_pos(buf: &ratatui::buffer::Buffer, needle: &str) -> (u16, u16) {
    let width = buf.area.width;
    let height = buf.area.height;
    let chars: Vec<String> = needle.chars().map(|c| c.to_string()).collect();
    let needle_width = chars.len() as u16;
    if needle_width == 0 || needle_width > width {
      panic!("cannot search for {needle:?}");
    }
    for y in 0..height {
      for x in 0..=width.saturating_sub(needle_width) {
        if chars.iter().enumerate().all(|(i, ch)| {
          buf.cell(Position::new(x + i as u16, y)).is_some_and(|cell| cell.symbol() == ch)
        }) {
          return (x, y);
        }
      }
    }
    let rendered: String = buf.content.iter().map(|cell| cell.symbol()).collect();
    panic!("text {needle:?} not found: {rendered}");
  }

  #[test]
  fn results_grid_shows_row_numbers() {
    let mut data = Data::new();
    data.set_data_state(Some(Ok(named_grid(&["alpha", "bravo"]))), None);
    let state = app_state_with_focus(Focus::Data);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 16)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains('#'), "gutter header missing: {rendered}");
    assert!(rendered.contains("alpha"), "{rendered}");
    assert!(rendered.contains("bravo"), "{rendered}");
    let buf = terminal.backend().buffer();
    let (hash_x, hash_y) = find_text_pos(buf, "#");
    let (bravo_x, bravo_y) = find_text_pos(buf, "bravo");
    assert!(bravo_x > hash_x, "data should sit to the right of #");
    assert!(bravo_y > hash_y, "data rows sit below the header");
  }

  #[test]
  fn clicking_a_cell_selects_it_and_y_copies() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut data = Data::new();
    data.register_action_handler(tx).unwrap();
    data.set_data_state(Some(Ok(named_grid(&["alpha", "bravo", "charlie"]))), None);
    let state = app_state_with_focus(Focus::Data);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 16)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let (x, y) = find_text_pos(terminal.backend().buffer(), "bravo");
    data.handle_mouse_events(mouse_up(x, y), &state).unwrap();
    data
      .handle_key_events(
        KeyEvent::new(crossterm::event::KeyCode::Char('y'), crossterm::event::KeyModifiers::NONE),
        &state,
      )
      .unwrap();
    assert_eq!(rx.try_recv().unwrap(), Action::CopyData("bravo".into()));
  }

  #[test]
  fn clicking_a_cell_from_editor_focuses_data() {
    let mut data = Data::new();
    data.set_data_state(Some(Ok(named_grid(&["alpha", "bravo"]))), None);
    let editor = app_state_with_focus(Focus::Editor);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 16)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &editor).unwrap()).unwrap();
    let (x, y) = find_text_pos(terminal.backend().buffer(), "bravo");
    let action = data.handle_mouse_events(mouse_up(x, y), &editor).unwrap();
    assert!(matches!(action, Some(Action::FocusData)));
    assert!(matches!(data.tabs[0].scrollable.get_selection_mode(), Some(SelectionMode::Cell)));
  }

  #[test]
  fn clicking_gutter_selects_the_row() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut data = Data::new();
    data.register_action_handler(tx).unwrap();
    data.set_data_state(Some(Ok(named_grid(&["alpha", "bravo"]))), None);
    let state = app_state_with_focus(Focus::Data);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 16)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let buf = terminal.backend().buffer();
    let (hash_x, _) = find_text_pos(buf, "#");
    let (_, bravo_y) = find_text_pos(buf, "bravo");
    data.handle_mouse_events(mouse_up(hash_x, bravo_y), &state).unwrap();
    assert!(matches!(data.tabs[0].scrollable.get_selection_mode(), Some(SelectionMode::Row)));
    data
      .handle_key_events(
        KeyEvent::new(crossterm::event::KeyCode::Char('y'), crossterm::event::KeyModifiers::NONE),
        &state,
      )
      .unwrap();
    assert_eq!(rx.try_recv().unwrap(), Action::CopyData("2, bravo".into()));
  }

  #[test]
  fn yank_all_omits_row_numbers() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut data = Data::new();
    data.register_action_handler(tx).unwrap();
    data.set_data_state(Some(Ok(named_grid(&["alpha"]))), None);
    let state = app_state_with_focus(Focus::Data);
    data.update(Action::YankAll, &state).unwrap();
    let Action::CopyData(yanked) = rx.try_recv().unwrap() else {
      panic!("expected CopyData");
    };
    assert!(yanked.contains("alpha"), "{yanked}");
    assert!(!yanked.contains('#'), "{yanked}");
  }

  #[test]
  fn result_tab_at_uses_click_column_not_order() {
    let titles = ["Result 1", "Result 2", "Result 3"];
    let area = Rect::new(10, 2, 40, 1);
    assert_eq!(result_tab_at(area, &titles, 11), Some(0));
    assert_eq!(result_tab_at(area, &titles, 20), Some(1));
    assert_eq!(result_tab_at(area, &titles, 30), Some(2));
    assert_eq!(result_tab_at(area, &titles, 9), None);
    assert_eq!(result_tab_at(area, &titles, 50), None);
  }

  #[test]
  fn result_tab_label_collapses_whitespace_and_strips_angle_brackets() {
    assert_eq!(format_result_tab_label("  SELECT   *\n  FROM <t>  ", 1), "SELECT * FROM t");
    assert_eq!(format_result_tab_label("SELECT 1", 1), "SELECT 1");
    assert_eq!(format_result_tab_label("   \n  <>  ", 3), "Result 3");
    assert_eq!(format_result_tab_label("", 1), "Result 1");
  }

  #[test]
  fn result_tab_label_truncates_to_24_columns() {
    let label = format_result_tab_label("SELECT a_very_long_column_name FROM t", 1);
    assert_eq!(label, "SELECT a_very_long_colu…");
    assert_eq!(UnicodeWidthStr::width(label.as_str()), RESULT_TAB_LABEL_MAX_COLS);
  }

  #[test]
  fn eleventh_append_drops_oldest_and_selects_newest() {
    let mut data = Data::new();
    for i in 1..=11 {
      data.set_tab_sql(Some(&format!("SELECT {i}")));
      assert!(
        data.set_data_state(Some(Ok(sample_grid(&i.to_string()))), None),
        "append {i} should add a tab"
      );
    }
    assert_eq!(data.result_tab_count(), 10);
    assert_eq!(data.tabs[0].label, "SELECT 2");
    assert_eq!(data.tabs[9].label, "SELECT 11");
    assert_eq!(data.selected, 9);
    match &data.tabs[9].state {
      DataState::HasResults(rows) => assert_eq!(rows.rows[0][1], "11"),
      _ => panic!("expected HasResults"),
    }
    match &data.tabs[0].state {
      DataState::HasResults(rows) => assert_eq!(rows.rows[0][1], "2"),
      _ => panic!("expected oldest remaining to be SELECT 2"),
    }
  }

  #[test]
  fn unused_tab_sql_does_not_leak_onto_the_next_grid() {
    let mut data = Data::new();
    data.set_tab_sql(Some("INSERT INTO t VALUES (1)"));
    assert!(!data.set_data_state(
      Some(Ok(Rows { headers: vec![], rows: vec![], rows_affected: Some(1) })),
      None,
    ));
    assert!(data.set_data_state(Some(Ok(sample_grid("after"))), None));
    assert_eq!(data.tabs[0].label, "Result 1");
  }

  #[test]
  fn zero_row_select_with_sql_is_still_a_tab() {
    let mut data = Data::new();
    data.set_tab_sql(Some("SELECT 1 WHERE false"));
    assert!(
      data.set_data_state(
        Some(Ok(Rows { headers: vec![], rows: vec![], rows_affected: None })),
        None,
      )
    );
    assert_eq!(data.result_tab_count(), 1);
    assert_eq!(data.tabs[0].label, "SELECT 1 WHERE false");
    assert!(matches!(data.tabs[0].state, DataState::NoResults));
  }

  fn explain_statement() -> Statement {
    sqlparser::parser::Parser::parse_sql(
      &sqlparser::dialect::PostgreSqlDialect {},
      "EXPLAIN SELECT 1",
    )
    .unwrap()
    .into_iter()
    .next()
    .unwrap()
  }

  fn explain_text(state: &DataState<'_>) -> String {
    match state {
      DataState::Explain(text) => text.to_string(),
      _ => panic!("expected Explain text"),
    }
  }

  fn press_export(data: &mut Data<'_>) {
    let state = app_state_with_focus(Focus::Data);
    data
      .handle_key_events(
        KeyEvent::new(crossterm::event::KeyCode::Char('P'), crossterm::event::KeyModifiers::NONE),
        &state,
      )
      .unwrap();
  }

  #[test]
  fn export_key_requests_export_on_a_grid() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut data = Data::new();
    data.register_action_handler(tx).unwrap();
    data.set_data_state(Some(Ok(sample_grid("one"))), None);
    press_export(&mut data);
    assert_eq!(rx.try_recv().unwrap(), Action::RequestExportData(1));
  }

  #[test]
  fn export_key_is_noop_on_explain_or_overlay() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut data = Data::new();
    data.register_action_handler(tx).unwrap();
    data.set_data_state(
      Some(Ok(Rows {
        headers: vec![Header { name: "QUERY PLAN".into(), type_name: "text".into() }],
        rows: vec![vec!["Seq Scan".into()]],
        rows_affected: None,
      })),
      Some(explain_statement()),
    );
    press_export(&mut data);
    assert!(rx.try_recv().is_err(), "P on an Explain tab must not export");

    data.set_data_state(
      Some(Ok(Rows { headers: vec![], rows: vec![], rows_affected: Some(3) })),
      None,
    );
    press_export(&mut data);
    assert!(rx.try_recv().is_err(), "P on a DML overlay must not export");
  }

  #[test]
  fn single_column_explain_keeps_leading_indent() {
    let mut data = Data::new();
    data.set_data_state(
      Some(Ok(Rows {
        headers: vec![Header { name: "QUERY PLAN".into(), type_name: "text".into() }],
        rows: vec![
          vec!["Seq Scan on t  (cost=0.00..1.00 rows=1 width=4)".into()],
          vec!["  Filter: (id = 1)".into()],
        ],
        rows_affected: None,
      })),
      Some(explain_statement()),
    );
    assert_eq!(data.result_tab_count(), 1);
    let text = explain_text(&data.tabs[0].state);
    assert!(text.contains("Seq Scan on t"));
    assert!(text.contains("  Filter: (id = 1)"), "indent must survive: {text:?}");
    assert!(!text.contains("QUERY PLAN Seq Scan"), "must not smash header into the plan");
  }

  #[test]
  fn multi_column_explain_stays_a_grid() {
    let mut data = Data::new();
    data.set_data_state(
      Some(Ok(Rows {
        headers: vec![
          Header { name: "id".into(), type_name: "int".into() },
          Header { name: "select_type".into(), type_name: "text".into() },
          Header { name: "table".into(), type_name: "text".into() },
        ],
        rows: vec![vec!["1".into(), "SIMPLE".into(), "users".into()]],
        rows_affected: None,
      })),
      Some(explain_statement()),
    );
    assert_eq!(data.result_tab_count(), 1);
    match &data.tabs[0].state {
      DataState::HasResults(rows) => {
        assert_eq!(rows.headers[1].name, "select_type");
        assert_eq!(rows.rows[0][2], "users");
      },
      _ => panic!("expected HasResults grid"),
    }

    let state = app_state_with_focus(Focus::Data);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 10)).unwrap();
    terminal.draw(|frame| data.draw(frame, frame.area(), &state).unwrap()).unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("select_type"), "grid headers should be visible: {rendered}");
    assert!(rendered.contains("SIMPLE"));
  }
}
