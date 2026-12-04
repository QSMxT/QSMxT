//! The NIfTI to BIDS section: where QSMxT would put each image (under its subject, marked,
//! filtered), the acquisitions' echo times, field strength and B0 direction, what is still in the
//! way, and the Convert button.

use super::*;
use crate::app::{NiftiCol, NiftiFocus, NiftiRow, NiftiState};
use qsmxt_io::nifti::batch;
use qsmxt_io::nifti::mapping::Role;

/// The table's columns: header and width.
const COLUMNS: [(NiftiCol, &str, usize); 5] =
    [(NiftiCol::Role, "Role", 11), (NiftiCol::Sub, "Subject", 10), (NiftiCol::Ses, "Session", 9), (NiftiCol::Run, "Run", 5), (NiftiCol::Echo, "Echo", 6)];
/// Where a parameter's value starts (after its label).
pub(super) const NIFTI_VALUE_X: usize = 24;
/// Where the table's first column starts (after the focus and mark columns).
const TABLE_X: usize = 6;

/// Where each focusable thing of the section is: its line (from the section's first), and the
/// column its text starts at when it is edited.
pub(in crate::ui) type NiftiLines = Vec<(NiftiFocus, usize, usize)>;

fn heading(text: String) -> Line<'static> {
    Line::from(Span::styled(text, Style::default().fg(Color::DarkGray).add_modifier(Modifier::BOLD)))
}

fn muted(text: String) -> Line<'static> {
    Line::from(Span::styled(text, Style::default().fg(Color::DarkGray)))
}

fn label_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::White)
    }
}

/// Draws the section into `lines`, and says where each focusable thing went (relative to the
/// first line it adds).
pub(in crate::ui) fn draw_nifti_section(ns: &NiftiState, in_io: bool, lines: &mut Vec<Line<'_>>) -> NiftiLines {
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

/// The counts and filter line, the table's header, and its rows: subjects (▸ collapsed, ▾ open)
/// and images (● marked, the focused cell highlighted, a weak guess with ⚠).
fn table_lines(ns: &NiftiState, focused: &impl Fn(NiftiFocus) -> bool, start: usize, lines: &mut Vec<Line<'_>>, at: &mut NiftiLines) {
    let filtering = ns.editing && focused(NiftiFocus::Filter);
    let filter = if filtering { ns.cell_text.clone() } else { ns.filter.clone() };
    let lead = format!("  -- Images: {} --  filter: ", ns.counts());
    at.push((NiftiFocus::Filter, lines.len() - start, lead.chars().count()));
    lines.push(Line::from(vec![
        Span::styled(lead, label_style(focused(NiftiFocus::Filter)).add_modifier(Modifier::BOLD)),
        Span::styled(if filter.is_empty() && !filtering { "(none: / to filter)".to_string() } else { filter }, Style::default().fg(Color::Cyan)),
    ]));
    lines.push(muted("    Space mark · a all · m subject · d leave out · n renumber · f from folders · x from file names · s strip common start".into()));
    let mut head = vec![Span::raw(" ".repeat(TABLE_X))];
    for (_, title, width) in COLUMNS {
        head.push(Span::styled(format!("{title:width$}"), Style::default().fg(Color::DarkGray)));
    }
    head.push(Span::styled(format!("{:9}File", "TE (ms)"), Style::default().fg(Color::DarkGray)));
    lines.push(Line::from(head));
    let subjects = ns.subjects();
    for row in ns.rows() {
        match row {
            NiftiRow::Subject(k) => {
                let sub = &subjects[k];
                let images = ns.images_of(k);
                let marked = images.iter().filter(|i| ns.marked.contains(i)).count();
                let open = if ns.collapsed.contains(sub) { "▸" } else { "▾" };
                let used = images.iter().filter(|&&i| ns.files()[i].role != Role::Other).count();
                let mut text = format!("  {open} sub-{sub}  ({used} of {} images", images.len());
                if marked > 0 {
                    text.push_str(&format!(", {marked} marked"));
                }
                text.push(')');
                at.push((NiftiFocus::Subject(k), lines.len() - start, 0));
                lines.push(Line::from(Span::styled(text, label_style(focused(NiftiFocus::Subject(k))))));
            }
            NiftiRow::File(i) => at.push((NiftiFocus::File(i), lines.len() - start, file_line(ns, i, focused(NiftiFocus::File(i)), lines))),
        }
    }
}

/// One image's row; the column its edited cell starts at.
fn file_line(ns: &NiftiState, i: usize, row_focused: bool, lines: &mut Vec<Line<'_>>) -> usize {
    let f = &ns.files()[i];
    let out = f.role == Role::Other;
    let base = if out { Style::default().fg(Color::DarkGray) } else { Style::default().fg(Color::White) };
    let mut spans = vec![
        Span::styled(if row_focused { "  > " } else { "    " }, Style::default().fg(Color::Yellow)),
        Span::styled(if ns.marked.contains(&i) { "● " } else { "  " }, Style::default().fg(Color::Magenta)),
    ];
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
    let folder = f.path.parent().and_then(|p| p.file_name()).map(|n| format!("{}/", n.to_string_lossy())).unwrap_or_default();
    let name = match f.volume {
        Some(v) => format!("{folder}{name} [{}]", v + 1),
        None => format!("{folder}{name}"),
    };
    spans.push(Span::styled(format!("{te:9}{name}"), base));
    lines.push(Line::from(spans));
    edit_x
}

/// Echo times per acquisition group (and for all groups), field strength and B0 direction, each
/// with how many subjects share it, split where they differ.
fn parameter_lines(ns: &NiftiState, focused: &impl Fn(NiftiFocus) -> bool, start: usize, lines: &mut Vec<Line<'_>>, at: &mut NiftiLines) {
    let value = |f: NiftiFocus, text: &str, missing: &str| -> Span<'static> {
        if ns.editing && focused(f) {
            Span::styled(ns.cell_text.clone(), Style::default().fg(Color::Cyan))
        } else if text.trim().is_empty() {
            Span::styled(missing.to_string(), Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC))
        } else {
            Span::styled(text.to_string(), Style::default().fg(Color::Cyan))
        }
    };
    let note = |text: String| Span::styled(text, Style::default().fg(Color::DarkGray));
    lines.push(heading("  -- Echo times (ms), by acquisition --".into()));
    for (k, g) in ns.echo_groups.iter().enumerate() {
        let f = NiftiFocus::EchoTimes(k);
        lines.push(Line::from(Span::styled(format!("  {} · {} subject{}", g.label, g.subjects, if g.subjects == 1 { "" } else { "s" }), label_style(focused(f)))));
        at.push((f, lines.len() - start, NIFTI_VALUE_X));
        let text = ns.echo_texts.get(k).map(String::as_str).unwrap_or("");
        let from = g.from.as_ref().map(|s| format!("   from {s}")).unwrap_or_default();
        let why = g.why.as_ref().map(|w| format!("   ({w})")).unwrap_or_default();
        lines.push(Line::from(vec![Span::styled(format!("  {:22}", "    echo times:"), label_style(focused(f))), value(f, text, "(required)"), note(from), note(why)]));
    }
    if ns.echo_groups.len() > 1 {
        let f = NiftiFocus::EchoTimes(ns.echo_groups.len());
        at.push((f, lines.len() - start, NIFTI_VALUE_X));
        lines.push(Line::from(vec![Span::styled(format!("  {:22}", "Apply to all groups:"), label_style(focused(f))), value(f, "", "(the same echo times for every group)")]));
    }
    lines.push(Line::from(""));
    let m = ns.mapping.as_ref();
    let f = NiftiFocus::FieldStrength;
    let fields = m.map(batch::field_strengths).unwrap_or_default();
    let shared = match fields.as_slice() {
        [one] => format!("   {} subject{}{}", one.subjects, if one.subjects == 1 { "" } else { "s" }, one.from.as_ref().map(|s| format!(", from {s}")).unwrap_or_default()),
        _ => String::new(),
    };
    at.push((f, lines.len() - start, NIFTI_VALUE_X));
    lines.push(Line::from(vec![
        Span::styled(format!("  {:22}", "Field strength (T):"), label_style(focused(f))),
        value(f, &ns.field_strength, if fields.len() > 1 { "(differs: below; type one for all)" } else { "(required)" }),
        note(shared), note("   p: 1.5 / 3 / 7".into()),
    ]));
    if fields.len() > 1 {
        for s in &fields {
            lines.push(muted(format!("      {} · {} subject{}", s.value.map_or("?".into(), |v| format!("{} T", batch::fmt(v))), s.subjects, if s.subjects == 1 { "" } else { "s" })));
        }
    }
    b0_lines(ns, focused, start, lines, at);
}

/// B0: from each image's orientation, or given (shared by N subjects, or how it differs).
fn b0_lines(ns: &NiftiState, focused: &impl Fn(NiftiFocus) -> bool, start: usize, lines: &mut Vec<Line<'_>>, at: &mut NiftiLines) {
    let dirs = ns.mapping.as_ref().map(batch::b0_directions).unwrap_or_default();
    let f = NiftiFocus::B0Mode;
    let (orientation, given) = if ns.b0_from_orientation { ("(•)", "( )") } else { ("( )", "(•)") };
    let from = match dirs.as_slice() {
        [one] if one.value.is_some() => one.from.as_ref().map(|s| format!("   from {s}")).unwrap_or_default(),
        [_] => String::new(),
        _ => "   (differs between subjects)".into(),
    };
    at.push((f, lines.len() - start, NIFTI_VALUE_X));
    lines.push(Line::from(vec![
        Span::styled(format!("  {:22}", "B0 direction:"), label_style(focused(f))),
        Span::styled(format!("{orientation} from each image's orientation   {given} given"), Style::default().fg(Color::Cyan)),
        Span::styled(from, Style::default().fg(Color::DarkGray)),
    ]));
    if !ns.b0_from_orientation {
        let f = NiftiFocus::B0Direction;
        at.push((f, lines.len() - start, NIFTI_VALUE_X));
        let text = if ns.editing && focused(f) { ns.cell_text.clone() } else { ns.b0_direction.clone() };
        lines.push(Line::from(vec![Span::styled(format!("  {:22}", "  x, y, z:"), label_style(focused(f))), Span::styled(text, Style::default().fg(Color::Cyan))]));
    }
    if dirs.len() > 1 {
        for s in &dirs {
            let v = s.value.map_or("from orientation".to_string(), crate::app::b0_text);
            lines.push(muted(format!("      {v} · {} subject{}", s.subjects, if s.subjects == 1 { "" } else { "s" })));
        }
    }
}

/// What stops the conversion (red), and the guesses to check (yellow), each said once with how
/// many scans it is about.
pub(in crate::ui) fn issue_lines(ns: &NiftiState, lines: &mut Vec<Line<'_>>) {
    for text in batch::grouped_issues(&ns.issues) {
        lines.push(Line::from(Span::styled(format!("  ✗ {text}"), Style::default().fg(Color::Red))));
    }
    for text in batch::grouped_issues(&ns.ambiguous) {
        lines.push(Line::from(Span::styled(format!("  ⚠ {text}"), Style::default().fg(Color::Yellow))));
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
