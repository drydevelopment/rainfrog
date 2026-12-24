use color_eyre::eyre::Result;
use crossterm::event::{KeyCode, KeyEvent, MouseEventKind};
use indexmap::IndexMap;
use ratatui::{layout::Position, prelude::*, widgets::*};
use symbols::scrollbar;
use tokio::sync::mpsc::UnboundedSender;

use super::{Component, Frame, is_printable_key};
use crate::{
  action::{Action, MenuItemKind, MenuPreview, MenuTarget},
  app::{AppState, format_footer_key_hint},
  completion::ObjectRef,
  config::Config,
  database::Rows,
  focus::Focus,
  theme::Theme,
};

#[derive(Debug, Clone)]
struct MenuViewItem {
  name: String,
  materialized: bool,
}

#[derive(Debug, Clone, Default)]
struct MenuSchemaItems {
  tables: Vec<String>,
  views: Vec<MenuViewItem>,
  functions: Vec<String>,
}

#[derive(Debug, Clone)]
struct MenuItem {
  name: String,
  kind: MenuItemKind,
}

#[derive(Debug, Clone)]
enum MenuEntry {
  Header(String),
  Item(MenuItem),
}

#[derive(Debug, Clone, Eq, PartialEq)]
enum CopiedMenuTarget {
  Schema(String),
  Item { schema: String, name: String, kind: MenuItemKind },
  Connection(String),
}

#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub enum MenuFocus {
  Connections,
  #[default]
  Schema,
  Tables,
}

pub trait SettableTableList<'a> {
  fn set_table_list(&mut self, data: Option<Result<Rows>>);
}

pub trait MenuComponent<'a>: Component + SettableTableList<'a> {
  fn focus_connections(&mut self, current: Option<&str>);
  fn select_current_connection(&mut self, current: Option<&str>);
  fn connections_focused(&self) -> bool;
  fn focused_connection_name(&self) -> Option<String>;
  fn select_object(&mut self, object: &ObjectRef) -> bool;
}

#[derive(Debug, Clone)]
pub struct Menu {
  command_tx: Option<UnboundedSender<Action>>,
  config: Config,
  table_map: IndexMap<String, MenuSchemaItems>,
  schema_index: usize,
  list_state: ListState,
  menu_focus: MenuFocus,
  search: Option<String>,
  search_focused: bool,
  copied_target: Option<CopiedMenuTarget>,
  loading: bool,
  connection_index: usize,
  connections_area: Option<Rect>,
}

impl Menu {
  pub fn new() -> Self {
    Menu {
      command_tx: None,
      config: Config::default(),
      table_map: IndexMap::new(),
      schema_index: 0,
      list_state: ListState::default(),
      menu_focus: MenuFocus::default(),
      search: None,
      search_focused: false,
      copied_target: None,
      loading: true,
      connection_index: 0,
      connections_area: None,
    }
  }

  fn draw_loading_skeleton(
    &self,
    f: &mut Frame<'_>,
    area: Rect,
    focused: bool,
    focus_hint: &str,
    theme: &Theme,
  ) {
    let border_style = theme.focused_border(focused);
    let block = Block::default()
      .title(format!(" 󰦄  Loading…{focus_hint} (Schema) "))
      .borders(Borders::ALL)
      .border_style(border_style)
      .padding(Padding { left: 0, right: 1, top: 0, bottom: 0 });
    let muted = Style::default().fg(theme.muted);
    let skeleton = Text::from(vec![
      Line::styled("─ Tables", muted),
      Line::styled(" █████████████", muted.dim()),
      Line::styled(" ██████████", muted.dim()),
      Line::styled(" ███████████████", muted.dim()),
      Line::from(""),
      Line::styled("─ Views", muted),
      Line::styled(" ███████████", muted.dim()),
      Line::styled(" ██████████████", muted.dim()),
    ]);
    f.render_widget(Paragraph::new(skeleton).block(block), area);
  }

  fn connections_height(&self) -> u16 {
    (self.connection_names().len() as u16).saturating_add(2).max(3)
  }

  fn draw_connections(
    &mut self,
    f: &mut Frame<'_>,
    area: Rect,
    focused: bool,
    app_state: &AppState,
  ) {
    self.clamp_connection_index();
    let names = self.connection_names();
    let connections_focused = focused && self.menu_focus == MenuFocus::Connections;
    let border_style = if connections_focused {
      Style::default().fg(Color::Green)
    } else if focused {
      Style::default()
    } else {
      Style::new().dim()
    };
    let block =
      Block::default().title(" Connections ").borders(Borders::ALL).border_style(border_style);
    let items: Vec<ListItem> = names
      .iter()
      .map(|name| {
        let is_current = app_state.connection_name.as_deref() == Some(name.as_str());
        let mark = if self.copied_connection_name(name) {
          " "
        } else if is_current {
          "● "
        } else {
          "  "
        };
        let style = if is_current {
          Style::default().fg(Color::Green).add_modifier(Modifier::REVERSED)
        } else if connections_focused {
          Style::default()
        } else {
          Style::new().dim()
        };
        ListItem::new(format!("{mark}{name}")).style(style)
      })
      .collect();
    let mut state = ListState::default().with_selected(Some(self.connection_index));
    let list = List::new(items).block(block).highlight_style(
      Style::default()
        .fg(if connections_focused { Color::Green } else { Color::Gray })
        .add_modifier(if focused { Modifier::BOLD } else { Modifier::REVERSED }),
    );
    f.render_stateful_widget(list, area, &mut state);
    self.connections_area = Some(area);
  }

  fn has_connections(&self) -> bool {
    !self.config.db.is_empty()
  }

  fn has_multiple_schemas(&self) -> bool {
    self.table_map.keys().len() > 1
  }

  fn connection_names(&self) -> Vec<String> {
    let mut names: Vec<String> = self.config.db.keys().cloned().collect();
    names.sort();
    names
  }

  fn selected_connection_name(&self) -> Option<String> {
    self.connection_names().get(self.connection_index).cloned()
  }

  pub fn change_focus(&mut self, new_focus: MenuFocus) {
    if self.menu_focus == new_focus {
      return;
    }
    let allowed = match new_focus {
      MenuFocus::Connections => self.has_connections(),
      MenuFocus::Schema => self.has_multiple_schemas(),
      MenuFocus::Tables => true,
    };
    if !allowed {
      return;
    }
    match new_focus {
      MenuFocus::Connections => {},
      MenuFocus::Schema => {
        self.list_state = ListState::default();
      },
      MenuFocus::Tables => {
        let entries = self.filtered_entries();
        self.list_state =
          ListState::default().with_selected(Self::first_selectable_index(&entries));
      },
    }
    self.menu_focus = new_focus;
  }

  fn focus_left(&mut self) {
    match self.menu_focus {
      MenuFocus::Tables => {
        if self.has_multiple_schemas() {
          self.change_focus(MenuFocus::Schema);
        } else {
          self.change_focus(MenuFocus::Connections);
        }
      },
      MenuFocus::Schema => self.change_focus(MenuFocus::Connections),
      MenuFocus::Connections => {},
    }
  }

  fn focus_right(&mut self) {
    match self.menu_focus {
      MenuFocus::Connections => {
        if self.has_multiple_schemas() {
          self.change_focus(MenuFocus::Schema);
        } else {
          self.change_focus(MenuFocus::Tables);
        }
      },
      MenuFocus::Schema => self.change_focus(MenuFocus::Tables),
      MenuFocus::Tables => {},
    }
  }

  fn clamp_connection_index(&mut self) {
    let last = self.connection_names().len().saturating_sub(1);
    self.connection_index = self.connection_index.min(last);
  }

  pub fn scroll_down(&mut self) {
    match self.menu_focus {
      MenuFocus::Tables => {
        let entries = self.filtered_entries();
        if entries.is_empty() {
          self.list_state = ListState::default();
          return;
        }
        let next = match self.list_state.selected() {
          Some(i) => Self::next_selectable_index(&entries, i)
            .or_else(|| Self::first_selectable_index(&entries)),
          None => Self::first_selectable_index(&entries),
        };
        self.list_state = ListState::default().with_selected(next);
      },
      MenuFocus::Schema => {
        self.schema_index = self
          .schema_index
          .saturating_add(1)
          .clamp(0, self.table_map.keys().len().saturating_sub(1))
      },
      MenuFocus::Connections => {
        let last = self.connection_names().len().saturating_sub(1);
        self.connection_index = self.connection_index.saturating_add(1).min(last);
      },
    }
  }

  pub fn scroll_up(&mut self) {
    match self.menu_focus {
      MenuFocus::Tables => {
        let entries = self.filtered_entries();
        if entries.is_empty() {
          self.list_state = ListState::default();
          return;
        }
        let prev = match self.list_state.selected() {
          Some(i) => Self::previous_selectable_index(&entries, i)
            .or_else(|| Self::last_selectable_index(&entries)),
          None => Self::last_selectable_index(&entries),
        };
        self.list_state = ListState::default().with_selected(prev);
      },
      MenuFocus::Schema => self.schema_index = self.schema_index.saturating_sub(1),
      MenuFocus::Connections => {
        self.connection_index = self.connection_index.saturating_sub(1);
      },
    }
  }

  pub fn scroll_bottom(&mut self) {
    match self.menu_focus {
      MenuFocus::Tables => {
        let entries = self.filtered_entries();
        let last = Self::last_selectable_index(&entries);
        self.list_state = ListState::default().with_selected(last);
      },
      MenuFocus::Schema => {
        self.schema_index = self.table_map.keys().len().saturating_sub(1);
      },
      MenuFocus::Connections => {
        self.connection_index = self.connection_names().len().saturating_sub(1);
      },
    }
  }

  pub fn scroll_top(&mut self) {
    match self.menu_focus {
      MenuFocus::Tables => {
        let entries = self.filtered_entries();
        let first = Self::first_selectable_index(&entries);
        self.list_state = ListState::default().with_selected(first);
      },
      MenuFocus::Schema => self.schema_index = 0,
      MenuFocus::Connections => self.connection_index = 0,
    }
  }

  pub fn reset_search(&mut self) {
    self.search = None;
    self.search_focused = false;
    let entries = self.filtered_entries();
    self.list_state = ListState::default().with_selected(Self::first_selectable_index(&entries));
  }

  fn filtered_entries(&self) -> Vec<MenuEntry> {
    let Some((_, items)) = self.table_map.get_index(self.schema_index) else {
      return vec![];
    };
    let matches_search = |name: &str, search: &Option<String>| {
      if let Some(search) = search.as_ref() {
        name.to_lowercase().contains(search.to_lowercase().trim())
      } else {
        true
      }
    };

    let tables: Vec<MenuEntry> = items
      .tables
      .iter()
      .filter(|t| matches_search(t.as_str(), &self.search))
      .cloned()
      .map(|name| MenuEntry::Item(MenuItem { name, kind: MenuItemKind::Table }))
      .collect();

    let views: Vec<MenuEntry> = items
      .views
      .iter()
      .filter(|v| matches_search(v.name.as_str(), &self.search))
      .map(|v| {
        MenuEntry::Item(MenuItem {
          name: v.name.clone(),
          kind: MenuItemKind::View { materialized: v.materialized },
        })
      })
      .collect();

    let functions: Vec<MenuEntry> = items
      .functions
      .iter()
      .filter(|f| matches_search(f.as_str(), &self.search))
      .cloned()
      .map(|name| MenuEntry::Item(MenuItem { name, kind: MenuItemKind::Function }))
      .collect();

    let mut entries = Vec::new();
    if !tables.is_empty() {
      entries.push(MenuEntry::Header("Tables".to_owned()));
      entries.extend(tables);
    }
    if !views.is_empty() {
      entries.push(MenuEntry::Header("Views".to_owned()));
      entries.extend(views);
    }
    if !functions.is_empty() {
      entries.push(MenuEntry::Header("Functions".to_owned()));
      entries.extend(functions);
    }
    entries
  }

  fn first_selectable_index(entries: &[MenuEntry]) -> Option<usize> {
    entries.iter().position(|entry| matches!(entry, MenuEntry::Item(_)))
  }

  fn last_selectable_index(entries: &[MenuEntry]) -> Option<usize> {
    entries.iter().rposition(|entry| matches!(entry, MenuEntry::Item(_)))
  }

  fn next_selectable_index(entries: &[MenuEntry], current: usize) -> Option<usize> {
    entries.iter().enumerate().skip(current + 1).find_map(|(index, entry)| {
      if matches!(entry, MenuEntry::Item(_)) { Some(index) } else { None }
    })
  }

  fn previous_selectable_index(entries: &[MenuEntry], current: usize) -> Option<usize> {
    entries
      .iter()
      .enumerate()
      .take(current)
      .rfind(|(_, entry)| matches!(entry, MenuEntry::Item(_)))
      .map(|(index, _)| index)
  }

  fn selected_item(&self) -> Option<MenuItem> {
    let entries = self.filtered_entries();
    let selected = self.list_state.selected()?;
    match entries.get(selected) {
      Some(MenuEntry::Item(item)) => Some(item.clone()),
      _ => None,
    }
  }

  fn clear_copied_target(&mut self) {
    self.copied_target = None;
  }

  fn copy_focused_name(&mut self) -> Result<()> {
    match self.menu_focus {
      MenuFocus::Schema => {
        if let Some((schema, _)) = self.table_map.get_index(self.schema_index) {
          self.command_tx.as_ref().unwrap().send(Action::CopyData(schema.clone()))?;
          self.copied_target = Some(CopiedMenuTarget::Schema(schema.clone()));
        }
      },
      MenuFocus::Tables => {
        if let Some(item) = self.selected_item()
          && let Some((schema, _)) = self.table_map.get_index(self.schema_index)
        {
          self.command_tx.as_ref().unwrap().send(Action::CopyData(item.name.clone()))?;
          self.copied_target = Some(CopiedMenuTarget::Item {
            schema: schema.clone(),
            name: item.name,
            kind: item.kind,
          });
        }
      },
      MenuFocus::Connections => {
        if let Some(name) = self.selected_connection_name() {
          self.command_tx.as_ref().unwrap().send(Action::CopyData(name.clone()))?;
          self.copied_target = Some(CopiedMenuTarget::Connection(name));
        }
      },
    }
    Ok(())
  }

  fn emit_switch_if_other(&self, name: &str, app_state: &AppState) -> Result<()> {
    if app_state.connection_name.as_deref() == Some(name) {
      return Ok(());
    }
    if let Some(tx) = self.command_tx.as_ref() {
      tx.send(Action::SwitchConnection(name.to_owned()))?;
    }
    Ok(())
  }

  pub fn select_object(&mut self, object: &ObjectRef) -> bool {
    if self.loading || self.table_map.is_empty() {
      return false;
    }

    if let Some(schema) = object.schema.as_deref() {
      if let Some(index) = self.find_schema_index(schema, object.schema_quoted) {
        if self.select_in_schema(index, object) {
          return true;
        }
        self.focus_schema(index);
        return true;
      }
      return false;
    }

    let current = self.schema_index.min(self.table_map.len().saturating_sub(1));
    if self.select_in_schema(current, object) {
      return true;
    }
    for index in 0..self.table_map.len() {
      if index != current && self.select_in_schema(index, object) {
        return true;
      }
    }
    if let Some(index) = self.find_schema_index(&object.name, object.name_quoted) {
      self.focus_schema(index);
      return true;
    }
    false
  }

  fn find_schema_index(&self, name: &str, quoted: bool) -> Option<usize> {
    self.table_map.keys().position(|schema| names_eq(schema, name, quoted))
  }

  fn select_in_schema(&mut self, schema_index: usize, object: &ObjectRef) -> bool {
    let Some((_, items)) = self.table_map.get_index(schema_index) else {
      return false;
    };
    let needle = object.name.as_str();
    let quoted = object.name_quoted;
    let found = items.tables.iter().any(|name| names_eq(name, needle, quoted))
      || items.views.iter().any(|view| names_eq(&view.name, needle, quoted))
      || items.functions.iter().any(|name| function_matches(name, needle, quoted));
    if !found {
      return false;
    }
    self.schema_index = schema_index;
    self.menu_focus = MenuFocus::Tables;
    if self.search.as_ref().is_some_and(|search| {
      !needle.to_lowercase().contains(search.to_lowercase().trim())
        && !self.function_visible_with_filter(needle, quoted, search)
    }) {
      self.search = None;
      self.search_focused = false;
    }
    let entries = self.filtered_entries();
    let selected = entries.iter().position(|entry| match entry {
      MenuEntry::Item(item) => match item.kind {
        MenuItemKind::Function => function_matches(&item.name, needle, quoted),
        _ => names_eq(&item.name, needle, quoted),
      },
      MenuEntry::Header(_) => false,
    });
    self.list_state = ListState::default().with_selected(selected);
    true
  }

  fn function_visible_with_filter(&self, needle: &str, quoted: bool, search: &str) -> bool {
    let Some((_, items)) = self.table_map.get_index(self.schema_index) else {
      return false;
    };
    items.functions.iter().any(|name| {
      function_matches(name, needle, quoted)
        && name.to_lowercase().contains(search.to_lowercase().trim())
    })
  }

  fn focus_schema(&mut self, schema_index: usize) {
    self.schema_index = schema_index;
    if self.table_map.len() > 1 {
      self.menu_focus = MenuFocus::Schema;
      self.list_state = ListState::default();
    }
  }

  fn send_preview(&self, preview: MenuPreview) -> Result<()> {
    if let Some(item) = self.selected_item()
      && let Some((schema, _)) = self.table_map.get_index(self.schema_index)
    {
      self.command_tx.as_ref().unwrap().send(Action::MenuPreview(
        preview,
        MenuTarget { schema: schema.clone(), name: item.name.clone(), kind: item.kind.clone() },
      ))?;
    }
    Ok(())
  }

  fn select_connection_at(&mut self, index: usize, app_state: &AppState) -> Result<()> {
    let names = self.connection_names();
    let Some(name) = names.get(index) else {
      return Ok(());
    };
    self.connection_index = index;
    self.menu_focus = MenuFocus::Connections;
    self.emit_switch_if_other(name, app_state)
  }

  fn copied_schema_name(&self, schema: &str) -> bool {
    matches!(self.copied_target.as_ref(), Some(CopiedMenuTarget::Schema(copied_schema)) if copied_schema == schema)
  }

  fn copied_connection_name(&self, name: &str) -> bool {
    matches!(self.copied_target.as_ref(), Some(CopiedMenuTarget::Connection(copied)) if copied == name)
  }

  fn copied_item_name(&self, schema: &str, item: &MenuItem) -> bool {
    matches!(
      self.copied_target.as_ref(),
      Some(CopiedMenuTarget::Item {
        schema: copied_schema,
        name: copied_name,
        kind: copied_kind,
      }) if copied_schema == schema && copied_name == &item.name && copied_kind == &item.kind
    )
  }
}

impl SettableTableList<'_> for Menu {
  fn set_table_list(&mut self, data: Option<Result<Rows>>) {
    log::info!("setting menu table list");
    match data {
      Some(Ok(rows)) => {
        self.loading = false;
        let mut table_map: IndexMap<String, MenuSchemaItems> = IndexMap::new();
        rows.rows.iter().for_each(|row| {
          let schema = row.first().cloned().unwrap_or_default();
          let name = row.get(1).cloned().unwrap_or_default();
          let kind =
            row.get(2).map(|value| value.to_lowercase()).unwrap_or_else(|| "table".to_owned());
          let entry = table_map.entry(schema.clone()).or_default();
          match kind.as_str() {
            "view" => entry.views.push(MenuViewItem { name, materialized: false }),
            "materialized_view" | "materialized view" | "mview" => {
              entry.views.push(MenuViewItem { name, materialized: true })
            },
            "function" => entry.functions.push(name),
            _ => entry.tables.push(name),
          }
        });
        self.table_map = table_map;
        if self.menu_focus == MenuFocus::Connections && self.has_connections() {
          self.clamp_connection_index();
        } else if self.table_map.keys().len() == 1 {
          self.menu_focus = MenuFocus::Tables;
          let entries = self.filtered_entries();
          self.list_state =
            ListState::default().with_selected(Self::first_selectable_index(&entries));
        } else {
          self.menu_focus = MenuFocus::Schema;
          self.list_state = ListState::default();
        }
      },
      Some(Err(e)) => {
        self.loading = false;
        log::error!("{e}");
      },
      None => self.loading = true,
    }
  }
}

fn names_eq(candidate: &str, needle: &str, quoted: bool) -> bool {
  if quoted { candidate == needle } else { candidate.eq_ignore_ascii_case(needle) }
}

fn function_matches(menu_name: &str, needle: &str, quoted: bool) -> bool {
  names_eq(menu_name, needle, quoted)
    || menu_name.split_once('(').is_some_and(|(head, _)| names_eq(head.trim_end(), needle, quoted))
}

impl Default for Menu {
  fn default() -> Self {
    Self::new()
  }
}

impl MenuComponent<'_> for Menu {
  fn focus_connections(&mut self, current: Option<&str>) {
    if !self.has_connections() {
      return;
    }
    self.menu_focus = MenuFocus::Connections;
    self.select_current_connection(current);
  }

  fn select_current_connection(&mut self, current: Option<&str>) {
    if let Some(name) = current
      && let Some(index) = self.connection_names().iter().position(|n| n == name)
    {
      self.connection_index = index;
    }
  }

  fn connections_focused(&self) -> bool {
    self.menu_focus == MenuFocus::Connections
  }

  fn focused_connection_name(&self) -> Option<String> {
    self.selected_connection_name()
  }

  fn select_object(&mut self, object: &ObjectRef) -> bool {
    Menu::select_object(self, object)
  }
}

impl Component for Menu {
  fn captures_key(&self, key: KeyEvent) -> bool {
    !self.loading && self.search_focused && is_printable_key(key)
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
    if matches!(mouse.kind, MouseEventKind::Up(_))
      && app_state.focus != Focus::PopUp
      && let Some(area) = self.connections_area
      && area.contains(Position::new(mouse.column, mouse.row))
    {
      self.clear_copied_target();
      let inner_y = mouse.row.saturating_sub(area.y.saturating_add(1));
      self.select_connection_at(inner_y as usize, app_state)?;
      return Ok(None);
    }
    if app_state.focus != Focus::Menu || self.loading {
      return Ok(None);
    }
    self.clear_copied_target();
    match mouse.kind {
      MouseEventKind::ScrollDown => self.scroll_down(),
      MouseEventKind::ScrollUp => self.scroll_up(),
      _ => {},
    };
    Ok(None)
  }

  fn handle_key_events(&mut self, key: KeyEvent, app_state: &AppState) -> Result<Option<Action>> {
    if app_state.focus != Focus::Menu {
      return Ok(None);
    }
    if self.loading {
      if key.code == KeyCode::Char('R') {
        self.command_tx.as_ref().unwrap().send(Action::LoadMenu)?;
      }
      return Ok(None);
    }
    self.clear_copied_target();
    match key.code {
      KeyCode::Right => self.focus_right(),
      KeyCode::Left => self.focus_left(),
      KeyCode::Down => self.scroll_down(),
      KeyCode::Up => self.scroll_up(),
      KeyCode::Char(c) => {
        if self.search.is_some() && self.search_focused {
          if let Some(search) = self.search.as_mut() {
            search.push(c);
            let entries = self.filtered_entries();
            self.list_state =
              ListState::default().with_selected(Self::first_selectable_index(&entries));
          }
        } else {
          match key.code {
            KeyCode::Char('/') => {
              if self.menu_focus != MenuFocus::Connections {
                self.search_focused = true;
                if self.search.is_none() {
                  self.search = Some("".to_owned())
                }
              }
            },
            KeyCode::Char('l') => self.focus_right(),
            KeyCode::Char('h') => self.focus_left(),
            KeyCode::Char('j') => self.scroll_down(),
            KeyCode::Char('k') => self.scroll_up(),
            KeyCode::Char('g') => self.scroll_top(),
            KeyCode::Char('G') => self.scroll_bottom(),
            KeyCode::Char('R') => self.command_tx.as_ref().unwrap().send(Action::LoadMenu)?,
            KeyCode::Char('y') => self.copy_focused_name()?,
            KeyCode::Char('d') => self.send_preview(MenuPreview::Definition)?,
            KeyCode::Char('n') if self.menu_focus == MenuFocus::Connections => {
              self.command_tx.as_ref().unwrap().send(Action::NewConnection)?;
            },
            KeyCode::Char('e') if self.menu_focus == MenuFocus::Connections => {
              self.command_tx.as_ref().unwrap().send(Action::EditConnection)?;
            },
            KeyCode::Char('t') if self.menu_focus == MenuFocus::Connections => {
              self.command_tx.as_ref().unwrap().send(Action::TestConnection)?;
            },
            KeyCode::Char('1') | KeyCode::Char('2') | KeyCode::Char('3') | KeyCode::Char('4') => {
              if self.menu_focus == MenuFocus::Tables
                && let Some(item) = self.selected_item()
              {
                let preview = match (key.code, item.kind.clone()) {
                  (KeyCode::Char('1'), MenuItemKind::Table)
                  | (KeyCode::Char('1'), MenuItemKind::View { .. }) => Some(MenuPreview::Columns),
                  (KeyCode::Char('2'), MenuItemKind::View { .. }) => Some(MenuPreview::Definition),
                  (KeyCode::Char('2'), MenuItemKind::Table) => Some(MenuPreview::Constraints),
                  (KeyCode::Char('3'), MenuItemKind::Table) => Some(MenuPreview::Indexes),
                  (KeyCode::Char('4'), MenuItemKind::Table) => Some(MenuPreview::Policies),
                  _ => None,
                };
                if let Some(preview) = preview {
                  self.send_preview(preview)?;
                }
              }
            },
            _ => {},
          }
        }
      },
      KeyCode::Enter => {
        if self.search.is_some() && self.search_focused {
          self.search_focused = false;
        } else if self.menu_focus == MenuFocus::Connections {
          if let Some(name) = self.selected_connection_name() {
            self.emit_switch_if_other(&name, app_state)?;
          }
        } else if self.menu_focus == MenuFocus::Schema {
          self.focus_right();
        } else if let Some(item) = self.selected_item() {
          let preview = match item.kind {
            MenuItemKind::Function => MenuPreview::Definition,
            _ => MenuPreview::Rows,
          };
          self.send_preview(preview)?;
        }
      },
      KeyCode::Esc => self.reset_search(),
      KeyCode::Backspace => {
        if self.search.is_some() && self.search_focused {
          if let Some(search) = self.search.as_mut() {
            if !search.is_empty() {
              search.pop();
              let entries = self.filtered_entries();
              self.list_state =
                ListState::default().with_selected(Self::first_selectable_index(&entries));
            } else {
              self.reset_search();
            }
          }
        } else if self.menu_focus == MenuFocus::Tables {
          self.focus_left();
        }
      },
      _ => {},
    }
    Ok(None)
  }

  fn handle_paste_events(&mut self, text: &str, app_state: &AppState) -> Result<Option<Action>> {
    if app_state.focus != Focus::Menu || self.loading || !self.search_focused {
      return Ok(None);
    }
    if let Some(search) = self.search.as_mut() {
      search.push_str(text);
      let entries = self.filtered_entries();
      self.list_state = ListState::default().with_selected(Self::first_selectable_index(&entries));
    }
    Ok(None)
  }

  fn draw(&mut self, f: &mut Frame<'_>, area: Rect, app_state: &AppState) -> Result<()> {
    let focused = app_state.focus == Focus::Menu;
    let theme = &app_state.theme;
    let focus_hint = self
      .config
      .keybindings
      .hint_for_action(app_state.focus, &Action::FocusMenu, "<alt+1>")
      .map_or_else(String::new, |hint| format!(" {}", format_footer_key_hint(&hint)));
    self.connections_area = None;
    let show_connections = self.has_connections();
    if self.loading {
      if show_connections {
        let conn_h = self.connections_height().min(area.height.saturating_sub(3).max(3));
        let layout = Layout::default()
          .constraints([Constraint::Length(conn_h), Constraint::Fill(1)])
          .direction(Direction::Vertical)
          .split(area);
        self.draw_connections(f, layout[0], focused, app_state);
        self.draw_loading_skeleton(f, layout[1], focused, &focus_hint, theme);
      } else {
        self.draw_loading_skeleton(f, area, focused, &focus_hint, theme);
      }
      return Ok(());
    }
    let parent_block = Block::default();
    let schema_keys: Vec<String> = self.table_map.keys().cloned().collect();
    let mut constraints: Vec<Constraint> = Vec::new();
    if self.search.is_some() {
      constraints.push(Constraint::Length(1));
    }
    if show_connections {
      constraints.push(Constraint::Length(self.connections_height()));
    }
    constraints.extend(schema_keys.iter().enumerate().map(|(i, _)| match i {
      x if x == self.schema_index => Constraint::Min(5),
      _ => Constraint::Length(1),
    }));
    let layout = Layout::default()
      .constraints(constraints)
      .direction(Direction::Vertical)
      .split(parent_block.inner(area));
    let mut offset = 0_usize;
    if let Some(search) = self.search.as_ref() {
      f.render_widget(
        Text::styled(
          "/ ".to_owned() + search.to_owned().as_str(),
          if !focused {
            Style::new().dim()
          } else if self.search_focused {
            Style::default().fg(theme.warn)
          } else {
            Style::default()
          },
        ),
        layout[offset],
      );
      offset += 1;
    }
    if show_connections {
      self.draw_connections(f, layout[offset], focused, app_state);
      offset += 1;
    }
    schema_keys.iter().enumerate().for_each(|(i, k)| {
      let layout_index = offset + i;
      let schema_label =
        if self.copied_schema_name(k) { format!("  {k}") } else { k.to_owned() };
      match i {
        x if x == self.schema_index => {
          let block = Block::default()
            .title(format!(" 󰦄  {schema_label}{focus_hint} (Schema) "))
            .borders(Borders::ALL)
            .border_style(if focused && self.menu_focus == MenuFocus::Schema {
              Style::default().fg(theme.focus)
            } else if focused {
              Style::default()
            } else {
              Style::new().dim()
            })
            .padding(Padding { left: 0, right: 1, top: 0, bottom: 0 });
          let block_margin = layout[layout_index].inner(Margin { vertical: 1, horizontal: 0 });
          let entries = self.filtered_entries();
          let entry_length = entries.len();
          let available_height = block.inner(parent_block.inner(area)).height as usize;
          let selected_index = self.list_state.selected();
          let entries_items: Vec<ListItem> = entries
            .iter()
            .enumerate()
            .map(|(i, entry)| match entry {
              MenuEntry::Header(title) => {
                ListItem::new(Text::styled(format!("─ {title}"), Style::default().fg(theme.muted)))
              },
              MenuEntry::Item(item) => {
                let is_copied = self.copied_item_name(k, item);
                let item_label = match &item.kind {
                  MenuItemKind::View { materialized: true } => {
                    format!("{} (materialized)", item.name)
                  },
                  _ => item.name.clone(),
                };
                let display_name = match &item.kind {
                  MenuItemKind::View { .. } | MenuItemKind::Table | MenuItemKind::Function => {
                    format!("{}{}", if is_copied { "   " } else { " " }, item_label)
                  },
                };
                let is_selected = selected_index == Some(i);
                if is_selected && focused && !self.search_focused {
                  match &item.kind {
                    MenuItemKind::Table => ListItem::new(Text::from(vec![
                      Line::from(display_name),
                      Line::from(if app_state.query_task_running {
                        " ├[...] Rows"
                      } else {
                        " ├[ENTER] Rows"
                      }),
                      Line::from(if app_state.query_task_running {
                        " ├[...] DDL"
                      } else {
                        " ├[d] DDL"
                      }),
                      Line::from(if app_state.query_task_running {
                        " ├[...] Columns"
                      } else {
                        " ├[1] Columns"
                      }),
                      Line::from(if app_state.query_task_running {
                        " ├[...] Constraints"
                      } else {
                        " ├[2] Constraints"
                      }),
                      Line::from(if app_state.query_task_running {
                        " ├[...] Indexes"
                      } else {
                        " ├[3] Indexes"
                      }),
                      Line::from(if app_state.query_task_running {
                        " └[...] RLS Policies"
                      } else {
                        " └[4] RLS Policies"
                      }),
                    ])),
                    MenuItemKind::View { .. } => ListItem::new(Text::from(vec![
                      Line::from(display_name),
                      Line::from(if app_state.query_task_running {
                        " ├[...] Rows"
                      } else {
                        " ├[ENTER] Rows"
                      }),
                      Line::from(if app_state.query_task_running {
                        " ├[...] Columns"
                      } else {
                        " ├[1] Columns"
                      }),
                      Line::from(if app_state.query_task_running {
                        " └[...] Schema Definition"
                      } else {
                        " └[2] Schema Definition"
                      }),
                    ])),
                    MenuItemKind::Function => ListItem::new(Text::from(vec![
                      Line::from(display_name),
                      Line::from(if app_state.query_task_running {
                        " └[...] Schema Definition"
                      } else {
                        " └[ENTER] Schema Definition"
                      }),
                    ])),
                  }
                } else {
                  ListItem::new(display_name)
                }
              },
            })
            .collect();
          let list = List::default().items(entries_items).block(block).highlight_style(
            Style::default()
              .fg(if focused && !self.search_focused && self.menu_focus == MenuFocus::Tables {
                theme.focus
              } else {
                Color::Gray
              })
              .add_modifier(if focused { Modifier::BOLD } else { Modifier::REVERSED }),
          );
          f.render_stateful_widget(list, layout[layout_index], &mut self.list_state);
          let vertical_scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .symbols(scrollbar::VERTICAL)
            .style(if focused && !self.search_focused && self.menu_focus == MenuFocus::Tables {
              Style::default().fg(theme.focus)
            } else {
              Style::default()
            });
          let mut vertical_scrollbar_state =
            ScrollbarState::new(entry_length.saturating_sub(available_height))
              .position(self.list_state.offset());
          f.render_stateful_widget(vertical_scrollbar, block_margin, &mut vertical_scrollbar_state);
        },
        x if x == self.table_map.keys().len().saturating_sub(1) => {
          f.render_widget(
            Text::styled(
              format!("└ {schema_label}"),
              if focused { Style::default() } else { Style::new().dim() },
            ),
            layout[layout_index],
          );
        },
        0 => {
          f.render_widget(
            Text::styled(
              format!("┌ {schema_label}"),
              if focused { Style::default() } else { Style::new().dim() },
            ),
            layout[layout_index],
          );
        },
        _ => f.render_widget(
          Text::styled(
            format!("├ {schema_label}"),
            if focused { Style::default() } else { Style::new().dim() },
          ),
          layout[layout_index],
        ),
      };
    });

    f.render_widget(parent_block, area);
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{components::app_state_with_focus, tui::Event};

  #[test]
  fn loading_skeleton_is_visible_before_the_menu_loads() {
    let mut menu = Menu::new();
    let backend = ratatui::backend::TestBackend::new(40, 12);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();

    terminal
      .draw(|frame| {
        menu.draw(frame, frame.area(), &app_state_with_focus(Focus::Menu)).unwrap();
      })
      .unwrap();

    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("Loading…"));
    assert!(rendered.contains("██████████"));
  }

  #[test]
  fn nested_table_actions_use_title_case() {
    let mut menu = Menu::new();
    menu.set_table_list(Some(Ok(Rows {
      headers: Vec::new(),
      rows: vec![vec!["public".into(), "users".into(), "table".into()]],
      rows_affected: None,
    })));
    let backend = ratatui::backend::TestBackend::new(40, 18);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal
      .draw(|frame| {
        menu.draw(frame, frame.area(), &app_state_with_focus(Focus::Menu)).unwrap();
      })
      .unwrap();
    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("Rows"));
    assert!(rendered.contains("DDL"));
    assert!(rendered.contains("RLS Policies"));
  }

  #[test]
  fn loading_skeleton_uses_configured_focus_hint() {
    let mut menu = Menu::new();
    let config: Config = toml::from_str(
      r#"
        [keybindings.Menu]
        "<Alt-1>" = ""
        "<Ctrl-h>" = "FocusMenu"
      "#,
    )
    .unwrap();
    menu.register_config_handler(config).unwrap();
    let backend = ratatui::backend::TestBackend::new(40, 12);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();

    terminal
      .draw(|frame| {
        menu.draw(frame, frame.area(), &app_state_with_focus(Focus::Menu)).unwrap();
      })
      .unwrap();

    let rendered: String =
      terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains("CTRL + H"));
    assert!(!rendered.contains("<alt+1>"));
    assert!(!rendered.contains("ALT + 1"));
  }

  #[test]
  fn failed_refresh_hides_skeleton_and_preserves_existing_menu() {
    let mut menu = Menu::new();
    menu.set_table_list(Some(Ok(Rows {
      headers: Vec::new(),
      rows: vec![vec!["public".into(), "users".into(), "table".into()]],
      rows_affected: None,
    })));

    menu.set_table_list(None);
    assert!(menu.loading);
    menu.set_table_list(Some(Err(color_eyre::eyre::eyre!("refresh failed"))));

    assert!(!menu.loading);
    assert_eq!(menu.table_map["public"].tables, vec!["users"]);
  }

  #[test]
  fn loading_menu_ignores_hidden_inputs_except_refresh() {
    let mut menu = Menu::new();
    menu.set_table_list(Some(Ok(Rows {
      headers: Vec::new(),
      rows: vec![
        vec!["public".into(), "users".into(), "table".into()],
        vec!["public".into(), "orders".into(), "table".into()],
      ],
      rows_affected: None,
    })));
    let selected = menu.list_state.selected();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    menu.register_action_handler(tx).unwrap();
    menu.set_table_list(None);

    for code in [KeyCode::Down, KeyCode::Char('/'), KeyCode::Enter, KeyCode::Char('1')] {
      menu
        .handle_key_events(
          KeyEvent::new(code, crossterm::event::KeyModifiers::NONE),
          &app_state_with_focus(Focus::Menu),
        )
        .unwrap();
    }
    menu
      .handle_mouse_events(
        crossterm::event::MouseEvent {
          kind: MouseEventKind::ScrollDown,
          column: 0,
          row: 0,
          modifiers: crossterm::event::KeyModifiers::NONE,
        },
        &app_state_with_focus(Focus::Menu),
      )
      .unwrap();

    assert_eq!(menu.list_state.selected(), selected);
    assert!(menu.search.is_none());
    assert!(rx.try_recv().is_err());

    menu
      .handle_key_events(
        KeyEvent::new(KeyCode::Char('R'), crossterm::event::KeyModifiers::NONE),
        &app_state_with_focus(Focus::Menu),
      )
      .unwrap();
    assert_eq!(rx.try_recv().unwrap(), Action::LoadMenu);
  }

  #[test]
  fn loading_menu_ignores_paste_into_hidden_search() {
    let mut menu = Menu::new();
    menu.search = Some("user".to_owned());
    menu.search_focused = true;

    menu.handle_paste_events("s", &app_state_with_focus(Focus::Menu)).unwrap();

    assert_eq!(menu.search.as_deref(), Some("user"));
  }

  #[test]
  fn paste_appends_to_focused_search_and_selects_first_match() {
    let mut menu = Menu::new();
    menu.loading = false;
    menu.menu_focus = MenuFocus::Tables;
    menu.search = Some("user".to_string());
    menu.search_focused = true;
    menu.table_map.insert(
      "public".to_string(),
      MenuSchemaItems {
        tables: vec!["users".to_string(), "orders".to_string()],
        ..MenuSchemaItems::default()
      },
    );

    menu
      .handle_events(
        Some(Event::Paste("s\n".to_string())),
        Vec::new(),
        &app_state_with_focus(Focus::Menu),
      )
      .unwrap();

    assert_eq!(menu.search.as_deref(), Some("users\n"));
    assert_eq!(menu.list_state.selected(), Some(1));
  }

  #[test]
  fn paste_is_ignored_when_search_is_not_focused() {
    let mut menu = Menu::new();
    menu.loading = false;
    menu.search = Some("user".to_string());

    menu
      .handle_events(
        Some(Event::Paste("s".to_string())),
        Vec::new(),
        &app_state_with_focus(Focus::Menu),
      )
      .unwrap();

    assert_eq!(menu.search.as_deref(), Some("user"));
  }

  fn dummy_db_config(names: &[&str]) -> Config {
    use crate::config::{ConnectionString, DatabaseConnection};
    let mut config = Config::default();
    for name in names {
      config.db.insert(
        (*name).to_owned(),
        DatabaseConnection {
          driver: crate::cli::Driver::Postgres,
          connection: ConnectionString::Raw {
            connection_string: "postgres://localhost/db".to_owned(),
          },
          default: false,
          enable_cleartext_plugin: None,
        },
      );
    }
    config
  }

  fn menu_with_schemas_and_dbs(schemas: &[&str], dbs: &[&str]) -> Menu {
    let mut menu = Menu::new();
    menu.register_config_handler(dummy_db_config(dbs)).unwrap();
    let rows: Vec<Vec<String>> = schemas
      .iter()
      .map(|schema| vec![(*schema).to_owned(), "users".to_owned(), "table".to_owned()])
      .collect();
    menu.set_table_list(Some(Ok(Rows { headers: Vec::new(), rows, rows_affected: None })));
    menu
  }

  fn menu_with_public_users() -> (Menu, tokio::sync::mpsc::UnboundedReceiver<Action>) {
    let mut menu = Menu::new();
    menu.set_table_list(Some(Ok(Rows {
      headers: Vec::new(),
      rows: vec![vec!["public".into(), "users".into(), "table".into()]],
      rows_affected: None,
    })));
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    menu.register_action_handler(tx).unwrap();
    (menu, rx)
  }

  fn users_definition() -> Action {
    Action::MenuPreview(
      MenuPreview::Definition,
      MenuTarget { schema: "public".into(), name: "users".into(), kind: MenuItemKind::Table },
    )
  }

  #[test]
  fn d_previews_table_definition() {
    let (mut menu, mut rx) = menu_with_public_users();
    menu
      .handle_key_events(
        KeyEvent::new(KeyCode::Char('d'), crossterm::event::KeyModifiers::NONE),
        &app_state_with_focus(Focus::Menu),
      )
      .unwrap();
    assert_eq!(rx.try_recv().unwrap(), users_definition());
  }

  #[test]
  fn d_previews_view_definition() {
    let mut menu = Menu::new();
    menu.set_table_list(Some(Ok(Rows {
      headers: Vec::new(),
      rows: vec![vec!["public".into(), "active_users".into(), "view".into()]],
      rows_affected: None,
    })));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    menu.register_action_handler(tx).unwrap();
    menu
      .handle_key_events(
        KeyEvent::new(KeyCode::Char('d'), crossterm::event::KeyModifiers::NONE),
        &app_state_with_focus(Focus::Menu),
      )
      .unwrap();
    assert_eq!(
      rx.try_recv().unwrap(),
      Action::MenuPreview(
        MenuPreview::Definition,
        MenuTarget {
          schema: "public".into(),
          name: "active_users".into(),
          kind: MenuItemKind::View { materialized: false },
        },
      )
    );
  }

  #[test]
  fn d_while_searching_does_not_preview() {
    let (mut menu, mut rx) = menu_with_public_users();
    let focus = app_state_with_focus(Focus::Menu);
    menu
      .handle_key_events(
        KeyEvent::new(KeyCode::Char('/'), crossterm::event::KeyModifiers::NONE),
        &focus,
      )
      .unwrap();
    menu
      .handle_key_events(
        KeyEvent::new(KeyCode::Char('d'), crossterm::event::KeyModifiers::NONE),
        &focus,
      )
      .unwrap();
    assert!(rx.try_recv().is_err());
    assert_eq!(menu.search.as_deref(), Some("d"));
  }

  fn catalog_menu(rows: Vec<Vec<String>>) -> Menu {
    let mut menu = Menu::new();
    menu.set_table_list(Some(Ok(Rows { headers: Vec::new(), rows, rows_affected: None })));
    menu
  }

  fn menu_state(connection_name: Option<&str>) -> AppState {
    let mut state = app_state_with_focus(Focus::Menu);
    state.connection_name = connection_name.map(str::to_owned);
    state
  }

  fn press(menu: &mut Menu, code: KeyCode, state: &AppState) {
    menu
      .handle_key_events(KeyEvent::new(code, crossterm::event::KeyModifiers::NONE), state)
      .unwrap();
  }

  fn render_menu(menu: &mut Menu, state: &AppState) -> String {
    let backend = ratatui::backend::TestBackend::new(40, 16);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|frame| menu.draw(frame, frame.area(), state).unwrap()).unwrap();
    terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect()
  }

  #[test]
  fn connections_band_hidden_when_db_is_empty() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &[]);
    let rendered = render_menu(&mut menu, &menu_state(None));
    assert!(!rendered.contains("Connections"));
  }

  #[test]
  fn connections_band_lists_sorted_names() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &["zeta", "alpha"]);
    let rendered = render_menu(&mut menu, &menu_state(None));
    assert!(rendered.contains("Connections"));
    let alpha = rendered.find("alpha").expect("alpha");
    let zeta = rendered.find("zeta").expect("zeta");
    assert!(alpha < zeta, "names should be sorted");
  }

  #[test]
  fn current_connection_is_marked() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &["alpha", "zeta"]);
    let rendered = render_menu(&mut menu, &menu_state(Some("zeta")));
    assert!(rendered.contains("● zeta"));
  }

  #[test]
  fn select_current_connection_sets_index_without_focusing() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &["alpha", "zeta"]);
    assert!(!menu.connections_focused());
    assert_eq!(menu.focused_connection_name().as_deref(), Some("alpha"));
    menu.select_current_connection(Some("zeta"));
    assert!(!menu.connections_focused());
    assert_eq!(menu.focused_connection_name().as_deref(), Some("zeta"));
    let rendered = render_menu(&mut menu, &menu_state(Some("zeta")));
    assert!(rendered.contains("● zeta"));
  }

  #[test]
  fn enter_on_other_connection_emits_switch() {
    let mut menu = menu_with_schemas_and_dbs(&["public", "other"], &["alpha", "zeta"]);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    menu.register_action_handler(tx).unwrap();
    menu.focus_connections(Some("alpha"));
    press(&mut menu, KeyCode::Down, &menu_state(Some("alpha")));
    press(&mut menu, KeyCode::Enter, &menu_state(Some("alpha")));
    assert_eq!(rx.try_recv().unwrap(), Action::SwitchConnection("zeta".to_owned()));
  }

  #[test]
  fn n_e_t_from_connections_emit_actions() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &["alpha"]);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    menu.register_action_handler(tx).unwrap();
    menu.focus_connections(Some("alpha"));
    let state = menu_state(Some("alpha"));
    press(&mut menu, KeyCode::Char('n'), &state);
    press(&mut menu, KeyCode::Char('e'), &state);
    press(&mut menu, KeyCode::Char('t'), &state);
    assert_eq!(rx.try_recv().unwrap(), Action::NewConnection);
    assert_eq!(rx.try_recv().unwrap(), Action::EditConnection);
    assert_eq!(rx.try_recv().unwrap(), Action::TestConnection);
  }

  #[test]
  fn n_from_schema_is_ignored() {
    let mut menu = menu_with_schemas_and_dbs(&["public", "other"], &["alpha"]);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    menu.register_action_handler(tx).unwrap();
    assert_eq!(menu.menu_focus, MenuFocus::Schema);
    press(&mut menu, KeyCode::Char('n'), &menu_state(None));
    press(&mut menu, KeyCode::Char('e'), &menu_state(None));
    press(&mut menu, KeyCode::Char('t'), &menu_state(None));
    assert!(rx.try_recv().is_err());
  }

  #[test]
  fn enter_on_current_connection_is_noop() {
    let mut menu = menu_with_schemas_and_dbs(&["public", "other"], &["alpha", "zeta"]);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    menu.register_action_handler(tx).unwrap();
    menu.focus_connections(Some("alpha"));
    press(&mut menu, KeyCode::Enter, &menu_state(Some("alpha")));
    assert!(rx.try_recv().is_err());
  }

  #[test]
  fn h_from_schema_reaches_connections() {
    let mut menu = menu_with_schemas_and_dbs(&["public", "other"], &["alpha"]);
    assert_eq!(menu.menu_focus, MenuFocus::Schema);
    press(&mut menu, KeyCode::Char('h'), &menu_state(None));
    assert_eq!(menu.menu_focus, MenuFocus::Connections);
  }

  #[test]
  fn h_from_tables_with_one_schema_reaches_connections() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &["alpha"]);
    assert_eq!(menu.menu_focus, MenuFocus::Tables);
    press(&mut menu, KeyCode::Char('h'), &menu_state(None));
    assert_eq!(menu.menu_focus, MenuFocus::Connections);
  }

  #[test]
  fn l_from_connections_with_one_schema_reaches_tables() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &["alpha"]);
    menu.focus_connections(None);
    press(&mut menu, KeyCode::Char('l'), &menu_state(None));
    assert_eq!(menu.menu_focus, MenuFocus::Tables);
  }

  #[test]
  fn slash_is_ignored_from_connections() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &["alpha"]);
    menu.focus_connections(None);
    press(&mut menu, KeyCode::Char('/'), &menu_state(None));
    assert!(menu.search.is_none());
    assert!(!menu.search_focused);
  }

  #[test]
  fn zero_db_keeps_two_level_h_l() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &[]);
    assert_eq!(menu.menu_focus, MenuFocus::Tables);
    press(&mut menu, KeyCode::Char('h'), &menu_state(None));
    assert_eq!(menu.menu_focus, MenuFocus::Tables);
  }

  #[test]
  fn digits_from_connections_do_not_preview_tables() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &["alpha"]);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    menu.register_action_handler(tx).unwrap();
    menu.focus_connections(None);
    press(&mut menu, KeyCode::Char('1'), &menu_state(Some("alpha")));
    assert!(rx.try_recv().is_err());
  }

  #[test]
  fn connection_click_is_ignored_while_a_popup_is_open() {
    let mut menu = menu_with_schemas_and_dbs(&["public"], &["alpha", "zeta"]);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    menu.register_action_handler(tx).unwrap();
    let mut focus_state = menu_state(Some("alpha"));
    let _ = render_menu(&mut menu, &focus_state);
    focus_state.focus = Focus::PopUp;
    let area = menu.connections_area.expect("connections band after draw");
    menu
      .handle_mouse_events(
        crossterm::event::MouseEvent {
          kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
          column: area.x.saturating_add(2),
          row: area.y.saturating_add(2),
          modifiers: crossterm::event::KeyModifiers::NONE,
        },
        &focus_state,
      )
      .unwrap();
    assert!(rx.try_recv().is_err());
  }

  fn object(schema: Option<&str>, name: &str) -> ObjectRef {
    ObjectRef {
      schema: schema.map(str::to_owned),
      name: name.to_owned(),
      schema_quoted: false,
      name_quoted: false,
    }
  }

  #[test]
  fn select_object_selects_qualified_table() {
    let mut menu = catalog_menu(vec![
      vec!["public".into(), "users".into(), "table".into()],
      vec!["other".into(), "orders".into(), "table".into()],
    ]);
    assert!(menu.select_object(&object(Some("public"), "users")));
    assert_eq!(menu.schema_index, 0);
    assert_eq!(menu.menu_focus, MenuFocus::Tables);
    assert_eq!(menu.selected_item().map(|item| item.name), Some("users".into()));
  }

  #[test]
  fn select_object_prefers_the_current_schema_when_unqualified() {
    let mut menu = catalog_menu(vec![
      vec!["public".into(), "users".into(), "table".into()],
      vec!["other".into(), "users".into(), "table".into()],
    ]);
    menu.schema_index = 1;
    assert!(menu.select_object(&object(None, "users")));
    assert_eq!(menu.schema_index, 1);
    assert_eq!(menu.selected_item().map(|item| item.name), Some("users".into()));
  }

  #[test]
  fn select_object_matches_function_name_before_paren() {
    let mut menu = catalog_menu(vec![vec!["public".into(), "foo(int)".into(), "function".into()]]);
    assert!(menu.select_object(&object(None, "foo")));
    assert_eq!(menu.selected_item().map(|item| item.name), Some("foo(int)".into()));
  }

  #[test]
  fn select_object_clears_search_when_it_would_hide_the_hit() {
    let mut menu = catalog_menu(vec![
      vec!["public".into(), "users".into(), "table".into()],
      vec!["public".into(), "orders".into(), "table".into()],
    ]);
    menu.search = Some("ord".into());
    assert!(menu.select_object(&object(None, "users")));
    assert!(menu.search.is_none());
    assert_eq!(menu.selected_item().map(|item| item.name), Some("users".into()));
  }

  #[test]
  fn select_object_miss_returns_false() {
    let mut menu = catalog_menu(vec![vec!["public".into(), "users".into(), "table".into()]]);
    assert!(!menu.select_object(&object(None, "nope")));
    assert_eq!(menu.selected_item().map(|item| item.name), Some("users".into()));
  }
}
