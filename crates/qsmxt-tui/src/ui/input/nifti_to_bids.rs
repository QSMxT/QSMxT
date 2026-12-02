//! The NIfTI to BIDS section: where QSMxT would put each image, the scans' echo times, field
//! strength and B0 direction, what is still in the way, and the Convert button.

use super::*;
use crate::app::{NiftiCol, NiftiFocus, NiftiState};
use qsmxt_io::nifti::mapping::Role;

/// The table's columns: header and width.
const COLUMNS: [(NiftiCol, &str, usize); 5] =
    [(NiftiCol::Role, "Role", 11), (NiftiCol::Sub, "Subject", 10), (NiftiCol::Ses, "Session", 9), (NiftiCol::Run, "Run", 5), (NiftiCol::Echo, "Echo", 6)];
/// Where a parameter's value starts (after its label).
pub(super) const NIFTI_VALUE_X: usize = 24;
/// Where the table's first column starts.
const TABLE_X: usize = 4;

/// Where each focusable thing of the section is: its line (from the section's first), and the
/// column its text starts at when it is edited.
pub(super) type NiftiLines = Vec<(NiftiFocus, usize, usize)>;

fn heading(text: String) -> Line<'static> {
    Line::from(Span::styled(text, Style::default().fg(Color::DarkGray).add_modifier(Modifier::BOLD)))
}

fn muted(text: String) -> Line<'static> {
    Line::from(Span::styled(text, Style::default().fg(Color::DarkGray)))
}

/// Draws the section into `lines`, and says where each focusable thing went (relative to the
/// first line it adds).
pub(super) fn draw_nifti_section(ns: &NiftiState, in_io: bool, lines: &mut Vec<Line<'_>>) -> NiftiLines {
    let start = lines.len();
    let mut at = Vec::new();
    let focused = |f: NiftiFocus| !in_io && ns.focus == f;
    if let Some(e) = &ns.scan_error {
        lines.push(Line::from(Span::styled(format!("  {e}"), Style::default().fg(Color::Red))));
    }
    if ns.mapping.is_none() {
        if ns.scan_error.is_none() {
            lines.push(muted("  Give the images above: NIfTI files or folders of them, separated by ;".into()));
        }
        return at;
    }
    table_lines(ns, &focused, start, lines, &mut at);
    lines.push(Line::from(""));
    parameter_lines(ns, &focused, start, lines, &mut at);
    lines.push(Line::from(""));
    issue_lines(ns, lines);
    convert_lines(ns, &focused, start, lines, &mut at);
    at
}

/// Each image's row: role, subject, session, run, echo (the focused cell marked, a weak guess
/// with ⚠), its echo time and its name.
fn table_lines(ns: &NiftiState, focused: &impl Fn(NiftiFocus) -> bool, start: usize, lines: &mut Vec<Line<'_>>, at: &mut NiftiLines) {
    let files = ns.files();
    let included = files.iter().filter(|f| f.role != Role::Other).count();
    lines.push(heading(format!("  -- Images ({included} of {} used) --", files.len())));
    let mut head = vec![Span::raw(" ".repeat(TABLE_X))];
    for (_, title, width) in COLUMNS {
        head.push(Span::styled(format!("{title:width$}"), Style::default().fg(Color::DarkGray)));
    }
    head.push(Span::styled(format!("{:9}File", "TE (ms)"), Style::default().fg(Color::DarkGray)));
    lines.push(Line::from(head));
    for (i, f) in files.iter().enumerate() {
        let row_focused = focused(NiftiFocus::File(i));
        let out = f.role == Role::Other;
        let base = if out { Style::default().fg(Color::DarkGray) } else { Style::default().fg(Color::White) };
        let mut spans = vec![Span::styled(if row_focused { "  > " } else { "    " }, Style::default().fg(Color::Yellow))];
        let mut x = TABLE_X;
        let mut edit_x = x;
        for (col, _, width) in COLUMNS {
            let editing_here = row_focused && ns.editing && ns.col == col;
            let mut text = if editing_here { ns.cell_text.clone() } else { NiftiState::cell(f, col) };
            if text.is_empty() {
                text = "–".into();
            }
            if !editing_here && NiftiState::weak(f, col) && !out {
                text.push_str(" ⚠");
            }
            let style = if row_focused && ns.col == col {
                edit_x = x;
                Style::default().fg(Color::Black).bg(Color::Yellow)
            } else if col == NiftiCol::Role && !out {
                Style::default().fg(if f.role == Role::Phase { Color::Cyan } else { Color::Green })
            } else {
                base
            };
            spans.push(Span::styled(format!("{text:width$}").chars().take(width - 1).collect::<String>(), style));
            spans.push(Span::raw(" "));
            x += width;
        }
        let te = f.echo_time_ms.map_or("?".into(), qsmxt_io::nifti::mapping::fmt_ms);
        let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let name = match f.volume {
            Some(v) => format!("{name} [{}]", v + 1),
            None => name,
        };
        spans.push(Span::styled(format!("{te:9}{name}"), base));
        at.push((NiftiFocus::File(i), lines.len() - start, edit_x));
        lines.push(Line::from(spans));
    }
}

/// Echo times per scan (one row for all when they are the same), field strength, B0 direction.
fn parameter_lines(ns: &NiftiState, focused: &impl Fn(NiftiFocus) -> bool, start: usize, lines: &mut Vec<Line<'_>>, at: &mut NiftiLines) {
    let label_style = |f: NiftiFocus| if focused(f) {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::White)
    };
    let value = |f: NiftiFocus, text: &str, missing: &str| -> Span<'static> {
        if ns.editing && focused(f) {
            Span::styled(ns.cell_text.clone(), Style::default().fg(Color::Cyan))
        } else if text.trim().is_empty() {
            Span::styled(missing.to_string(), Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC))
        } else {
            Span::styled(text.to_string(), Style::default().fg(Color::Cyan))
        }
    };
    lines.push(heading("  -- Echo times (ms), field strength, B0 --".into()));
    for (k, row) in ns.echo_rows.iter().enumerate() {
        let f = NiftiFocus::EchoTimes(k);
        let label: String = row.label.chars().take(NIFTI_VALUE_X - 3).collect();
        let text = ns.echo_texts.get(k).map(String::as_str).unwrap_or("");
        at.push((f, lines.len() - start, NIFTI_VALUE_X));
        lines.push(Line::from(vec![Span::styled(format!("  {label:22}"), label_style(f)), value(f, text, "(required)")]));
    }
    let f = NiftiFocus::FieldStrength;
    at.push((f, lines.len() - start, NIFTI_VALUE_X));
    lines.push(Line::from(vec![
        Span::styled(format!("  {:22}", "Field strength (T):"), label_style(f)),
        value(f, &ns.field_strength, "(required)"),
        Span::styled("   p: 1.5 / 3 / 7", Style::default().fg(Color::DarkGray)),
    ]));
    let f = NiftiFocus::B0Mode;
    let (orientation, given) = if ns.b0_from_orientation { ("(•)", "( )") } else { ("( )", "(•)") };
    at.push((f, lines.len() - start, NIFTI_VALUE_X));
    lines.push(Line::from(vec![
        Span::styled(format!("  {:22}", "B0 direction:"), label_style(f)),
        Span::styled(format!("{orientation} from each image's orientation   {given} given"), Style::default().fg(Color::Cyan)),
    ]));
    if !ns.b0_from_orientation {
        let f = NiftiFocus::B0Direction;
        at.push((f, lines.len() - start, NIFTI_VALUE_X));
        lines.push(Line::from(vec![Span::styled(format!("  {:22}", "  x, y, z:"), label_style(f)), value(f, &ns.b0_direction, "(three numbers)")]));
    }
}

/// What stops the conversion (red), and the guesses to check (yellow).
fn issue_lines(ns: &NiftiState, lines: &mut Vec<Line<'_>>) {
    for issue in &ns.issues {
        lines.push(Line::from(Span::styled(format!("  ✗ {}", issue.message), Style::default().fg(Color::Red))));
    }
    for issue in &ns.ambiguous {
        lines.push(Line::from(Span::styled(format!("  ⚠ {}", issue.message), Style::default().fg(Color::Yellow))));
    }
    if !ns.issues.is_empty() || !ns.ambiguous.is_empty() {
        lines.push(Line::from(""));
    }
}

/// What will be written, the Convert button and its log.
fn convert_lines(ns: &NiftiState, focused: &impl Fn(NiftiFocus) -> bool, start: usize, lines: &mut Vec<Line<'_>>, at: &mut NiftiLines) {
    if let Some(summary) = ns.summary() {
        lines.push(muted(format!("  {summary}")));
    }
    let f = NiftiFocus::ConvertButton;
    let style = if focused(f) {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        match ns.convert_status {
            crate::app::ConvertStatus::Done => Style::default().fg(Color::Green),
            crate::app::ConvertStatus::Error => Style::default().fg(Color::Red),
            _ if !ns.issues.is_empty() => Style::default().fg(Color::DarkGray),
            _ => Style::default().fg(Color::White),
        }
    };
    let label = match ns.convert_status {
        crate::app::ConvertStatus::Done => "  [ Done! ]",
        crate::app::ConvertStatus::Error => "  [ Error ]",
        _ if !ns.issues.is_empty() => "  [ Convert to BIDS ]  (fix the problems above first)",
        _ => "  [ Convert to BIDS ]",
    };
    at.push((f, lines.len() - start, 0));
    lines.push(Line::from(Span::styled(label, style)));
    for msg in &ns.convert_log {
        lines.push(muted(format!("  {msg}")));
    }
}
