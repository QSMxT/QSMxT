//! The Input tab: the input mode, the I/O fields and the mode's own section.

use super::*;

mod bids;
pub(super) mod dicom_to_bids;
mod example;
pub(super) mod nifti_to_bids;
mod orientation;

use bids::*;
use dicom_to_bids::*;
use example::*;
use nifti_to_bids::*;
use orientation::*;

use crate::mouse::InputTarget;

/// Which part of the Input tab has focus and which mode it is in, read once for the frame.
#[derive(Clone, Copy)]
struct InputFlags {
    in_io: bool,
    is_bids: bool,
    is_nifti: bool,
    is_example: bool,
}

pub(super) fn draw_input_tab(f: &mut Frame, app: &mut App, area: ratatui::layout::Rect) {
    let block = crate::tabs::panel(app);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let io_field_count = crate::app::App::INPUT_IO_FIELDS;
    let in_io = app.active_field < io_field_count;
    let is_bids = app.input_mode == crate::app::InputMode::Bids;
    let is_nifti = app.input_mode == crate::app::InputMode::NIfTI;
    let is_example = app.input_mode == crate::app::InputMode::Example;
    let flags = InputFlags { in_io, is_bids, is_nifti, is_example };

    // Help text, wrapped, under the scrollable content: at least two rows so the form does not
    // jump between short ones, at most half the panel.
    let help_text = input_help(app, flags);
    let help = help_lines(help_text, inner.width, Color::DarkGray);
    let help_rows = (help.len() as u16).clamp(2, (inner.height / 2).max(2));
    let [content_area, divider, help_area] = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(1), Constraint::Length(help_rows)])
        .areas(inner);
    help_divider(f, divider);

    // Build lines for IO fields
    let mut lines: Vec<Line> = Vec::new();
    // Where the DICOM section drew its toggle and Convert button.
    let mut dicom_lines: Option<DicomLines> = None;
    // Where the NIfTI section drew each focusable thing (line, edit column).
    let mut nifti_lines: Vec<(crate::app::NiftiFocus, usize, usize)> = Vec::new();

    io_field_lines(app, flags, &mut lines);

    // Separator + mode-specific content below IO fields
    lines.push(Line::from(""));

    if is_nifti {
        // ─── NIfTI mode ───
        let start = lines.len();
        nifti_lines = draw_nifti_section(&app.nifti_state, in_io, &mut lines).into_iter().map(|(f, l, x)| (f, start + l, x)).collect();
    } else if is_bids {
        // ─── BIDS mode: filters + tree ───
        draw_bids_section(app, &app.filter_state, in_io, &mut lines);
    } else if is_example {
        // ─── Example mode: drawn below, with the list in a region of its own ───
    } else {
        // ─── DICOM mode: series classification ───
        dicom_lines = draw_dicom_series_section(&app.dicom_state, &mut lines, in_io);
    }

    // Where each focusable thing is drawn, for scrolling to the focused one and for the mouse.
    // IO fields: mode(1) + dir fields(3) = 4 lines total (no blank between mode and dirs)
    // The orientation block sits between Exclude and the tree, so it pushes everything
    // below it down. One helper renders it and reports its height, so the two cannot drift.
    let ori = if is_bids { orientation_block(app, in_io).len() } else { 0 };
    let line_of = |target: InputTarget| match target {
        InputTarget::Nifti(focus) if is_nifti => nifti_lines.iter().find(|(f, _, _)| *f == focus).map(|(_, l, _)| *l),
        _ => target_line(app, flags, ori, dicom_lines.as_ref(), target),
    };
    let focused_line = if in_io || !is_example { line_of(app.input_target()) } else { None };
    // Everything a click can focus, with its line.
    let target_lines: Vec<(usize, InputTarget)> = click_targets(app, flags).into_iter().filter_map(|t| Some((line_of(t)?, t))).collect();

    // How far the IO fields are scrolled: the example list scrolls on its own, under them.
    let io_scroll = match app.input_mode {
        crate::app::InputMode::Bids => {
            render_scrollable(f, content_area, lines, &mut app.form_scroll_offset, focused_line);
            app.form_scroll_offset
        }
        crate::app::InputMode::NIfTI => {
            render_scrollable(f, content_area, lines, &mut app.nifti_state.scroll_offset, focused_line);
            app.nifti_state.scroll_offset
        }
        crate::app::InputMode::DicomToBids => {
            render_scrollable(f, content_area, lines, &mut app.dicom_state.scroll_offset, focused_line);
            app.dicom_state.scroll_offset
        }
        crate::app::InputMode::Example => {
            let focused = in_io.then_some(app.active_field);
            draw_example_picker(f, &mut app.example_state, &app.hits, content_area, lines, in_io, focused)
        }
    };
    // The example picker records its own lines (its list scrolls apart from the IO fields).
    if !is_example {
        add_line_hits(&app.hits, content_area, io_scroll, target_lines);
    }

    f.render_widget(Paragraph::new(help), help_area);

    set_input_cursors(f, app, flags, content_area, io_scroll, focused_line);
    // The cursor in a DICOM patient's subject label being typed.
    if let (crate::app::DicomFocus::Subject(i), true, Some(d)) = (app.dicom_state.focus, app.dicom_state.label_editing, dicom_lines.as_ref()) {
        if let Some(&line) = d.subjects.get(i) {
            let scroll = app.dicom_state.scroll_offset;
            if line >= scroll && line < scroll + content_area.height as usize {
                f.set_cursor_position((content_area.x + (2 + 22 + 4 + app.dicom_state.label_cursor) as u16, content_area.y + (line - scroll) as u16));
            }
        }
    }
    // The cursor in the NIfTI cell or field being edited.
    if is_nifti && app.nifti_state.editing && !in_io {
        let at = nifti_lines.iter().find(|(f, _, _)| *f == app.nifti_state.focus);
        if let Some(&(_, line, x)) = at {
            let scroll = app.nifti_state.scroll_offset;
            if line >= scroll && line < scroll + content_area.height as usize {
                f.set_cursor_position((content_area.x + (x + app.nifti_state.cursor) as u16, content_area.y + (line - scroll) as u16));
            }
        }
    }
}

/// The help line of what has focus on the Input tab.
fn input_help(app: &App, flags: InputFlags) -> &'static str {
    let InputFlags { in_io, is_bids, is_nifti, is_example } = flags;
    if in_io {
        match app.active_field {
            0 => "Enter: choose input mode (BIDS / NIfTI / DICOM / Example)",
            1 => match app.input_mode {
                crate::app::InputMode::Bids => "Path to BIDS-formatted dataset directory",
                crate::app::InputMode::NIfTI => "NIfTI images, or folders of them (with any JSON sidecars), separated by ; — QSMxT proposes where each goes",
                crate::app::InputMode::DicomToBids => "DICOM folders (searched recursively), separated by ;",
                crate::app::InputMode::Example => "Directory to create the example dataset in (added to if it exists)",
            },
            2 => if is_bids || is_example { "Output directory (defaults to BIDS directory)" } else { "Output BIDS directory (empty = auto-generate)" },
            3 => "Optional pipeline configuration file (TOML)",
            _ => "",
        }
    } else if is_nifti {
        match &app.nifti_state.focus {
            crate::app::NiftiFocus::Filter => "Enter or /: filter the images by path or subject · a: mark all shown",
            crate::app::NiftiFocus::Subject(_) => "Enter/Space: open or close · m: mark its images · d: leave them out · n/f/x/s: relabel the subjects",
            crate::app::NiftiFocus::File(_) => "←/→: column · Enter: change it, for every marked image when this one is marked (Role: magnitude → phase → left out) · Space: mark · d: leave out · r: ask QSMxT again. ⚠ marks a guess to check",
            crate::app::NiftiFocus::EchoTimes(_) => "Enter: echo times in ms, comma-separated, one per echo: for every scan of this acquisition (or, on the last row, of all)",
            crate::app::NiftiFocus::FieldStrength => "Enter: field strength in tesla, for every image · p: 1.5, 3 or 7",
            crate::app::NiftiFocus::B0Mode => "Enter: B0 from each image's orientation, or given as x, y, z",
            crate::app::NiftiFocus::B0Direction => "Enter: B0 direction, x, y, z in the images' voxel axes",
            crate::app::NiftiFocus::ConvertButton => "Enter: write the BIDS dataset (then it opens in BIDS mode)",
        }
    } else if is_bids {
        match app.filter_state.focus {
            crate::app::FilterFocus::Include => "Glob patterns to include (space-separated, e.g. sub-1* *ses-pre*)",
            crate::app::FilterFocus::Exclude => "Glob patterns to exclude (space-separated, e.g. *mygrea*)",
            crate::app::FilterFocus::OrientationGroup => {
                "Runs that are the same object at a different angle: an entity (acq, run, rec, inv), a glob (*acq-dir*), or re:<regex>. Empty = off. Or give runs their groups with ←/→ in the list below. How they combine: QSM → COSMOS/STI"
            }
            crate::app::FilterFocus::TreeNode(_) => "Space/Enter: tick. ←/→: a run's orientation group and reference; a subject or session: collapse/expand",
            crate::app::FilterFocus::NumEchoes => "Limit number of echoes to process",
        }
    } else if is_example {
        if app.example_state.status == crate::app::ConvertStatus::Converting {
            // The button and the download log say what is happening.
            ""
        } else if app.example_state.cursor == crate::app::ExampleState::BUTTON {
            "Enter: download the ticked acquisitions and build the dataset"
        } else {
            "Space/Enter: tick an acquisition (several can share one dataset), r: reset"
        }
    } else {
        match app.dicom_state.focus {
            crate::app::DicomFocus::Series(_) => "Enter: choose the series type",
            crate::app::DicomFocus::Subject(_) => "Enter: the subject label this patient's scans get (letters and digits) · n: number every patient 01, 02, … · s: take off the start all labels share",
            crate::app::DicomFocus::KeepUids => "Space/Enter: keep the study's DICOM UIDs and dates in the sidecars, so a DICOM export files its series into the original study. Patient identity is still removed, but the UIDs link the dataset to that study: don't share it outside your site",
            crate::app::DicomFocus::ConvertButton => "Enter: run dcm2niix conversion",
        }
    }
}

/// The input mode's row and the I/O fields under it (directories and config file).
fn io_field_lines(app: &App, flags: InputFlags, lines: &mut Vec<Line<'_>>) {
    let InputFlags { in_io, is_bids, is_nifti, is_example } = flags;
    // Field 0: Mode selector
    let mode_focused = in_io && app.active_field == 0 && !app.tab_focus;
    let mode_label_style = if mode_focused {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::White)
    };
    let mode_text = match app.input_mode {
        crate::app::InputMode::Bids => "BIDS",
        crate::app::InputMode::NIfTI => "NIfTI -> BIDS",
        crate::app::InputMode::DicomToBids => "DICOM -> BIDS",
        crate::app::InputMode::Example => "Example dataset",
    };
    // The example dataset lands in a plain BIDS tree, so it carries no experimental caveat.
    let is_experimental = !matches!(app.input_mode, crate::app::InputMode::Bids | crate::app::InputMode::Example);
    let experimental_span = Span::styled(" (experimental)", Style::default().fg(Color::Yellow));
    let mut spans = vec![Span::styled(format!("  {:22}", "Input mode:"), mode_label_style)];
    spans.extend(picker_button(mode_text, mode_focused));
    if is_experimental { spans.push(experimental_span); }
    lines.push(Line::from(spans));

    // Fields 1-3: directory/config fields (labels change based on mode)
    let io_labels = match app.input_mode {
        crate::app::InputMode::Bids => ["BIDS directory", "Output directory", "Config file"],
        crate::app::InputMode::NIfTI => ["NIfTI images", "Output BIDS dir", "Config file"],
        crate::app::InputMode::DicomToBids => ["DICOM directory", "Output BIDS dir", "Config file"],
        crate::app::InputMode::Example => ["Dataset directory", "Output directory", "Config file"],
    };

    // Fields 1-3 are the text IO fields
    for (label_idx, io_label) in io_labels.iter().enumerate() {
        let field_idx = label_idx + 1; // field 0 is mode selector
        let focused = in_io && field_idx == app.active_field && !app.tab_focus;
        let label_style = if focused {
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };

        // Text field - pull value from the right source based on mode
        let value: &str = match (label_idx, app.input_mode) {
            (0, crate::app::InputMode::Bids) => &app.form.bids_dir,
            (0, crate::app::InputMode::NIfTI) => &app.nifti_state.input_dir,
            (0, crate::app::InputMode::DicomToBids) => &app.dicom_state.dicom_dir,
            (0, crate::app::InputMode::Example) => &app.example_state.output_dir,
            (1, crate::app::InputMode::Bids) => &app.form.output_dir,
            (1, crate::app::InputMode::NIfTI) => &app.nifti_state.output_dir,
            (1, crate::app::InputMode::DicomToBids) => &app.dicom_state.output_dir,
            (1, crate::app::InputMode::Example) => &app.form.output_dir,
            (2, _) => &app.form.config_file,
            _ => "",
        };
        let val_style = if focused { Style::default().fg(Color::Cyan) } else { Style::default().fg(Color::Gray) };
        // Placeholder logic
        let primary_dir = match app.input_mode {
            crate::app::InputMode::Bids => &app.form.bids_dir,
            crate::app::InputMode::NIfTI => &app.nifti_state.input_dir,
            crate::app::InputMode::DicomToBids => &app.dicom_state.dicom_dir,
            crate::app::InputMode::Example => &app.example_state.output_dir,
        };
        let display_val = if label_idx == 0 && is_example && value.is_empty() && !(focused && app.editing) {
            Span::styled(
                format!("(default: {}/)", crate::app::EXAMPLE_DEFAULT_DIR),
                Style::default().fg(Color::DarkGray),
            )
        } else if label_idx == 1 && is_example && value.is_empty() && !(focused && app.editing) {
            Span::styled(
                "(defaults to the dataset directory)".to_string(),
                Style::default().fg(Color::DarkGray),
            )
        } else if label_idx == 1 && value.is_empty() && !primary_dir.is_empty() && !(focused && app.editing) {
            if is_bids {
                Span::styled(primary_dir.to_string(), Style::default().fg(Color::DarkGray))
            } else {
                Span::styled("(auto: bids_output/)", Style::default().fg(Color::DarkGray))
            }
        } else if label_idx == 0 && value.is_empty() && !(focused && app.editing) {
            if is_nifti {
                Span::styled("(files or folders; separate with ;)", Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC))
            } else {
                Span::styled("(required)", Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC))
            }
        } else if value.is_empty() && !(focused && app.editing) {
            Span::styled("(empty)", Style::default().fg(Color::DarkGray))
        } else {
            Span::styled(value.to_string(), val_style)
        };
        let line = Line::from(vec![
            Span::styled(format!("  {:22}", format!("{}:", io_label)), label_style),
            display_val,
        ]);
        lines.push(line);
    }
}

/// The line that `target` is drawn on, for scrolling to the focused one and for the mouse; `ori`
/// is the height of the orientation block and `dicom_lines` where the DICOM section drew its
/// toggle and Convert button.
fn target_line(app: &App, flags: InputFlags, ori: usize, dicom_lines: Option<&DicomLines>, target: InputTarget) -> Option<usize> {
    let InputFlags { is_bids, .. } = flags;
    let io_field_count = crate::app::App::INPUT_IO_FIELDS;
    match target {
        InputTarget::Io(i) => Some(i),
        InputTarget::Filter(focus) if is_bids => {
            // Filter area starts after IO fields + separator + header
            let offset = io_field_count + 2; // +2 for blank + header
            Some(match focus {
                crate::app::FilterFocus::Include => offset,
                crate::app::FilterFocus::Exclude => offset + 1,
                crate::app::FilterFocus::OrientationGroup => offset + 2,
                crate::app::FilterFocus::TreeNode(i) => offset + ori + i + 3,
                crate::app::FilterFocus::NumEchoes => offset + ori + app.filter_state.visible_rows().len() + 4,
            })
        }
        InputTarget::Dicom(focus) if app.input_mode == crate::app::InputMode::DicomToBids => {
            // DICOM series area
            let offset = io_field_count + 2; // blank + header
            match focus {
                crate::app::DicomFocus::Series(i) => {
                    // Mirror the unique-series render layout: an acq header line whenever
                    // the acquisition name changes, then one line per unique series.
                    let session = app.dicom_state.session.as_ref()?;
                    let mut line_offset = offset;
                    let mut current_acq: Option<String> = None;
                    for (current_flat, g) in session.unique_series().iter().enumerate() {
                        if current_acq.as_deref() != Some(g.acq_name.as_str()) {
                            current_acq = Some(g.acq_name.clone());
                            line_offset += 1; // acq header
                        }
                        if current_flat == i {
                            return Some(line_offset);
                        }
                        line_offset += 1;
                    }
                    None
                }
                crate::app::DicomFocus::Subject(i) => dicom_lines?.subjects.get(i).copied(),
                crate::app::DicomFocus::KeepUids => dicom_lines.map(|d| d.keep),
                crate::app::DicomFocus::ConvertButton => dicom_lines.map(|d| d.convert),
            }
        }
        _ => None,
    }
}

/// Everything a click can focus.
fn click_targets(app: &App, flags: InputFlags) -> Vec<InputTarget> {
    let InputFlags { is_bids, is_nifti, .. } = flags;
    let io_field_count = crate::app::App::INPUT_IO_FIELDS;
    let mut targets: Vec<InputTarget> = (0..io_field_count).map(InputTarget::Io).collect();
    if is_bids && app.filter_state.tree.as_ref().is_some_and(|t| !t.subjects.is_empty()) && !app.form.bids_dir.trim().is_empty() {
        use crate::app::FilterFocus as F;
        targets.extend([F::Include, F::Exclude, F::OrientationGroup].map(InputTarget::Filter));
        targets.extend((0..app.filter_state.visible_rows().len()).map(|i| InputTarget::Filter(F::TreeNode(i))));
        targets.push(InputTarget::Filter(F::NumEchoes));
    } else if is_nifti {
        targets.extend(app.nifti_state.focusable_items().into_iter().map(InputTarget::Nifti));
    } else if let (crate::app::InputMode::DicomToBids, Some(session)) = (app.input_mode, &app.dicom_state.session) {
        targets.extend((0..session.unique_series().len()).map(|i| InputTarget::Dicom(crate::app::DicomFocus::Series(i))));
        targets.extend((0..session.subjects.len()).map(|i| InputTarget::Dicom(crate::app::DicomFocus::Subject(i))));
        targets.push(InputTarget::Dicom(crate::app::DicomFocus::KeepUids));
        targets.push(InputTarget::Dicom(crate::app::DicomFocus::ConvertButton));
    }
    targets
}

/// Puts the cursor in the text field being edited, when it is on screen.
fn set_input_cursors(f: &mut Frame, app: &App, flags: InputFlags, content_area: Rect, io_scroll: usize, focused_line: Option<usize>) {
    let InputFlags { in_io, is_bids, .. } = flags;
    // Set cursor if editing IO text field
    if app.editing && in_io && app.active_field > 0 {
        let scroll = io_scroll;
        let line = app.active_field;
        if line >= scroll && line < scroll + content_area.height as usize {
            let y = content_area.y + (line - scroll) as u16;
            let x = content_area.x + 24 + app.cursor_pos as u16;
            f.set_cursor_position((x, y));
        }
    }
    // Set cursor if editing a filter text field (BIDS mode only): on the focused line, after
    // its label.
    let fs = &app.filter_state;
    let editing_at = if fs.include_editing {
        Some(("  Include:  ".len(), fs.include_cursor))
    } else if fs.exclude_editing {
        Some(("  Exclude:  ".len(), fs.exclude_cursor))
    } else if fs.orientation_editing {
        Some((ORIENTATIONS_LABEL.len(), fs.orientation_cursor))
    } else if fs.num_echoes_editing {
        Some((14, fs.num_echoes_cursor))
    } else {
        None
    };
    if let (true, Some((label, cursor)), Some(line)) = (is_bids, editing_at, focused_line) {
        let scroll = app.form_scroll_offset;
        if line >= scroll && line < scroll + content_area.height as usize {
            let y = content_area.y + (line - scroll) as u16;
            let x = content_area.x + (label + cursor) as u16;
            f.set_cursor_position((x, y));
        }
    }
}
