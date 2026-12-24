use color_eyre::eyre::Result;
use ratatui::{
  buffer::Cell,
  prelude::*,
  widgets::{Block, Scrollbar, ScrollbarOrientation, ScrollbarState, Table, TableState},
};
use symbols::scrollbar;

use super::Component;
use crate::app::AppState;

pub const COLUMN_SPACING: u16 = 1;

pub enum ScrollDirection {
  Left,
  Right,
  Up,
  Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMode {
  Row,
  Cell,
  Copied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridHit {
  Cell { col: usize, row: usize },
  Header { col: usize },
}

#[derive(Debug, Clone)]
pub struct ScrollTable<'a> {
  table: Table<'a>,
  parent_area: Rect,
  block: Option<Block<'a>>,
  pg_height: u16,
  requested_width: u16,
  column_widths: Vec<u16>,
  column_offsets: Vec<u16>,
  max_height: u16,
  x_offset: u16,
  y_offset: usize,
  max_x_offset: u16,
  max_y_offset: usize,
  selection_mode: Option<SelectionMode>,
  data_row_offset: u16,
  row_stride: u16,
  gutter: bool,
  cursor_row: usize,
  cursor_col: usize,
  selection: Color,
}

impl<'a> ScrollTable<'a> {
  pub fn new() -> Self {
    Self {
      table: Table::default(),
      parent_area: Rect::new(0, 0, 0, 0),
      block: None,
      pg_height: 0,
      requested_width: 0,
      column_widths: Vec::new(),
      column_offsets: Vec::new(),
      max_height: 0,
      x_offset: 0,
      y_offset: 0,
      max_x_offset: 0,
      max_y_offset: 0,
      selection_mode: None,
      data_row_offset: 0,
      row_stride: 1,
      gutter: false,
      cursor_row: 0,
      cursor_col: 0,
      selection: Color::LightBlue,
    }
  }

  pub fn set_table(
    &mut self,
    table: Table<'a>,
    column_widths: Vec<u16>,
    row_count: usize,
    data_row_offset: u16,
    row_stride: u16,
    gutter: bool,
  ) -> &mut Self {
    let requested_width = Self::requested_width(&column_widths);
    let max_height = u16::MAX.saturating_div(std::cmp::max(1, requested_width));
    self.table = table;
    self.column_widths = column_widths;
    self.column_offsets = Self::build_offsets(&self.column_widths);
    self.requested_width = requested_width;
    self.max_height = max_height;
    self.max_y_offset = row_count.saturating_sub(1);
    self.data_row_offset = data_row_offset;
    self.row_stride = row_stride.max(1);
    self.gutter = gutter;
    self.x_offset = 0;
    self.y_offset = 0;
    self.cursor_row = 0;
    self.cursor_col = self.first_data_col();
    self.selection_mode = None;
    self
  }

  pub fn block(&mut self, block: Block<'a>) -> &mut Self {
    self.block = Some(block);
    self
  }

  pub fn scroll(&mut self, direction: ScrollDirection) -> &mut Self {
    match direction {
      ScrollDirection::Left => self.x_offset = self.x_offset.saturating_sub(2),
      ScrollDirection::Right => {
        self.x_offset = std::cmp::min(self.x_offset.saturating_add(2), self.max_x_offset)
      },
      ScrollDirection::Up => {
        self.cursor_row = self.cursor_row.saturating_sub(1);
        self.ensure_cursor_visible();
      },
      ScrollDirection::Down => {
        self.cursor_row = std::cmp::min(self.cursor_row.saturating_add(1), self.max_y_offset);
        self.ensure_cursor_visible();
      },
    }
    self
  }

  pub fn next_column(&mut self) -> &mut Self {
    if self.column_widths.is_empty() {
      return self;
    }
    let last = self.column_widths.len().saturating_sub(1);
    if self.cursor_col < last {
      self.cursor_col += 1;
    }
    self.snap_x_to_cursor_col();
    if self.cursor_col == last {
      self.x_offset = self.max_x_offset;
    }
    self
  }

  pub fn prev_column(&mut self) -> &mut Self {
    if self.column_widths.is_empty() {
      return self;
    }
    let floor = self.first_data_col();
    if self.cursor_col > floor {
      self.cursor_col -= 1;
    }
    self.snap_x_to_cursor_col();
    self
  }

  pub fn pg_up(&mut self) -> &mut Self {
    let step = self.page_step();
    self.cursor_row = self.cursor_row.saturating_sub(step);
    self.ensure_cursor_visible();
    self
  }

  pub fn pg_down(&mut self) -> &mut Self {
    let step = self.page_step();
    self.cursor_row = std::cmp::min(self.cursor_row.saturating_add(step), self.max_y_offset);
    self.ensure_cursor_visible();
    self
  }

  pub fn bottom_row(&mut self) -> &mut Self {
    self.cursor_row = self.max_y_offset;
    self.ensure_cursor_visible();
    self
  }

  pub fn top_row(&mut self) -> &mut Self {
    self.cursor_row = 0;
    self.ensure_cursor_visible();
    self
  }

  pub fn last_column(&mut self) -> &mut Self {
    if !self.column_widths.is_empty() {
      self.cursor_col = self.column_widths.len().saturating_sub(1);
    }
    self.x_offset = self.max_x_offset;
    self
  }

  pub fn first_column(&mut self) -> &mut Self {
    self.cursor_col = self.first_data_col();
    self.snap_x_to_cursor_col();
    self
  }

  pub fn reset_scroll(&mut self) -> &mut Self {
    self.x_offset = 0;
    self.y_offset = 0;
    self.cursor_row = 0;
    self.cursor_col = self.first_data_col();
    self
  }

  /// Data-column index (gutter is not a data column) and cursor row.
  pub fn get_cell_offsets(&self) -> (usize, usize) {
    (self.data_column_index().unwrap_or(0), self.cursor_row)
  }

  pub fn is_gutter_selected(&self) -> bool {
    self.gutter && self.cursor_col == 0
  }

  pub fn get_selection_mode(&self) -> Option<SelectionMode> {
    self.selection_mode
  }

  pub fn transition_selection_mode(&mut self, new_mode: Option<SelectionMode>) -> &mut Self {
    self.selection_mode = new_mode;
    self
  }

  pub fn hit_test(&self, column: u16, row: u16) -> Option<GridHit> {
    let area = self.render_area();
    if area.width == 0 || !area.contains(Position::new(column, row)) {
      return None;
    }
    let rel_x = column.saturating_sub(area.x);
    let rel_y = row.saturating_sub(area.y);
    if self.max_y_offset > 0 && rel_x.saturating_add(1) >= area.width {
      return None;
    }
    if self.max_x_offset > 0 && rel_y.saturating_add(1) >= area.height {
      return None;
    }
    let content_x = rel_x.saturating_add(self.x_offset);
    let col = self.column_at(content_x)?;
    if rel_y < self.data_row_offset {
      return Some(GridHit::Header { col });
    }
    let stride = self.row_stride.max(1);
    let vis_row = ((rel_y - self.data_row_offset) / stride) as usize;
    let data_row = self.y_offset.saturating_add(vis_row);
    if data_row > self.max_y_offset {
      return None;
    }
    Some(GridHit::Cell { col, row: data_row })
  }

  pub fn select_hit(&mut self, hit: GridHit) {
    match hit {
      GridHit::Cell { col, row } => {
        self.cursor_col = col.min(self.column_widths.len().saturating_sub(1));
        self.cursor_row = row.min(self.max_y_offset);
        self.selection_mode =
          Some(if self.is_gutter_selected() { SelectionMode::Row } else { SelectionMode::Cell });
        self.ensure_cursor_visible();
      },
      GridHit::Header { col } => {
        self.cursor_col = col.min(self.column_widths.len().saturating_sub(1));
        if !self.is_gutter_selected() {
          self.selection_mode = Some(SelectionMode::Cell);
        }
        self.ensure_cursor_visible();
      },
    }
  }

  fn first_data_col(&self) -> usize {
    usize::from(self.gutter) // 1 when a # gutter exists, else 0
  }

  fn data_column_index(&self) -> Option<usize> {
    if self.gutter {
      if self.cursor_col == 0 { None } else { Some(self.cursor_col - 1) }
    } else {
      Some(self.cursor_col)
    }
  }

  fn snap_x_to_cursor_col(&mut self) {
    if let Some(&start) = self.column_offsets.get(self.cursor_col) {
      self.x_offset = start;
    }
  }

  fn page_step(&self) -> usize {
    std::cmp::max(
      1,
      self.pg_height.saturating_div(2).saturating_sub(u16::from(self.pg_height.is_multiple_of(2)))
        as usize,
    )
  }

  fn visible_row_count(&self) -> usize {
    let height = self.render_area().height;
    if height == 0 {
      return 1;
    }
    let scrollbar = u16::from(self.max_x_offset > 0);
    let data_h = height.saturating_sub(self.data_row_offset).saturating_sub(scrollbar);
    let stride = self.row_stride.max(1);
    (data_h / stride).max(1) as usize
  }

  fn ensure_cursor_visible(&mut self) {
    if self.cursor_row < self.y_offset {
      self.y_offset = self.cursor_row;
    } else {
      let vis = self.visible_row_count();
      let last_visible = self.y_offset.saturating_add(vis.saturating_sub(1));
      if self.cursor_row > last_visible {
        self.y_offset = self.cursor_row.saturating_add(1).saturating_sub(vis);
      }
    }
    if let Some((start, end)) = self.column_bounds(self.cursor_col) {
      if start < self.x_offset {
        self.x_offset = start;
      } else {
        let vis_w = self.render_area().width.saturating_sub(1);
        if vis_w > 0 && end > self.x_offset.saturating_add(vis_w) {
          self.x_offset = end.saturating_sub(vis_w);
        }
      }
    }
  }

  fn render_area(&self) -> Rect {
    self.block.inner_if_some(self.parent_area)
  }

  fn column_at(&self, content_x: u16) -> Option<usize> {
    if self.column_offsets.is_empty() {
      return None;
    }
    let mut current_index = 0;
    for (index, start) in self.column_offsets.iter().enumerate() {
      if *start > content_x {
        break;
      }
      current_index = index;
    }
    Some(current_index)
  }

  fn get_max_x_offset(&self, parent_area: &Rect, parent_block: &Option<Block>) -> u16 {
    let render_area = parent_block.inner_if_some(*parent_area);
    if render_area.is_empty() {
      return 0_u16;
    }
    self.column_offsets.last().copied().unwrap_or(0)
  }

  fn requested_width(column_widths: &[u16]) -> u16 {
    if column_widths.is_empty() {
      return 0;
    }
    let width_total = column_widths.iter().fold(0_u16, |acc, width| acc.saturating_add(*width));
    let gaps = column_widths.len().saturating_sub(1);
    let gaps_u16 = std::cmp::min(gaps, u16::MAX as usize) as u16;
    let spacing_total = COLUMN_SPACING.saturating_mul(gaps_u16);
    width_total.saturating_add(spacing_total)
  }

  fn build_offsets(column_widths: &[u16]) -> Vec<u16> {
    let mut offsets = Vec::with_capacity(column_widths.len());
    let mut current = 0_u16;
    for (index, width) in column_widths.iter().enumerate() {
      offsets.push(current);
      current = current.saturating_add(*width);
      if index + 1 < column_widths.len() {
        current = current.saturating_add(COLUMN_SPACING);
      }
    }
    offsets
  }

  fn column_bounds(&self, index: usize) -> Option<(u16, u16)> {
    let start = *self.column_offsets.get(index)?;
    let width = *self.column_widths.get(index)?;
    Some((start, start.saturating_add(width)))
  }

  fn selected_column_bounds(&self) -> Option<(u16, u16)> {
    self.column_bounds(self.cursor_col)
  }

  fn is_within_selected_column(&self, position: u16) -> bool {
    if let Some((start, end)) = self.selected_column_bounds() {
      return position >= start && position < end;
    }
    false
  }

  fn widget(&'a self) -> Renderer<'a> {
    Renderer::new(self, self.y_offset)
  }
}

impl Default for ScrollTable<'_> {
  fn default() -> Self {
    Self::new()
  }
}

impl Component for ScrollTable<'_> {
  fn draw(&mut self, f: &mut Frame<'_>, area: Rect, app_state: &AppState) -> Result<()> {
    self.selection = app_state.theme.selection;
    self.parent_area = area;
    let render_area = self.block.inner_if_some(area);
    self.pg_height = std::cmp::min(self.max_height, render_area.height).saturating_sub(3);
    self.max_x_offset = self.get_max_x_offset(&self.parent_area, &self.block);
    let max_x_offset = self.max_x_offset;
    let x_offset = self.x_offset;
    f.render_widget(self.widget(), area);
    let vertical_scrollbar =
      Scrollbar::new(ScrollbarOrientation::VerticalRight).symbols(scrollbar::VERTICAL);
    let mut vertical_scrollbar_state =
      ScrollbarState::new(self.max_y_offset).position(self.y_offset);
    let horizontal_scrollbar = Scrollbar::new(ScrollbarOrientation::HorizontalBottom)
      .symbols(scrollbar::HORIZONTAL)
      .thumb_symbol("▀");
    let mut horizontal_scrollbar_state =
      ScrollbarState::new(max_x_offset as usize).position(x_offset as usize);
    match (self.max_x_offset, self.max_y_offset) {
      (0, 0) => {},
      (0, _) => {
        f.render_stateful_widget(
          vertical_scrollbar,
          area.inner(Margin { vertical: 1, horizontal: 0 }),
          &mut vertical_scrollbar_state,
        );
      },
      (_, 0) => {
        f.render_stateful_widget(
          horizontal_scrollbar,
          area.inner(Margin { vertical: 0, horizontal: 1 }),
          &mut horizontal_scrollbar_state,
        );
      },
      (_, _) => {
        f.render_stateful_widget(
          vertical_scrollbar,
          area.inner(Margin { vertical: 1, horizontal: 0 }),
          &mut vertical_scrollbar_state,
        );
        f.render_stateful_widget(
          horizontal_scrollbar,
          area.inner(Margin { vertical: 0, horizontal: 1 }),
          &mut horizontal_scrollbar_state,
        );
      },
    };
    Ok(())
  }
}

// based on scrolling approach from tui-textarea:
// https://github.com/rhysd/tui-textarea/blob/main/src/widget.rs
pub struct Renderer<'a>(&'a ScrollTable<'a>, TableState);

impl<'a> Renderer<'a> {
  pub fn new(scrollable: &'a ScrollTable<'a>, y_offset: usize) -> Self {
    Self(scrollable, TableState::default().with_offset(y_offset))
  }

  pub fn offset(&self) -> usize {
    self.1.offset()
  }
}

impl Widget for Renderer<'_> {
  fn render(self, area: Rect, buf: &mut Buffer) {
    let scrollable = self.0;
    let table = &scrollable.table;
    let mut table_state = self.1;
    if let Some(SelectionMode::Row) = scrollable.selection_mode {
      table_state = table_state.with_selected(scrollable.cursor_row);
    }
    scrollable.block.as_ref().render(area, buf);
    let render_area = scrollable.block.inner_if_some(area);
    if render_area.is_empty() {
      return;
    }
    let area = render_area.intersection(buf.area);
    let mut content_buf = Buffer::empty(Rect::new(
      0,
      0,
      scrollable.requested_width,
      std::cmp::min(scrollable.max_height, render_area.height),
    ));
    ratatui::widgets::StatefulWidget::render(
      table,
      content_buf.area,
      &mut content_buf,
      &mut table_state,
    );
    let content_width = content_buf.area.width;
    let content_height = content_buf.area.height;
    let max_x =
      std::cmp::min(area.x.saturating_add(area.width), area.x.saturating_add(content_width));
    let max_y =
      std::cmp::min(area.y.saturating_add(area.height), area.y.saturating_add(content_height));
    let selected_content_y = selected_cell_content_y(scrollable);
    for y in area.y..max_y {
      let content_y = y - area.y;
      let row = get_row(&content_buf.content, content_y, content_width);
      for x in area.x..max_x {
        let content_x = x + scrollable.x_offset - area.x;
        let default_cell = Cell::default();
        let cell = match &row.len().saturating_sub(1).saturating_sub(content_x as usize) {
          0 => &default_cell,
          _ => &row[content_x as usize],
        };
        let should_highlight =
          matches!(scrollable.selection_mode.as_ref(), Some(SelectionMode::Cell))
            && selected_content_y.is_some_and(|selected_y| content_y == selected_y)
            && scrollable.is_within_selected_column(content_x);
        let style = if should_highlight {
          Style::default().fg(scrollable.selection).reversed().bold().italic()
        } else {
          cell.style()
        };
        buf
          .cell_mut(Position::from((x, y)))
          .unwrap()
          .set_symbol(cell.symbol())
          .set_fg(cell.fg)
          .set_bg(cell.bg)
          .set_diff_option(cell.diff_option)
          .set_style(style);
      }
    }
  }
}

fn selected_cell_content_y(scrollable: &ScrollTable<'_>) -> Option<u16> {
  if scrollable.cursor_row < scrollable.y_offset {
    return None;
  }
  let row_in_view = scrollable.cursor_row.saturating_sub(scrollable.y_offset);
  Some(
    scrollable
      .data_row_offset
      .saturating_add((row_in_view as u16).saturating_mul(scrollable.row_stride.max(1))),
  )
}

fn get_row(content: &[Cell], row: u16, width: u16) -> Vec<Cell> {
  content[((row * width) as usize)..(((row + 1) * width) as usize)].to_vec()
}
