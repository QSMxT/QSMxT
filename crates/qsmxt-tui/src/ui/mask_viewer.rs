//! The Masking section's lines about the page's mask viewer (browser build): its keys, and what
//! the last preview found ([`crate::mask_viewer`]).

use super::*;

/// Draws the viewer's two lines at the top of `area` when the page has a viewer and the Masking
/// section is open; returns the room left for the rows.
pub(super) fn draw_viewer_lines(f: &mut Frame, app: &App, area: Rect) -> Rect {
    if !app.viewer.linked || !app.mask_in_focus() || area.height < 6 {
        return area;
    }
    let key = |k: &'static str| Span::styled(k, Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD));
    let dim = |t: String| Span::styled(t, Style::default().fg(Color::DarkGray));
    let live = if app.viewer.live { Span::styled("on", Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)) } else { dim("off".into()) };
    let keys = Line::from(vec![
        dim(" Viewer: ".into()), key("p"), dim(" preview mask in viewer · ".into()), key("l"), dim(" live preview: ".into()), live,
    ]);
    let (text, tone) = crate::mask_viewer::summary(app);
    let style = match tone {
        crate::mask_viewer::Tone::Failed => Style::default().fg(Color::Red),
        crate::mask_viewer::Tone::Hint => Style::default().fg(Color::DarkGray),
        crate::mask_viewer::Tone::Info => Style::default().fg(Color::Cyan),
    };
    let text = format!(" {text}");
    // The statistics wrap rather than lose their end on a narrow terminal; a blank line follows.
    let wrapped = (text.chars().count() as u16).div_ceil(area.width.max(1)).clamp(1, 3);
    let stats = Paragraph::new(Line::from(Span::styled(text, style))).wrap(Wrap { trim: false });
    let [keys_area, stats_area, _, rest] = Layout::default().direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(wrapped), Constraint::Length(1), Constraint::Min(1)]).areas(area);
    f.render_widget(Paragraph::new(keys), keys_area);
    f.render_widget(stats, stats_area);
    rest
}
