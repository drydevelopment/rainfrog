use ratatui::style::{Color, Style};
use serde::{Deserialize, Deserializer};

use crate::config::parse_color;

/// Semantic chrome colors. Defaults match today's hardcoded TUI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
  pub focus: Color,
  pub muted: Color,
  pub keyword: Color,
  pub string: Color,
  pub number: Color,
  pub line_number: Color,
  pub selection: Color,
  pub statement: Color,
  pub ok: Color,
  pub error: Color,
  pub warn: Color,
  pub list: Color,
  pub help: Color,
  pub popup: Color,
}

impl Default for Theme {
  fn default() -> Self {
    Self {
      focus: Color::Green,
      muted: Color::DarkGray,
      keyword: Color::Magenta,
      string: Color::Cyan,
      number: Color::LightYellow,
      line_number: Color::Yellow,
      selection: Color::LightBlue,
      statement: Color::DarkGray,
      ok: Color::Green,
      error: Color::Red,
      warn: Color::Yellow,
      list: Color::White,
      help: Color::Gray,
      popup: Color::Black,
    }
  }
}

impl Theme {
  pub fn focused_border(&self, focused: bool) -> Style {
    if focused { Style::default().fg(self.focus) } else { Style::new().dim() }
  }
}

#[derive(Default, Deserialize)]
struct ThemeFile {
  focus: Option<String>,
  muted: Option<String>,
  keyword: Option<String>,
  string: Option<String>,
  number: Option<String>,
  line_number: Option<String>,
  selection: Option<String>,
  statement: Option<String>,
  ok: Option<String>,
  error: Option<String>,
  warn: Option<String>,
  list: Option<String>,
  help: Option<String>,
  popup: Option<String>,
}

impl<'de> Deserialize<'de> for Theme {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let file = ThemeFile::deserialize(deserializer)?;
    let defaults = Theme::default();
    Ok(Self {
      focus: token(file.focus, defaults.focus),
      muted: token(file.muted, defaults.muted),
      keyword: token(file.keyword, defaults.keyword),
      string: token(file.string, defaults.string),
      number: token(file.number, defaults.number),
      line_number: token(file.line_number, defaults.line_number),
      selection: token(file.selection, defaults.selection),
      statement: token(file.statement, defaults.statement),
      ok: token(file.ok, defaults.ok),
      error: token(file.error, defaults.error),
      warn: token(file.warn, defaults.warn),
      list: token(file.list, defaults.list),
      help: token(file.help, defaults.help),
      popup: token(file.popup, defaults.popup),
    })
  }
}

fn token(value: Option<String>, default: Color) -> Color {
  value.as_deref().and_then(parse_theme_color).unwrap_or(default)
}

/// Named ratatui colors first so `green` stays `Color::Green` (not indexed 2).
fn parse_theme_color(s: &str) -> Option<Color> {
  match s.trim().to_ascii_lowercase().as_str() {
    "green" => Some(Color::Green),
    "red" => Some(Color::Red),
    "yellow" => Some(Color::Yellow),
    "blue" => Some(Color::Blue),
    "magenta" => Some(Color::Magenta),
    "cyan" => Some(Color::Cyan),
    "white" => Some(Color::White),
    "black" => Some(Color::Black),
    "gray" | "grey" => Some(Color::Gray),
    "darkgray" | "dark gray" | "darkgrey" | "dark grey" => Some(Color::DarkGray),
    "lightblue" | "light blue" => Some(Color::LightBlue),
    "lightyellow" | "light yellow" => Some(Color::LightYellow),
    "lightgreen" | "light green" => Some(Color::LightGreen),
    "lightred" | "light red" => Some(Color::LightRed),
    "lightmagenta" | "light magenta" => Some(Color::LightMagenta),
    "lightcyan" | "light cyan" => Some(Color::LightCyan),
    "reset" => Some(Color::Reset),
    other => parse_color(other),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::config::Config;

  #[test]
  fn omitted_theme_keeps_today_colors() {
    let config: Config = toml::from_str(crate::config::default_config_contents()).unwrap();
    assert_eq!(config.theme, Theme::default());
    assert_eq!(config.theme.focus, Color::Green);
    assert_eq!(config.theme.keyword, Color::Magenta);
    assert_eq!(config.theme.popup, Color::Black);
  }

  #[test]
  fn override_focus_leaves_other_tokens() {
    let config: Config = toml::from_str(
      r#"
        [theme]
        focus = "cyan"
      "#,
    )
    .unwrap();
    assert_eq!(config.theme.focus, Color::Cyan);
    assert_eq!(config.theme.keyword, Color::Magenta);
    assert_eq!(config.theme.ok, Color::Green);
  }

  #[test]
  fn unknown_color_falls_back_to_default() {
    let config: Config = toml::from_str(
      r#"
        [theme]
        focus = "bogus"
      "#,
    )
    .unwrap();
    assert_eq!(config.theme.focus, Color::Green);
  }

  #[test]
  fn named_green_is_color_green_not_indexed() {
    let config: Config = toml::from_str(
      r#"
        [theme]
        focus = "green"
      "#,
    )
    .unwrap();
    assert_eq!(config.theme.focus, Color::Green);
    assert_ne!(config.theme.focus, Color::Indexed(2));
  }

  #[test]
  fn override_popup_leaves_other_tokens() {
    let config: Config = toml::from_str(
      r#"
        [theme]
        popup = "cyan"
      "#,
    )
    .unwrap();
    assert_eq!(config.theme.popup, Color::Cyan);
    assert_eq!(config.theme.focus, Color::Green);
  }
}
