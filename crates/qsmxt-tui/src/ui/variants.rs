//! The Variants tab ([`crate::variants`]): the name, the axes, the pipelines also run, the options,
//! and the variants they expand to; and the pop-up choosing an axis's values.

use super::*;
use crate::app::{AxisModal, VRow};
use crate::variants::{axis_label, value_name, Listed};

const LABEL_W: usize = 22;

/// The tab: one line per row, the focused one highlighted, scrolled to keep it in view.
pub(super) fn draw_variants_tab(f: &mut Frame, app: &mut App, area: Rect) {
    let block = crate::tabs::panel(app);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let listing = app.variant_listing();
    let rows = app.variant_rows(&listing);
    let st = &app.variants;
    let focus = st.focus.min(rows.len().saturating_sub(1));
    let in_page = !app.tab_focus;
    let muted = Style::default().fg(Color::DarkGray);
    let heading = |t: &str| Line::from(Span::styled(format!(" ─ {t} ─"), crate::tabs::sidebar_heading_style()));
    let mut lines: Vec<Line> = Vec::new();
    let mut focus_line = 0;
    let mut last_section = "";
    for (i, row) in rows.iter().enumerate() {
        let section = match row {
            VRow::Name => "",
            VRow::Axis(_) | VRow::AddAxis => "Axes",
            VRow::Also(_) | VRow::AddAlso => "Also run",
            VRow::SkipInvalid | VRow::MaxVariants => "Options",
            VRow::Variant(_) => "Variants",
        };
        if section != last_section {
            lines.push(Line::from(""));
            if section == "Variants" {
                lines.push(Line::from(vec![
                    Span::styled(format!(" ─ Variants ─ on {}", listing.scan), crate::tabs::sidebar_heading_style()),
                ]));
            } else {
                lines.push(heading(section));
            }
            last_section = section;
        }
        let focused = in_page && i == focus;
        if focused {
            focus_line = lines.len();
        }
        let editing = |row_text: &str| match (&st.editing, focused) {
            (Some((t, _)), true) => format!("{t}▏"),
            _ => row_text.to_string(),
        };
        let line = match *row {
            VRow::Name => {
                let (label, empty) = if st.sweeping() {
                    ("Sweep name", "sweep".to_string())
                } else {
                    let saved = app.open_saved().map(|s| s.name().to_string());
                    ("Run as variant", saved.map_or("none: results go to derivatives/qsmxt".into(), |n| format!("the open pipeline's: {n}")))
                };
                let value = editing(&st.name);
                let shown = if value.is_empty() { Span::styled(format!("({empty})"), muted) } else { Span::raw(value) };
                Line::from(vec![Span::raw(format!("   {label:<LABEL_W$}")), shown])
            }
            VRow::Axis(a) => {
                let axis = &st.axes[a];
                let values: Vec<String> = axis.values.iter().map(|v| value_name(&axis.key, v)).collect();
                Line::from(vec![Span::raw(format!("   {:<LABEL_W$}", axis_label(&axis.key))), Span::raw(values.join(", "))])
            }
            VRow::AddAxis => Line::from(Span::styled("   + Add axis…  (a, or v on a Reconstruction row)", muted)),
            VRow::Also(a) => Line::from(Span::raw(format!("   {}", st.also_run[a]))),
            VRow::AddAlso => Line::from(Span::styled("   + Add pipeline…  (+)", muted)),
            VRow::SkipInvalid => Line::from(Span::raw(format!("   [{}] Skip the variants the data cannot run", if st.skip_invalid { "x" } else { " " }))),
            VRow::MaxVariants => {
                let value = editing(&st.max_variants.map(|m| m.to_string()).unwrap_or_default());
                let shown = if value.is_empty() { Span::styled(format!("({})", qsmxt_engine::sweep::MAX_VARIANTS), muted) } else { Span::raw(value) };
                Line::from(vec![Span::raw(format!("   {:<LABEL_W$}", "Most variants")), shown])
            }
            VRow::Variant(v) => variant_line(&listing.variants[v]),
        };
        lines.push(if focused { line.style(Style::default().add_modifier(Modifier::REVERSED)) } else { line });
    }
    if !listing.problems.is_empty() {
        lines.push(Line::from(""));
        for p in &listing.problems {
            lines.push(Line::from(Span::styled(format!("   ✗ {p}"), Style::default().fg(Color::Red))));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(format!("   {}", summary(app, &listing)), muted)));
    let height = inner.height as usize;
    let scroll = (focus_line + 3).saturating_sub(height);
    f.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), inner);
}

/// A variant's line: a mark, its name, what it changes, its peak and its results; dimmed with the
/// reason when it does not run.
fn variant_line(v: &crate::variants::ListedVariant) -> Line<'static> {
    let (mark, why) = match &v.state {
        Listed::Run if v.status == "done" => ("✓", None),
        Listed::Run if v.advice > 0 => ("⚑", None),
        Listed::Run => (" ", None),
        Listed::Excluded => ("✗", Some("excluded".to_string())),
        Listed::Duplicate(of) => ("=", Some(format!("computes the same as {of}"))),
        Listed::Refused(e) => ("!", Some(format!("cannot run: {e}"))),
    };
    let fit = |t: &str, w: usize| if t.chars().count() <= w { t.to_string() } else { format!("{}…", t.chars().take(w - 1).collect::<String>()) };
    let text = format!(" {mark} {:<38} {:<34} {:>9}  {}", fit(&v.slug, 38), fit(&v.differs, 34), qsmxt_engine::memory::format_bytes(v.peak), why.unwrap_or_else(|| v.status.clone()));
    let style = if v.state == Listed::Run { Style::default() } else { Style::default().fg(Color::DarkGray) };
    Line::from(Span::styled(text, style))
}

/// The line under the list: what F5 runs.
fn summary(app: &App, listing: &crate::variants::Listing) -> String {
    let st = &app.variants;
    if !st.sweeping() {
        return "No axes: F5 runs the Reconstruction settings once. Add an axis (a) or a pipeline (+) to sweep.".into();
    }
    let n = listing.running().count();
    format!("{n} variant(s) to run · est. peak {} · s saves the sweep · F5 runs all", qsmxt_engine::memory::format_bytes(listing.peak()))
}

/// The pop-up choosing an axis's values.
pub(super) fn draw_axis_modal(f: &mut Frame, m: &AxisModal, area: Rect, hits: &crate::mouse::Hits) {
    let popup_w = 60.min(area.width);
    let muted = Style::default().fg(Color::DarkGray);
    let mut lines = vec![Line::from("")];
    if m.choices.is_empty() {
        lines.push(Line::from(Span::styled("Values, comma-separated:", muted)));
        lines.push(Line::from(vec![Span::raw(m.text.clone()), Span::styled("▏", Style::default().fg(Color::Yellow))]));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("Enter keeps them (none removes the axis)   Esc cancels", muted)));
    } else {
        for (i, (name, _, on)) in m.choices.iter().enumerate() {
            let line = Line::from(format!("[{}] {name}", if *on { "x" } else { " " }));
            lines.push(if i == m.at { line.style(Style::default().add_modifier(Modifier::REVERSED)) } else { line });
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("Space ticks   Enter keeps them (none removes the axis)   Esc cancels", muted)));
    }
    let popup = centered_rect(popup_w, lines.len() as u16 + 2, area);
    hits.add(popup, crate::mouse::Hit::Popup);
    f.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan))
        .title(Span::styled(format!(" {} ", m.title), Style::default().add_modifier(Modifier::BOLD)));
    let inner = block.inner(popup);
    f.render_widget(block, popup);
    let text_area = Rect { x: inner.x + 2, width: inner.width.saturating_sub(4), ..inner };
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), text_area);
}

/// The Methods tab's variant selector, while a sweep is set: whose methods and graph show.
pub(super) fn methods_selector(app: &mut App) -> Option<Line<'static>> {
    if !app.variants.sweeping() {
        return None;
    }
    let listing = app.variant_listing();
    let n = listing.running().count();
    let pick = app.variants.methods_pick.min(n + 1);
    let what = match pick {
        0 => "The base (the Reconstruction settings)".to_string(),
        1 => format!("The sweep '{}' ({n} variants)", app.variants.sweep_name()),
        p => listing.running().nth(p - 2).map_or(String::new(), |v| format!("Variant {}", v.slug)),
    };
    Some(Line::from(vec![
        Span::styled(" Showing: ", Style::default().fg(Color::DarkGray)),
        Span::styled(what, Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(format!("  ({} of {})  [ ] choose", pick + 1, n + 2), Style::default().fg(Color::DarkGray)),
    ]))
}
