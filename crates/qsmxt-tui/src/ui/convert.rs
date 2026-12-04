//! A Convert task's tabs ([`crate::convert_task`]): Source, Series (DICOM) or Images (NIfTI), and
//! Subjects & output. The Images tab is the Input tab's NIfTI section; the DICOM subjects and the
//! conversion log are the Input tab's DICOM lines; the Series table is the classification
//! `dicom-convert --dry-run --json` prints.

use super::*;
use super::input::dicom_to_bids::{conversion_lines, subject_lines};
use super::input::nifti_to_bids::{draw_nifti_section, issue_lines};
use crate::app::{DicomFocus, ScanStatus, TAB_IMAGES, TAB_SERIES, TAB_SOURCE, TAB_SUBJECTS};
use crate::convert_task::{Field, OutputRow};

/// Where a field's text starts (after its label).
const VALUE_X: usize = 24;

/// Whether `tab` is one of a Convert task's own.
pub(super) fn is_convert_tab(tab: usize) -> bool {
    matches!(tab, TAB_SOURCE | TAB_SERIES | TAB_IMAGES | TAB_SUBJECTS)
}

/// What a tab drew: its lines, the focused line, and where the cursor of a field being typed in is.
#[derive(Default)]
struct Drawn {
    lines: Vec<Line<'static>>,
    focused: Option<usize>,
    cursor: Option<(usize, usize)>,
}

impl Drawn {
    fn push(&mut self, line: Line<'static>) {
        self.lines.push(line);
    }
    fn blank(&mut self) {
        self.lines.push(Line::from(""));
    }
    fn heading(&mut self, text: &str) {
        self.push(Line::from(Span::styled(format!("  -- {text} --"), Style::default().fg(Color::DarkGray).add_modifier(Modifier::BOLD))));
    }
    fn muted(&mut self, text: String) {
        self.push(Line::from(Span::styled(text, Style::default().fg(Color::DarkGray))));
    }
    /// A labelled field: its value, or the text being typed (with the cursor).
    fn field(&mut self, app: &App, label: &str, field: Field, value: String, placeholder: &str, focused: bool) {
        let c = app.convert.as_ref();
        let typing = c.and_then(|c| c.editing) == Some(field);
        let text = if typing { c.map(|c| c.text.clone()).unwrap_or_default() } else { value };
        if focused {
            self.focused = Some(self.lines.len());
        }
        if typing {
            self.cursor = Some((self.lines.len(), VALUE_X + c.map_or(0, |c| c.cursor)));
        }
        let shown = if text.is_empty() && !typing {
            Span::styled(placeholder.to_string(), Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC))
        } else {
            Span::styled(text, Style::default().fg(if focused { Color::Cyan } else { Color::Gray }))
        };
        self.push(Line::from(vec![Span::styled(format!("  {:22}", format!("{label}:")), label_style(focused)), shown]));
    }
}

fn label_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::White)
    }
}

pub(super) fn draw(f: &mut Frame, app: &mut App, area: Rect) {
    // The DICOM lines shared with the Input tab follow the state's focus: the tab's row.
    if app.active_tab == TAB_SUBJECTS && app.convert.as_ref().is_some_and(|c| c.dicom()) {
        app.dicom_state.focus = match app.output_row() {
            Some(OutputRow::Subject(i)) => DicomFocus::Subject(i),
            Some(OutputRow::KeepUids) => DicomFocus::KeepUids,
            Some(OutputRow::Convert) => DicomFocus::ConvertButton,
            // Nothing of the shared lines is focused.
            _ => DicomFocus::Series(usize::MAX),
        };
    }
    let block = crate::tabs::panel(app);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let help = help_lines(help_text(app), inner.width, Color::DarkGray);
    let help_rows = (help.len() as u16).clamp(2, (inner.height / 2).max(2));
    let [content, divider, help_area] = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(1), Constraint::Length(help_rows)])
        .areas(inner);
    help_divider(f, divider);
    f.render_widget(Paragraph::new(help), help_area);

    let (drawn, slot) = match app.active_tab {
        TAB_SOURCE => (source(app), 0),
        TAB_SERIES => (series(app), 1),
        TAB_IMAGES => (images(app), 1),
        _ => (output(app), 2),
    };
    let Drawn { lines, focused, cursor } = drawn;
    let Some(c) = app.convert.as_mut() else { return };
    render_scrollable(f, content, lines, &mut c.scroll[slot], focused);
    let scroll = c.scroll[slot];
    // The cursor of the field being typed in: a task's own, a DICOM label, a NIfTI cell.
    let cursor = cursor.or_else(|| {
        let ds = &app.dicom_state;
        (ds.label_editing && app.active_tab == TAB_SUBJECTS).then(|| (focused.unwrap_or(0), 2 + 22 + 4 + ds.label_cursor))
    });
    if let Some((line, x)) = cursor {
        if line >= scroll && line < scroll + content.height as usize {
            f.set_cursor_position((content.x + x as u16, content.y + (line - scroll) as u16));
        }
    }
}

/// The help line of what has focus.
fn help_text(app: &App) -> &'static str {
    let dicom = app.convert.as_ref().is_some_and(|c| c.dicom());
    match app.active_tab {
        TAB_SOURCE if dicom => "Enter: change the DICOM folder (searched recursively) · r: scan it again",
        TAB_SOURCE => "Enter: change the NIfTI images, or folders of them, separated by ; · r: ask QSMxT again (your changes are dropped)",
        TAB_SERIES => "Enter: choose the series' role · d: leave it out of the conversion, or bring it back. As qsmxt dicom-convert --dry-run --json classifies it",
        TAB_IMAGES => "←/→: column · Enter: change it, for every marked image when this one is marked · Space: mark · d: leave out · r: ask QSMxT again. ⚠ marks a guess to check",
        _ => match app.output_row() {
            Some(OutputRow::Subject(_)) if dicom => "Enter: the subject label this patient's scans get (letters and digits) · n: number every patient 01, 02, … · s: take off the start all labels share",
            Some(OutputRow::Subject(_)) => "Enter: this subject's label (letters and digits) · n: number them 01, 02, … · f: from folders · x: from file names · s: take off the start they share",
            Some(OutputRow::Output) => "Enter: the BIDS directory to write (created if need be)",
            Some(OutputRow::KeepUids) => "Space/Enter: keep the study's DICOM UIDs and dates in the sidecars, so a DICOM export files its series into the original study. Patient identity is still removed, but the UIDs link the dataset to that study: don't share it outside your site",
            _ => "Enter or F5: convert, then open the dataset in the QSMxT TUI or quit",
        },
    }
}

fn source(app: &App) -> Drawn {
    let mut d = Drawn::default();
    let dicom = app.convert.as_ref().is_some_and(|c| c.dicom());
    if !dicom {
        let ns = &app.nifti_state;
        d.field(app, "NIfTI images", Field::Source, ns.input_dir.clone(), "(files or folders; separate with ;)", true);
        d.blank();
        if let Some(e) = &ns.scan_error {
            d.push(Line::from(Span::styled(format!("  {e}"), Style::default().fg(Color::Red))));
            return d;
        }
        if ns.mapping.is_none() {
            return d;
        }
        d.heading("Found");
        d.push(Line::from(Span::styled(format!("  {}", ns.counts()), Style::default().fg(Color::White))));
        for (k, sub) in ns.subjects().iter().enumerate() {
            let n = ns.files().iter().filter(|f| &f.sub == sub).count();
            d.muted(format!("    sub-{sub}: {n} image{}", if n == 1 { "" } else { "s" }));
            if k >= 19 && ns.subjects().len() > 21 {
                d.muted(format!("    … and {} more", ns.subjects().len() - k - 1));
                break;
            }
        }
        if let Some(summary) = ns.summary() {
            d.blank();
            d.muted(format!("  {summary}"));
        }
        d.blank();
        issue_lines(ns, &mut d.lines);
        return d;
    }
    let ds = &app.dicom_state;
    d.field(app, "DICOM folder", Field::Source, ds.dicom_dir.clone(), "(required)", true);
    d.blank();
    match ds.scan_status {
        ScanStatus::Scanning => {
            d.push(Line::from(Span::styled(format!("  Scanning… ({} files examined)", ds.scan_files_examined()), Style::default().fg(Color::Yellow))));
            return d;
        }
        _ if ds.scan_error.is_some() => {
            d.push(Line::from(Span::styled(format!("  Scan error: {}", ds.scan_error.clone().unwrap_or_default()), Style::default().fg(Color::Red))));
            return d;
        }
        _ => {}
    }
    let Some(session) = &ds.session else {
        d.muted("  No DICOM files found in the folder".into());
        return d;
    };
    let studies: usize = session.subjects.iter().map(|s| s.studies.len()).sum();
    let series = session.unique_series_count();
    let plural = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    d.heading("Found");
    d.push(Line::from(Span::styled(format!("  {} · {} · {}", plural(session.subjects.len(), "patient"), plural(studies, "study").replace("studys", "studies"), plural(series, "series").replace("seriess", "series")),
        Style::default().fg(Color::White))));
    for sub in &session.subjects {
        let n: usize = sub.studies.iter().flat_map(|s| &s.acquisitions).map(|a| a.series.len()).sum();
        let dates: Vec<&str> = sub.studies.iter().map(|s| s.study_date.as_str()).filter(|s| !s.is_empty()).collect();
        let when = if dates.is_empty() { String::new() } else { format!(" ({})", dates.join(", ")) };
        d.muted(format!("    Patient {} → sub-{}: {}{when}", sub.patient_id, sub.label(), plural(n, "series").replace("seriess", "series")));
    }
    let r = &session.report;
    if r.not_dicom > 0 || !r.skipped.is_empty() || !r.notes.is_empty() {
        d.blank();
    }
    for n in &r.notes {
        d.muted(format!("  {n}"));
    }
    for s in &r.skipped {
        d.muted(format!("  Not an image, not converted: {s}"));
    }
    if r.not_dicom > 0 {
        d.muted(format!("  {} file(s) in the folder are not DICOM and are ignored", r.not_dicom));
    }
    if !r.warnings.is_empty() {
        d.blank();
        for w in &r.warnings {
            d.push(Line::from(Span::styled(format!("  ⚠ {w}"), Style::default().fg(Color::Yellow))));
        }
    }
    d
}

/// The table's columns: header and width (the BIDS name takes the rest).
const SERIES_COLUMNS: [(&str, usize); 5] = [("Role", 13), ("Series", 30), ("Echoes", 7), ("TE (ms)", 18), ("Field", 7)];

fn series(app: &App) -> Drawn {
    let mut d = Drawn::default();
    let ds = &app.dicom_state;
    let Some(session) = &ds.session else {
        d.muted(match ds.scan_status {
            ScanStatus::Scanning => format!("  Scanning… ({} files examined)", ds.scan_files_examined()),
            _ => "  Nothing to classify yet: see Source".to_string(),
        });
        return d;
    };
    let table = qsmxt_io::dicom::classification::classify(session);
    let row = app.convert.as_ref().map_or(0, |c| c.series_row);
    let mut head = vec![Span::raw("  ")];
    for (title, width) in SERIES_COLUMNS {
        head.push(Span::styled(format!("{title:width$}"), Style::default().fg(Color::DarkGray)));
    }
    head.push(Span::styled("BIDS name", Style::default().fg(Color::DarkGray)));
    d.push(Line::from(head));
    let mut acquisition: Option<&str> = None;
    for (i, s) in table.series.iter().enumerate() {
        if acquisition != Some(s.acquisition.as_str()) {
            acquisition = Some(&s.acquisition);
            d.push(Line::from(Span::styled(format!("  acq-{}", s.acquisition), Style::default().fg(Color::White).add_modifier(Modifier::BOLD))));
        }
        let focused = i == row;
        if focused {
            d.focused = Some(d.lines.len());
        }
        let tes = s.echo_times_ms.iter().map(|t| format!("{t:.1}")).collect::<Vec<_>>().join(", ");
        let tes = if tes.chars().count() > 17 { format!("{}…", tes.chars().take(16).collect::<String>()) } else { tes };
        let mut name = s.description.clone();
        if s.subjects > 1 {
            name.push_str(&format!(" ×{}", s.subjects));
        }
        if let Some(n) = s.uncombined_coils {
            name.push_str(&format!(" [{n} coils]"));
        }
        let name = if name.chars().count() > 29 { format!("{}…", name.chars().take(28).collect::<String>()) } else { name };
        let role = if s.skipped() { "ignore".to_string() } else { s.kind.clone() };
        let role_style = match s.kind.as_str() {
            _ if s.skipped() => Style::default().fg(Color::DarkGray),
            "Phase" | "Real" | "Imaginary" => Style::default().fg(Color::Cyan),
            "Magnitude" => Style::default().fg(Color::Green),
            _ => Style::default().fg(Color::Magenta),
        };
        let text = if focused { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { Style::default().fg(Color::Gray) };
        d.push(Line::from(vec![
            Span::styled(if focused { "▸ " } else { "  " }, text),
            Span::styled(format!("{:13}", role), if focused { role_style.add_modifier(Modifier::BOLD | Modifier::REVERSED) } else { role_style }),
            Span::styled(format!("{name:30}"), text),
            Span::styled(format!("{:<7}", s.echoes), text),
            Span::styled(format!("{tes:18}"), text),
            Span::styled(format!("{:7}", s.field_strength_t.map_or("?".to_string(), |b| format!("{b} T"))), text),
            Span::styled(if s.skipped() { "(not converted)".to_string() } else { s.bids_name.clone().unwrap_or_default() },
                Style::default().fg(Color::DarkGray)),
        ]));
        // The focused series in full: its BIDS name, subjects and images.
        if focused && !s.skipped() {
            let mut what = format!("      → {}", s.bids_name.clone().unwrap_or_default());
            what.push_str(&format!("  ({} image{}{})", s.images, if s.images == 1 { "" } else { "s" },
                if s.subjects > 1 { format!(", {} subjects", s.subjects) } else { String::new() }));
            d.push(Line::from(Span::styled(what, Style::default().fg(Color::Cyan))));
        }
        if let Some(note) = &s.note {
            d.push(Line::from(Span::styled(format!("      ⚠ {note}"), Style::default().fg(if focused { Color::Yellow } else { Color::DarkGray }))));
        }
    }
    if !table.warnings.is_empty() {
        d.blank();
        for w in &table.warnings {
            d.push(Line::from(Span::styled(format!("  ⚠ {w}"), Style::default().fg(Color::Yellow))));
        }
    }
    d
}

fn images(app: &App) -> Drawn {
    let mut d = Drawn::default();
    let ns = &app.nifti_state;
    let at = draw_nifti_section(ns, false, &mut d.lines);
    d.focused = at.iter().find(|(f, _, _)| *f == ns.focus).map(|(_, l, _)| *l);
    if ns.editing {
        d.cursor = at.iter().find(|(f, _, _)| *f == ns.focus).map(|&(_, l, x)| (l, x + ns.cursor));
    }
    d
}

fn output(app: &App) -> Drawn {
    let mut d = Drawn::default();
    let dicom = app.convert.as_ref().is_some_and(|c| c.dicom());
    let row = app.output_row();
    if dicom {
        let ds = &app.dicom_state;
        let Some(session) = &ds.session else {
            d.muted("  Nothing to convert yet: see Source".into());
            return d;
        };
        let at = subject_lines(ds, session, false, &mut d.lines);
        if let Some(OutputRow::Subject(i)) = row {
            d.focused = at.get(i).copied();
        }
        d.blank();
        let output = ds.output_dir.clone();
        d.field(app, "Output BIDS dir", Field::Output, output, &format!("{} (default)", ds.target().display()), row == Some(OutputRow::Output));
        let (keep, convert) = conversion_lines(ds, false, &mut d.lines);
        match row {
            Some(OutputRow::KeepUids) => d.focused = Some(keep),
            Some(OutputRow::Convert) => d.focused = Some(convert),
            _ => {}
        }
        return d;
    }
    let ns = &app.nifti_state;
    d.heading("Subjects");
    for (k, sub) in ns.subjects().iter().enumerate() {
        let focused = row == Some(OutputRow::Subject(k));
        let n = ns.files().iter().filter(|f| &f.sub == sub && f.role != qsmxt_io::nifti::mapping::Role::Other).count();
        let field = Field::NiftiSubject(k);
        let c = app.convert.as_ref();
        let typing = c.and_then(|c| c.editing) == Some(field);
        if focused {
            d.focused = Some(d.lines.len());
        }
        if typing {
            d.cursor = Some((d.lines.len(), VALUE_X + 4 + c.map_or(0, |c| c.cursor)));
        }
        let label = if typing { c.map(|c| c.text.clone()).unwrap_or_default() } else { sub.clone() };
        d.push(Line::from(vec![
            Span::styled(format!("  {:22}", format!("{n} image{}", if n == 1 { "" } else { "s" })), label_style(focused)),
            Span::styled("sub-", Style::default().fg(Color::DarkGray)),
            Span::styled(label, Style::default().fg(Color::Cyan)),
        ]));
    }
    d.blank();
    d.field(app, "Output BIDS dir", Field::Output, ns.output_dir.clone(), &format!("{} (default)", ns.target().display()), row == Some(OutputRow::Output));
    d.blank();
    issue_lines(ns, &mut d.lines);
    if let Some(summary) = ns.summary() {
        d.muted(format!("  {summary}"));
    }
    let focused = row == Some(OutputRow::Convert);
    if focused {
        d.focused = Some(d.lines.len());
    }
    let (label, style) = match ns.convert_status {
        crate::app::ConvertStatus::Done => ("  [ Done! ]", Style::default().fg(Color::Green)),
        crate::app::ConvertStatus::Error => ("  [ Convert to BIDS ]  Error (see below)", Style::default().fg(Color::Red)),
        _ if !ns.issues.is_empty() => ("  [ Convert to BIDS ]  (fix the problems above first)", Style::default().fg(Color::DarkGray)),
        _ => ("  [ Convert to BIDS ]", Style::default().fg(Color::White)),
    };
    d.push(Line::from(Span::styled(label, if focused { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { style })));
    for msg in &ns.convert_log {
        d.muted(format!("  {msg}"));
    }
    d
}
