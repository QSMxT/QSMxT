//! The update window ([`crate::app::UpdateModal`]): the source strip (releases, or main for
//! testers), the release list beside the selected release's notes, and the confirmation,
//! progress and result of an install.

use super::*;
use crate::app::{confirm_lines, UpdateCheck, UpdateModal, UpdateRow, UpdateSource, UpdateStep};
use qsmxt_io::release::versions::{container_versions_message, is_running, Availability, CHECKSUMS_ASSET};
use ratatui::widgets::Gauge;

const LIST_WIDTH: u16 = 34;

pub(super) fn draw_update_window(f: &mut Frame, update: &UpdateCheck, area: Rect, hits: &crate::mouse::Hits) {
    let Some(modal) = update.modal.as_ref() else { return };
    let width = area.width.saturating_sub(4).clamp(20, 100);
    let height = area.height.saturating_sub(2).clamp(6, 28);
    let popup = centered_rect(width, height, area);
    hits.add(popup, crate::mouse::Hit::Popup);
    f.render_widget(Clear, popup);

    let (title, color) = match &modal.newer {
        Some(tag) => (format!(" Update available: {tag} "), Color::Green),
        None => (" Update QSMxT ".to_string(), Color::Cyan),
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(color))
        .title(Span::styled(title, Style::default().add_modifier(Modifier::BOLD)));
    let inner = block.inner(popup);
    f.render_widget(block, popup);
    let inner = Rect { x: inner.x + 1, width: inner.width.saturating_sub(2), ..inner };
    let [strip, _, body, hint] = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1), Constraint::Min(1), Constraint::Length(1)])
        .areas(inner);

    f.render_widget(Paragraph::new(source_strip(modal)), strip);
    let text_w = body.width.max(10) as usize;
    let hint_text = match &modal.step {
        UpdateStep::Browse => browse(f, update, modal, body),
        UpdateStep::Details => {
            f.render_widget(Paragraph::new(details(update, modal, text_w)), body);
            "Esc back"
        }
        UpdateStep::Confirm { tag, verified, button } => {
            let mut lines = Vec::new();
            for l in confirm_lines(tag, *verified, qsmxt_io::release::current_version()) {
                lines.extend(tip_lines(&l, text_w));
                lines.push(Line::from(""));
            }
            let install = if *verified { "Install" } else { "Install unchecked" };
            lines.push(buttons([install, "Cancel"], *button));
            f.render_widget(Paragraph::new(lines), body);
            "\u{2190}\u{2192} choose   Enter select   Esc back"
        }
        UpdateStep::ConfirmMain { button } => {
            let mut lines = tip_lines(
                "Build the latest commit of main from source and install it in place of this qsmxt? \
                 QSMxT closes while it builds, which takes several minutes.",
                text_w,
            );
            lines.push(Line::from(""));
            lines.push(buttons(["Build", "Cancel"], *button));
            f.render_widget(Paragraph::new(lines), body);
            "\u{2190}\u{2192} choose   Enter select   Esc back"
        }
        UpdateStep::Installing { tag, done, total, notes } => {
            installing(f, tag, *done, *total, notes, body, text_w);
            ""
        }
        UpdateStep::Done { tag } => {
            f.render_widget(Paragraph::new(tip_lines(&format!("Installed {tag}. Restart qsmxt to use it."), text_w)), body);
            "q quit   Esc close"
        }
        UpdateStep::Problem(message) => {
            f.render_widget(Paragraph::new(tip_lines(message, text_w)), body);
            "Esc back"
        }
    };
    f.render_widget(Paragraph::new(Span::styled(hint_text, Style::default().fg(Color::DarkGray))), hint);
}

fn source_strip(modal: &UpdateModal) -> Line<'static> {
    let pill = |label: &'static str, on: bool| {
        let style = if on {
            Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        Span::styled(format!(" {label} "), style)
    };
    Line::from(vec![
        pill("Releases", modal.source == UpdateSource::Releases),
        Span::raw("  "),
        pill("Main (for testers)", modal.source == UpdateSource::Main),
    ])
}

fn buttons<const N: usize>(labels: [&str; N], selected: usize) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, label) in labels.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("   "));
        }
        let style = if i == selected {
            Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        spans.push(Span::styled(format!(" {label} "), style));
    }
    Line::from(spans)
}

/// The release list and the selected release's notes, or main's description; returns the hint.
fn browse(f: &mut Frame, update: &UpdateCheck, modal: &UpdateModal, body: Rect) -> &'static str {
    let text_w = body.width.max(10) as usize;
    if modal.source == UpdateSource::Main {
        let mut lines = tip_lines(
            "Build the latest commit of main from source. Main can hold changes that are not yet \
             released or documented. Needs Rust (https://rustup.rs).",
            text_w,
        );
        lines.push(Line::from(""));
        lines.extend(tip_lines("`qsmxt update` returns to the latest release.", text_w));
        f.render_widget(Paragraph::new(lines), body);
        return "Enter build   \u{2190}\u{2192} source   Esc close";
    }
    match &update.releases {
        None => {
            f.render_widget(Paragraph::new("Fetching the releases\u{2026}"), body);
            return "\u{2190}\u{2192} source   Esc close";
        }
        Some(Err(e)) => {
            let mut lines = tip_lines("Could not fetch the releases.", text_w);
            lines.push(Line::from(""));
            lines.extend(tip_lines(e, text_w).into_iter().map(|l| l.style(Style::default().fg(Color::DarkGray))));
            f.render_widget(Paragraph::new(lines), body);
            return "r try again   \u{2190}\u{2192} source   Esc close";
        }
        Some(Ok(_)) => {}
    }

    let [list_area, _, notes_area] = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(LIST_WIDTH.min(body.width / 2)), Constraint::Length(2), Constraint::Min(1)])
        .areas(body);
    let rows = update.rows();
    let current = qsmxt_io::release::current_version();
    let latest = update.latest();

    // Keep the cursor in view.
    let height = list_area.height as usize;
    let mut offset = modal.offset.get();
    if modal.cursor < offset {
        offset = modal.cursor;
    } else if height > 0 && modal.cursor >= offset + height {
        offset = modal.cursor + 1 - height;
    }
    modal.offset.set(offset);

    let lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(offset)
        .take(height)
        .map(|(i, row)| {
            let (label, note, mut style) = match row {
                UpdateRow::Older => ("8.x and earlier".to_string(), String::new(), Style::default().fg(Color::DarkGray)),
                UpdateRow::Release(r) => {
                    let mut notes = Vec::new();
                    let mut style = Style::default();
                    if Some(r.tag.as_str()) == latest {
                        notes.push("latest".to_string());
                        style = style.fg(Color::Green).add_modifier(Modifier::BOLD);
                    }
                    if is_running(&r.tag, current) {
                        notes.push("installed".to_string());
                    }
                    if r.prerelease {
                        notes.push("pre-release".to_string());
                    }
                    match update.availability(r) {
                        Availability::Verified => {}
                        Availability::Unverified => notes.push("unchecked".to_string()),
                        Availability::NotForThisPlatform => {
                            notes.push("not for this platform".to_string());
                            style = style.fg(Color::DarkGray);
                        }
                    }
                    (r.tag.clone(), notes.join(", "), style)
                }
            };
            if i == modal.cursor {
                style = style.add_modifier(Modifier::REVERSED);
            }
            let text = format!("{label:<10} {note}");
            let w = list_area.width as usize;
            let text: String = format!("{text:<w$}").chars().take(w).collect();
            Line::from(Span::styled(text, style))
        })
        .collect();
    f.render_widget(Paragraph::new(lines), list_area);

    // The selected release's notes.
    let notes = match rows.get(modal.cursor) {
        Some(UpdateRow::Release(r)) if r.notes.trim().is_empty() => "No release notes.".to_string(),
        Some(UpdateRow::Release(r)) => plain_notes(&r.notes),
        Some(UpdateRow::Older) => container_versions_message(),
        None => String::new(),
    };
    let mut lines = Vec::new();
    for para in notes.lines() {
        if para.trim().is_empty() {
            lines.push(Line::from(""));
        } else {
            lines.extend(tip_lines(para, notes_area.width.max(10) as usize));
        }
    }
    let max_scroll = lines.len().saturating_sub(notes_area.height as usize) as u16;
    f.render_widget(Paragraph::new(lines).scroll((modal.notes_scroll.min(max_scroll), 0)), notes_area);
    "\u{2191}\u{2193} choose   PgUp/PgDn notes   Enter install   ! details   \u{2190}\u{2192} source   Esc close"
}

/// Release notes as plain text: Markdown headings, emphasis and list markers dropped.
pub(super) fn plain_notes(markdown: &str) -> String {
    markdown
        .lines()
        .map(|l| {
            let l = l.trim_end_matches('\r').trim_start_matches('#').trim_start();
            let l = match l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
                Some(item) => format!("\u{2022} {item}"),
                None => l.to_string(),
            };
            l.replace("**", "").replace("__", "")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The selected release in detail (`!`).
fn details(update: &UpdateCheck, modal: &UpdateModal, text_w: usize) -> Vec<Line<'static>> {
    let rows = update.rows();
    let Some(UpdateRow::Release(r)) = rows.get(modal.cursor) else {
        return tip_lines(&container_versions_message(), text_w);
    };
    let target = update.target();
    let mut out = vec![Line::from(Span::styled(r.tag.clone(), Style::default().add_modifier(Modifier::BOLD))), Line::from("")];
    let says = match update.availability(r) {
        Availability::Verified => format!("Has an archive for {target}, checked against its {CHECKSUMS_ASSET} when downloaded."),
        Availability::Unverified => format!(
            "Has an archive for {target}, but no {CHECKSUMS_ASSET} file, so the download cannot be checked."
        ),
        Availability::NotForThisPlatform => format!("Has no archive for {target}."),
    };
    out.extend(tip_lines(&says, text_w));
    if r.prerelease {
        out.extend(tip_lines("A pre-release: for testing before the release.", text_w));
    }
    out.push(Line::from(""));
    out.push(Line::from(Span::styled(
        format!("https://github.com/{}/releases/tag/{}", qsmxt_io::release::REPO, r.tag),
        Style::default().fg(Color::Cyan),
    )));
    out
}

fn installing(f: &mut Frame, tag: &str, done: u64, total: u64, notes: &[String], body: Rect, text_w: usize) {
    let [head, bar, _, rest] = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1), Constraint::Length(1), Constraint::Min(0)])
        .areas(body);
    f.render_widget(Paragraph::new(format!("Installing qsmxt {tag}\u{2026}")), head);
    let mb = |b: u64| b as f64 / 1_048_576.0;
    let (ratio, label) = if total > 0 {
        ((done as f64 / total as f64).min(1.0), format!("{:.1} / {:.1} MB", mb(done), mb(total)))
    } else {
        (0.0, format!("{:.1} MB", mb(done)))
    };
    f.render_widget(Gauge::default().gauge_style(Style::default().fg(Color::Green)).ratio(ratio).label(label), bar);
    let lines: Vec<Line> = notes.iter().flat_map(|n| tip_lines(n, text_w)).collect();
    f.render_widget(Paragraph::new(lines), rest);
}
