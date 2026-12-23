use ratatui::style::Color;
use serde::{Deserialize, Serialize};

use crate::theme::Theme;

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Focus {
  #[default]
  Menu,
  Editor,
  History,
  Data,
  PopUp,
  Favorites,
}

impl Focus {
  pub fn tab_color(&self, theme: &Theme) -> Color {
    match self {
      Focus::Editor | Focus::History | Focus::Favorites => theme.focus,
      Focus::Menu | Focus::Data | Focus::PopUp => Color::default(),
    }
  }

  pub fn tab_index(&self) -> usize {
    match self {
      Focus::Editor => 0,
      Focus::History => 1,
      Focus::Favorites | Focus::Menu | Focus::Data | Focus::PopUp => 2,
    }
  }
}
