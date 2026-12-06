//! The browser build's look: the page's colours, rounded corners and hover, so the TUI reads as a
//! panel of the page rather than a terminal inside it.
//!
//! The page sends its colour tokens (`"theme": {"background": "#111318", …}`, [`Theme`]). Once
//! it has, every frame is finished ([`finish`]) by turning the TUI's terminal colours into the
//! page's as 24-bit colour (its accent for cyan and magenta, its muted text for dark grey, its
//! border colour for the lines of boxes), rounding the corners of boxes, and shading what the
//! mouse is over. Where the mouse is also says which pointer the page shows ([`cursor`]).
//! Native builds receive no theme: their frames are drawn as they always were.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use serde_json::Value;

use crate::app::App;
use crate::mouse::{Hit, InputTarget};

/// The page's colour tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub background: Color,
    pub surface: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
}

const TOKENS: [&str; 9] = ["background", "surface", "border", "text", "muted", "accent", "success", "warning", "danger"];

/// `#rrggbb` (or `#rgb`) as a 24-bit colour.
fn hex(s: &str) -> Option<Color> {
    let h = s.trim().strip_prefix('#')?;
    let h: String = match h.len() {
        3 => h.chars().flat_map(|c| [c, c]).collect(),
        6 => h.to_string(),
        _ => return None,
    };
    let v = u32::from_str_radix(&h, 16).ok()?;
    Some(Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Reads a `theme` message: every token, each a hex colour.
pub fn theme(v: &Value) -> Result<Theme, String> {
    let o = v.as_object().ok_or("theme: give an object of colour tokens")?;
    if let Some(k) = o.keys().find(|k| !TOKENS.contains(&k.as_str())) {
        return Err(format!("theme: unknown token {k}"));
    }
    let get = |k: &str| {
        let s = o.get(k).and_then(Value::as_str).ok_or_else(|| format!("theme: {k} is missing"))?;
        hex(s).ok_or_else(|| format!("theme: {k} {s} is not a #rrggbb colour"))
    };
    Ok(Theme {
        background: get("background")?, surface: get("surface")?, border: get("border")?, text: get("text")?,
        muted: get("muted")?, accent: get("accent")?, success: get("success")?, warning: get("warning")?, danger: get("danger")?,
    })
}

/// The look as the page has set it, and where the mouse is.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Look {
    pub theme: Option<Theme>,
    /// The cell under the mouse, as last reported.
    pub hover: Option<(u16, u16)>,
}

impl Theme {
    /// A terminal colour as the page's.
    fn map(&self, c: Color, line: bool) -> Color {
        match c {
            Color::Black => self.background,
            Color::Red | Color::LightRed => self.danger,
            Color::Green | Color::LightGreen => self.success,
            Color::Yellow | Color::LightYellow => self.warning,
            Color::Blue | Color::LightBlue | Color::Magenta | Color::LightMagenta | Color::Cyan | Color::LightCyan => self.accent,
            Color::DarkGray | Color::Indexed(240) if line => self.border,
            Color::DarkGray | Color::Indexed(244) => self.muted,
            Color::Indexed(240) => self.border,
            Color::Indexed(237) => self.surface,
            Color::Gray | Color::White | Color::Indexed(250) => self.text,
            other => other,
        }
    }

    /// A background as the page's: a dark grey one is a raised surface.
    fn map_bg(&self, c: Color) -> Color {
        match c {
            Color::DarkGray | Color::Indexed(237) => self.surface,
            Color::Gray => self.border,
            other => self.map(other, false),
        }
    }

    /// Halfway between `a` and `b` (for the hover shade).
    fn mix(a: Color, b: Color, t: f32) -> Color {
        match (a, b) {
            (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
                let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
                Color::Rgb(m(r1, r2), m(g1, g2), m(b1, b2))
            }
            _ => a,
        }
    }
}

/// A box-drawing character (a border or divider).
fn is_line(symbol: &str) -> bool {
    symbol.chars().next().is_some_and(|c| ('\u{2500}'..='\u{257f}').contains(&c))
}

/// The page's look on a drawn frame: its colours, rounded corners, and the shade under the mouse.
pub fn finish(buf: &mut Buffer, app: &App) {
    let Some(t) = app.look.theme else { return };
    let area = buf.area;
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            let line = is_line(cell.symbol());
            let fg = if line && cell.fg == Color::Reset { t.border } else { t.map(cell.fg, line) };
            let bg = t.map_bg(cell.bg);
            cell.set_fg(fg).set_bg(bg);
            let round = match cell.symbol() {
                "┌" => Some("╭"),
                "┐" => Some("╮"),
                "└" => Some("╰"),
                "┘" => Some("╯"),
                _ => None,
            };
            if let Some(r) = round {
                cell.set_symbol(r);
            }
        }
    }
    if let Some(r) = hovered(app) {
        let shade = Theme::mix(t.background, t.surface, 0.85);
        for y in r.top()..r.bottom().min(area.bottom()) {
            for x in r.left()..r.right().min(area.right()) {
                let cell = &mut buf[(x, y)];
                if cell.bg == Color::Reset || cell.bg == t.background {
                    cell.set_bg(shade);
                }
            }
        }
    }
}

/// What the mouse is over, and the part of it that is shaded: the line under it in a list or the
/// settings, or the whole tab or button.
fn hovered(app: &App) -> Option<Rect> {
    let (x, y) = app.look.hover?;
    let (area, hit) = app.hits.at(x, y)?;
    if app.top_modal().is_some() != hit.in_popup() {
        return None;
    }
    let line = Rect { y, height: 1, ..area };
    match hit {
        Hit::Rows { .. } | Hit::Pipelines | Hit::Picker { .. } | Hit::Input(_) | Hit::VariantRow(_) | Hit::AxisChoice(_) => Some(line),
        Hit::Tab(_) | Hit::SubTab(_) | Hit::Button(_) | Hit::AdviceRow(_) | Hit::PageButton | Hit::Finish | Hit::Quit => Some(area),
        Hit::Page | Hit::Popup => None,
    }
}

/// The pointer the page shows over the TUI: `pointer` over what a click acts on, `text` over a
/// field to type in, else `default`.
pub fn cursor(app: &App) -> &'static str {
    let Some((x, y)) = app.look.hover else { return "default" };
    let Some((_, hit)) = app.hits.at(x, y) else { return "default" };
    if app.top_modal().is_some() != hit.in_popup() {
        return "default";
    }
    match hit {
        // The Input page's fields after its mode picker (field 0): the folders and config to type.
        Hit::Input(InputTarget::Io(field)) if field > 0 && field < App::INPUT_IO_FIELDS => "text",
        Hit::Page | Hit::Popup => "default",
        _ => "pointer",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::Cell;
    use serde_json::json;

    fn tokens() -> Value {
        json!({"background": "#111318", "surface": "#1a1d24", "border": "#2c313b", "text": "#e6e8ec", "muted": "#9aa1ad",
               "accent": "#9d6bff", "success": "#4cc38a", "warning": "#f5c46b", "danger": "#ff6b6b"})
    }

    #[test]
    fn a_theme_is_read_from_hex_tokens() {
        let t = theme(&tokens()).unwrap();
        assert_eq!(t.background, Color::Rgb(0x11, 0x13, 0x18));
        assert_eq!(t.accent, Color::Rgb(0x9d, 0x6b, 0xff));
        let mut short = tokens();
        short["accent"] = json!("#fff");
        assert_eq!(theme(&short).unwrap().accent, Color::Rgb(255, 255, 255));
        let mut bad = tokens();
        bad["danger"] = json!("red");
        assert!(theme(&bad).unwrap_err().contains("danger"));
        bad = tokens();
        bad.as_object_mut().unwrap().remove("muted");
        assert!(theme(&bad).unwrap_err().contains("muted"));
        assert!(theme(&json!({"glow": "#000000"})).is_err());
    }

    #[test]
    fn a_frame_takes_the_pages_colours_and_round_corners() {
        let mut app = App::new_for_trial();
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
        buf[(0, 0)] = Cell::new("┌");
        buf[(1, 0)].set_symbol("a").set_fg(Color::Cyan).set_bg(Color::DarkGray);
        buf[(2, 0)].set_symbol("b").set_fg(Color::DarkGray);
        buf[(3, 0)].set_symbol("c").set_fg(Color::Yellow);
        let before = buf.clone();
        finish(&mut buf, &app);
        assert_eq!(buf, before, "no theme (native): the frame is left as drawn");
        app.look.theme = Some(theme(&tokens()).unwrap());
        finish(&mut buf, &app);
        let t = app.look.theme.unwrap();
        assert_eq!((buf[(0, 0)].symbol(), buf[(0, 0)].fg), ("╭", t.border));
        assert_eq!((buf[(1, 0)].fg, buf[(1, 0)].bg), (t.accent, t.surface));
        assert_eq!(buf[(2, 0)].fg, t.muted);
        assert_eq!(buf[(3, 0)].fg, t.warning);
    }

    #[test]
    fn the_mouse_shades_what_it_is_over_and_sets_the_pointer() {
        let mut app = App::new_for_trial();
        app.tip_modal = None;
        app.look.theme = Some(theme(&tokens()).unwrap());
        app.hits.add(Rect::new(2, 0, 5, 1), Hit::Tab(1));
        assert_eq!(cursor(&app), "default");
        app.look.hover = Some((3, 0));
        assert_eq!(cursor(&app), "pointer");
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
        finish(&mut buf, &app);
        assert_ne!(buf[(3, 0)].bg, Color::Reset);
        assert_eq!(buf[(0, 0)].bg, Color::Reset, "only what is under the mouse is shaded");
        app.look.hover = Some((3, 1));
        assert_eq!(cursor(&app), "default");
    }
}
