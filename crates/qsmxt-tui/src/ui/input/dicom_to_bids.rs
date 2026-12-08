//! The DICOM to BIDS section: the Series table, subjects and conversion. The Convert task
//! (`ui/convert.rs`) draws the same table and subject lines on its own tabs.

use super::*;

/// Where the DICOM section drew its series (each row's line), subjects (each patient's line), the
/// keep-UIDs toggle and the Convert button.
pub(super) struct DicomLines {
    pub series: Vec<usize>,
    pub subjects: Vec<usize>,
    pub keep: usize,
    pub convert: usize,
}

/// Render the DICOM series classification section (used within the unified input tab).
/// Returns where its focusable lines are, when they are drawn.
pub(super) fn draw_dicom_series_section(
    ds: &crate::app::DicomConvertState,
    lines: &mut Vec<Line<'_>>,
    in_io: bool,
) -> Option<DicomLines> {
    if ds.dicom_dir.trim().is_empty() {
        lines.push(Line::from(Span::styled(
            "  Set DICOM directory above first",
            Style::default().fg(Color::DarkGray),
        )));
        return None;
    }

    if ds.scan_status == crate::app::ScanStatus::Scanning {
        let n = ds.scan_files_examined();
        lines.push(Line::from(Span::styled(
            format!("  Scanning DICOM directory... ({} files examined)", n),
            Style::default().fg(Color::Yellow),
        )));
        return None;
    }

    if let Some(ref err) = ds.scan_error {
        lines.push(Line::from(Span::styled(
            format!("  Scan error: {}", err),
            Style::default().fg(Color::Red),
        )));
        return None;
    }

    let Some(ref session) = ds.session else {
        lines.push(Line::from(Span::styled(
            "  No DICOM files found in directory",
            Style::default().fg(Color::DarkGray),
        )));
        return None;
    };

    lines.push(Line::from(Span::styled(
        "  -- Series --",
        Style::default().fg(Color::DarkGray).add_modifier(Modifier::BOLD),
    )));
    let focused = match ds.focus {
        crate::app::DicomFocus::Series(i) if !in_io => Some(i),
        _ => None,
    };
    let series = series_table(session, focused, lines);

    // What the scan found besides the series: problems, and what it left out.
    let report = &session.report;
    if !report.warnings.is_empty() {
        lines.push(Line::from(""));
        for w in &report.warnings {
            lines.push(Line::from(Span::styled(format!("  ⚠ {w}"), Style::default().fg(Color::Yellow))));
        }
    }
    if !report.notes.is_empty() || !report.skipped.is_empty() || report.not_dicom > 0 {
        lines.push(Line::from(""));
        for n in &report.notes {
            lines.push(Line::from(Span::styled(format!("  {n}"), Style::default().fg(Color::DarkGray))));
        }
        for s in &report.skipped {
            lines.push(Line::from(Span::styled(format!("  Not an image, not converted: {s}"), Style::default().fg(Color::DarkGray))));
        }
        if report.not_dicom > 0 {
            lines.push(Line::from(Span::styled(
                format!("  {} file(s) in the folder are not DICOM and are ignored", report.not_dicom),
                Style::default().fg(Color::DarkGray),
            )));
        }
    }
    let subjects = subject_lines(ds, session, in_io, lines);
    let (keep, convert) = conversion_lines(ds, in_io, lines);
    Some(DicomLines { series, subjects, keep, convert })
}

/// Each patient and the subject label its scans get (Enter changes it), and what will be written.
pub(in crate::ui) fn subject_lines(ds: &crate::app::DicomConvertState, session: &qsmxt_engine::dicom::DicomSession, in_io: bool, lines: &mut Vec<Line<'_>>) -> Vec<usize> {
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled("  -- Subjects --", Style::default().fg(Color::DarkGray).add_modifier(Modifier::BOLD))));
    let mut at = Vec::new();
    for (i, sub) in session.subjects.iter().enumerate() {
        let focused = !in_io && ds.focus == crate::app::DicomFocus::Subject(i);
        let label = if focused && ds.label_editing { ds.label_text.clone() } else { sub.label().to_string() };
        at.push(lines.len());
        lines.push(Line::from(vec![
            Span::styled(format!("  {:22}", format!("Patient {}", sub.patient_id)), if focused {
                Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White)
            }),
            Span::styled("sub-", Style::default().fg(Color::DarkGray)),
            Span::styled(label, Style::default().fg(Color::Cyan)),
        ]));
    }
    let series = session.unique_series_count();
    lines.push(Line::from(Span::styled(
        format!("  {series} series of {} subject{} → {}", session.subjects.len(), if session.subjects.len() == 1 { "" } else { "s" }, crate::convert_task::shown(&ds.target())),
        Style::default().fg(Color::DarkGray),
    )));
    at
}

/// The table's columns: header and width (the BIDS name takes the rest).
const SERIES_COLUMNS: [(&str, usize); 6] = [("Role", 13), ("QSM", 5), ("Series", 30), ("Echoes", 7), ("TE (ms)", 18), ("Field", 7)];

/// The help line of a focused series, in the Input tab and the Convert task's Series tab.
pub(in crate::ui) const SERIES_HELP: &str =
    "Enter: choose the series' role · d: leave it out of the conversion, or bring it back. ✓ QSM: qsmxt run reconstructs QSM from it. As qsmxt dicom-convert --dry-run --json classifies it";

/// The Series table: the classification `dicom-convert --dry-run --json` prints
/// ([`qsmxt_io::dicom::classification`]), one row per unique series under a header per
/// acquisition, `focused` (an index into the rows) shown in full. The Input tab's DICOM mode and
/// the Convert task's Series tab draw it. Returns the line of each row.
pub(in crate::ui) fn series_table(session: &qsmxt_engine::dicom::DicomSession, focused: Option<usize>, lines: &mut Vec<Line<'_>>) -> Vec<usize> {
    let table = qsmxt_io::dicom::classification::classify(session);
    let mut head = vec![Span::raw("  ")];
    for (title, width) in SERIES_COLUMNS {
        head.push(Span::styled(format!("{title:width$}"), Style::default().fg(Color::DarkGray)));
    }
    head.push(Span::styled("BIDS name", Style::default().fg(Color::DarkGray)));
    lines.push(Line::from(head));
    let mut at = Vec::with_capacity(table.series.len());
    let mut acquisition: Option<&str> = None;
    for (i, s) in table.series.iter().enumerate() {
        if acquisition != Some(s.acquisition.as_str()) {
            acquisition = Some(&s.acquisition);
            lines.push(Line::from(Span::styled(format!("  acq-{}", s.acquisition), Style::default().fg(Color::White).add_modifier(Modifier::BOLD))));
        }
        let focused = focused == Some(i);
        at.push(lines.len());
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
        lines.push(Line::from(vec![
            Span::styled(if focused { "▸ " } else { "  " }, text),
            Span::styled(format!("{:13}", role), if focused { role_style.add_modifier(Modifier::BOLD | Modifier::REVERSED) } else { role_style }),
            Span::styled(format!("{:5}", if s.qsm { "✓" } else { "" }), Style::default().fg(Color::Green)),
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
            lines.push(Line::from(Span::styled(what, Style::default().fg(Color::Cyan))));
        }
        if let Some(note) = &s.note {
            lines.push(Line::from(Span::styled(format!("      ⚠ {note}"), Style::default().fg(if focused { Color::Yellow } else { Color::DarkGray }))));
        }
    }
    at
}

/// dcm2niix's availability, the keep-UIDs toggle, the Convert button and the conversion log.
/// Returns the lines of the toggle and the button.
pub(in crate::ui) fn conversion_lines(ds: &crate::app::DicomConvertState, in_io: bool, lines: &mut Vec<Line<'_>>) -> (usize, usize) {
    // dcm2niix availability indicator (uses the cached resolution)
    lines.push(Line::from(""));
    match ds.dcm2niix_path() {
        Some(path) => {
            let is_bundled = qsmxt_io::dicom::convert::qsmxt_bin_dir()
                .map(|dir| path.starts_with(&dir))
                .unwrap_or(false);
            let (label, color) = if is_bundled {
                (
                    format!("  dcm2niix: bundled {}", qsmxt_io::dicom::convert::DCM2NIIX_BUNDLED_VERSION),
                    Color::Green,
                )
            } else {
                (format!("  dcm2niix: {}", path.display()), Color::Green)
            };
            lines.push(Line::from(Span::styled(label, Style::default().fg(color))));
        }
        None => {
            lines.push(Line::from(Span::styled(
                "  dcm2niix not found — DICOM conversion unavailable (reinstall qsmxt or install dcm2niix)",
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            )));
        }
    }

    // Whether the study's UIDs stay in the sidecars (dcm2niix -ba o).
    lines.push(Line::from(""));
    let keep_line = lines.len();
    let keep_focused = !in_io && ds.focus == crate::app::DicomFocus::KeepUids;
    lines.push(Line::from(vec![
        Span::styled("  Keep DICOM UIDs: ", if keep_focused {
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        }),
        if ds.keep_uids { Span::styled("[x]", Style::default().fg(Color::Green)) } else { Span::styled("[ ]", Style::default().fg(Color::Gray)) },
        Span::styled(if ds.keep_uids { "  links the dataset to the original study: don't share it outside your site" } else { "" },
            Style::default().fg(Color::Yellow)),
    ]));

    // Convert button
    lines.push(Line::from(""));
    let convert_line = lines.len();
    let convert_focused = !in_io && ds.focus == crate::app::DicomFocus::ConvertButton;
    let convert_style = if convert_focused {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::White)
    };
    let status_span = match ds.convert_status {
        crate::app::ConvertStatus::Idle => Span::styled("  Ready", Style::default().fg(Color::DarkGray)),
        crate::app::ConvertStatus::Converting => Span::styled("  Converting...", Style::default().fg(Color::Yellow)),
        crate::app::ConvertStatus::Done => Span::styled("  Done!", Style::default().fg(Color::Green)),
        crate::app::ConvertStatus::Error => Span::styled("  Error (see log)", Style::default().fg(Color::Red)),
    };
    lines.push(Line::from(vec![
        Span::styled("  [ Convert to BIDS ]", convert_style),
        status_span,
    ]));

    // Conversion log
    if !ds.convert_log.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  -- Conversion log --",
            Style::default().fg(Color::DarkGray).add_modifier(Modifier::BOLD),
        )));
        for log_line in &ds.convert_log {
            let style = if log_line.starts_with("ERROR:") {
                Style::default().fg(Color::Red)
            } else {
                Style::default().fg(Color::DarkGray)
            };
            lines.push(Line::from(Span::styled(format!("  {}", log_line), style)));
        }
    }
    (keep_line, convert_line)
}
