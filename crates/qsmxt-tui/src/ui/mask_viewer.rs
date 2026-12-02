//! The Masking section's Preview mask button and the line under it (browser build): what the
//! page's viewer found ([`crate::mask_viewer`]). Drawn as the Execution tab's Run button is.

use super::*;
use crate::mask_viewer::{summary, Tone, NEEDS_DATASET};

/// The Preview mask button: as Run looks, muted while there is no dataset to preview.
pub(super) fn button_line(app: &App, focused: bool, focused_help: &mut Option<String>) -> Line<'static> {
    let ready = !app.form.bids_dir.trim().is_empty();
    let label = " ◉ Preview mask ";
    let key = Style::default().fg(Color::DarkGray);
    if focused {
        *focused_help = Some(if ready {
            "Show this mask in the page's Mask preview, beside the terminal; with its Live box ticked it follows every change".to_string()
        } else {
            NEEDS_DATASET.to_string()
        });
    }
    let button = match (ready, focused) {
        (true, true) => Style::default().fg(Color::Black).bg(Color::Green).add_modifier(Modifier::BOLD),
        (true, false) => Style::default().fg(Color::Green).add_modifier(Modifier::BOLD | Modifier::REVERSED),
        (false, true) => Style::default().fg(Color::Black).bg(Color::DarkGray),
        (false, false) => Style::default().fg(Color::DarkGray).add_modifier(Modifier::REVERSED),
    };
    let mut spans = vec![Span::raw("  "), Span::styled(label, button)];
    if focused && ready {
        spans.push(Span::styled("  Enter", key));
    }
    Line::from(spans)
}

/// What the last preview found, or where it stands: a failure in red, a hint muted.
pub(super) fn stats_line(app: &App) -> Line<'static> {
    let (text, tone) = summary(app);
    let style = match tone {
        Tone::Failed => Style::default().fg(Color::Red),
        Tone::Hint => Style::default().fg(Color::DarkGray),
        Tone::Info => Style::default().fg(Color::Cyan),
    };
    Line::from(Span::styled(format!("  {text}"), style))
}
