//! The footer: the keys that apply to what has focus.

use super::*;

/// The error, or else the status, in place of the keys: whether there was one.
fn draw_message(f: &mut Frame, app: &App, area: ratatui::layout::Rect) -> bool {
    let line = if let Some(ref err) = app.error_message {
        Line::from(vec![
            Span::styled(" Error: ", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)),
            Span::styled(err.as_str(), Style::default().fg(Color::Red)),
        ])
    } else if let Some(ref msg) = app.status_message {
        Line::from(Span::styled(format!(" ✓ {msg}"), Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)))
    } else {
        return false;
    };
    f.render_widget(Paragraph::new(line), area);
    true
}

pub(super) fn draw_help_bar(f: &mut Frame, app: &App, area: ratatui::layout::Rect) {
    if draw_message(f, app, area) {
        return;
    }

    let tabs = format!("1-{}", app.task.tabs.len());
    let typing = app.variants.editing.is_some() || app.convert_typing() || app.editing || app.pipeline_state.editing || app.pipeline_state.mask_value_editing
        || (app.active_tab == TAB_PIPELINE && app.pipelines.library.editor.is_some());
    let keys: Vec<(&str, &str)> = if typing {
        vec![("Esc", "Cancel"), ("Enter", "Confirm")]
    } else if app.tab_focus {
        vec![("\u{2190}\u{2192}", "Tabs"), ("\u{2193}/Enter", "Open tab"), ("F5", "Run"), ("?", "Tip"), ("n", "News"), ("q", "Quit")]
    } else if app.convert.is_some() && super::convert::is_convert_tab(app.active_tab) {
        convert_keys(app, &tabs)
    } else if app.active_tab == TAB_PIPELINE {
        pipeline_keys(app, &tabs)
    } else if app.active_tab == crate::app::TAB_VARIANTS {
        variants_keys(app, &tabs)
    } else if app.active_tab == TAB_METHODS && app.on_subtabs() && app.sidebar() {
        vec![(&tabs, "Tabs"), ("\u{2191}\u{2193}/[ ]", "Pages"), ("\u{2192}/Enter", "Open"), ("F5", "Run"), ("?", "Tip"), ("q", "Quit")]
    } else if app.active_tab == TAB_METHODS && app.on_subtabs() {
        vec![(&tabs, "Tabs"), ("\u{2190}\u{2192}/[ ]", "Sub-tabs"), ("\u{2193}/Enter", "Open"), ("F5", "Run"), ("?", "Tip"), ("q", "Quit")]
    } else if app.active_tab == TAB_METHODS {
        let (back, pages) = if app.sidebar() { ("\u{2190}", "Sidebar") } else { ("[ ]", "Sub-tabs") };
        let open = if app.page() == Some(crate::app::Page::Pipeline) { ("Enter/s", "Open graph") } else { ("Enter/c", "Copy methods text") };
        vec![(&tabs, "Tabs"), (back, pages), ("\u{2191}\u{2193}", "Scroll"), open, ("F5", "Run"), ("?", "Tip"), ("q", "Quit")]
    } else if app.on_subtabs() && app.sidebar() {
        let mode = if app.advanced { "Basic" } else { "Advanced" };
        vec![(&tabs, "Tabs"), ("\u{2191}\u{2193}/[ ]", "Sections"), ("\u{2192}/Enter", "Settings"), ("A", mode), ("R", "Reset section"),
             ("F5", "Run"), ("?", "Tip"), ("q", "Quit")]
    } else if app.on_subtabs() {
        let recon = app.active_tab == crate::app::TAB_RECONSTRUCTION;
        let what = if recon { "Sections" } else { "Sub-tabs" };
        let mut keys = vec![(tabs.as_str(), "Tabs"), ("\u{2190}\u{2192}/[ ]", what), ("\u{2193}/Enter", "Settings")];
        if recon {
            keys.push(("A", if app.advanced { "Basic" } else { "Advanced" }));
        }
        keys.extend([("R", "Reset page"), ("F5", "Run"), ("?", "Tip"), ("q", "Quit")]);
        keys
    } else {
        // The row's own keys: Enter for a choice (it opens a list), Enter to edit a number or
        // text, Space for a switch. ←/→ never change a value; on the Reconstruction tab ← goes
        // back to the sections.
        let rows_tab = App::is_rows_tab(app.active_tab);
        let row = if rows_tab { app.focused_row() } else { None };
        let on_series = app.active_tab == TAB_INPUT && app.input_mode == crate::app::InputMode::DicomToBids
            && app.active_field >= App::INPUT_IO_FIELDS && matches!(app.dicom_state.focus, crate::app::DicomFocus::Series(_));
        let choose = match &row {
            Some(r) => crate::recommend::picker_noun(r)
                .or_else(|| app.selector_modal(r).map(|m| m.title.to_lowercase()))
                .map(|noun| format!("Choose {noun}")),
            None if app.active_tab == TAB_INPUT && app.active_field == 0 => Some("Choose input mode".to_string()),
            None if on_series => Some("Choose role".to_string()),
            None => None,
        };
        let number = row.as_ref().is_some_and(|r| app.mask().mask_value_text(r).is_some());
        let in_picker = app.active_tab == TAB_INPUT && app.input_mode == crate::app::InputMode::Example
            && app.active_field >= App::INPUT_IO_FIELDS;
        let on_run = app.active_tab == TAB_INPUT && app.input_mode == crate::app::InputMode::Bids
            && app.active_field >= App::INPUT_IO_FIELDS
            && matches!(app.filter_state.focus, crate::app::FilterFocus::TreeNode(i)
                if matches!(app.filter_state.visible_rows().get(i), Some(crate::app::TreeRow::Run { .. })));
        let recon = app.active_tab == crate::app::TAB_RECONSTRUCTION;
        let mut keys = vec![(tabs.as_str(), "Tabs"), ("[ ]", if recon { "Sections" } else { "Sub-tabs" }), ("\u{2191}\u{2193}", "Navigate")];
        if rows_tab && app.has_subtabs() {
            keys.push(("\u{2190}", if app.sidebar() { "Sidebar" } else { "Sections" }));
        }
        match (&choose, &row) {
            (Some(c), _) => keys.push(("Enter", c.as_str())),
            // While a download runs there is nothing to press or tick.
            (None, None) if in_picker && app.example_state.status == crate::app::ConvertStatus::Converting => {}
            (None, None) if in_picker && app.example_state.cursor == crate::app::ExampleState::BUTTON => keys.push(("Enter", "Download")),
            (None, None) if in_picker => keys.push(("Space", "Tick")),
            (None, None) if on_run => keys.extend([("Space", "Tick"), ("\u{2190}\u{2192}", "Orientation group")]),
            (None, None) if !rows_tab => keys.extend([("Space", "Change"), ("Enter", "Edit")]),
            (None, Some(PipelineRow::Param { .. })) => keys.push(("Enter", "Edit")),
            (None, Some(PipelineRow::MaskOpThresholdValue { .. })) => keys.push(("Enter", "Edit")),
            (None, Some(_)) if number => keys.extend([("Enter", "Edit"), ("+/-", "Nudge")]),
            (None, Some(PipelineRow::Toggle { .. })) => keys.push(("Space", "Toggle")),
            (None, Some(PipelineRow::MaskOpGeneratorParam { .. })) => keys.push(("Space", "Switch")),
            (None, Some(PipelineRow::MaskOpAddSection { .. })) => keys.push(("Enter", "Add")),
            _ => {}
        }
        if row.as_ref().is_some_and(|r| App::row_marker(&app.rule_view(), r).is_some()) {
            keys.push(("!", "Advice"));
        }
        if row.as_ref().is_some_and(|r| app.mask().row_removes_section(r)) {
            keys.push(("d", "Remove section"));
        }
        // The Series table's keys, as on the Convert task's Series tab.
        if on_series {
            keys.push(("d", "Leave out / back"));
        }
        let many = |s: &usize| app.mask().mask_section_count(crate::app::is_two_pass_section(*s)) > 1;
        match &row {
            Some(PipelineRow::MaskOpEntry { .. } | PipelineRow::MaskOpSignalErodeParam { .. }) => {
                keys.extend([("i", "Insert after"), ("Ctrl+\u{2191}\u{2193} or drag", "Reorder")]);
            }
            Some(PipelineRow::MaskOpInput { section } | PipelineRow::MaskOpGenerator { section }) if many(section) => {
                keys.push(("Ctrl+\u{2191}\u{2193} or drag", "Move mask"));
            }
            _ => {}
        }
        if recon {
            keys.push(("A", if app.advanced { "Basic" } else { "Advanced" }));
        }
        if rows_tab {
            keys.push(("P", "Pipeline"));
        }
        keys.extend([("r", "Reset"), ("R", if recon { "Reset section" } else { "Reset page" }), ("F5", "Run"), ("?", "Tip"), ("q", "Quit")]);
        draw_keys(f, keys, app.task.finish, area);
        return;
    };
    draw_keys(f, keys, app.task.finish, area);
}

/// The help bar's key hints: each key, then what it does. Hints that every screen has (the tip,
/// moving up and down, resets) give way first on a narrow terminal, so the row's own keys stay.
/// F5 and `q` are named for the task's finish action ([`crate::task::Finish`]).
/// A Convert task's tabs ([`crate::convert_task`]): the Images tab has the Input tab's NIfTI keys.
fn convert_keys<'a>(app: &App, tabs: &'a str) -> Vec<(&'a str, &'a str)> {
    use crate::app::{TAB_IMAGES, TAB_SERIES, TAB_SOURCE};
    use crate::convert_task::OutputRow;
    if app.nifti_state.editing || app.dicom_state.label_editing {
        return vec![("Esc", "Cancel"), ("Enter", "Confirm")];
    }
    let mut keys = vec![(tabs, "Tabs"), ("\u{2191}\u{2193}", "Navigate")];
    match app.active_tab {
        TAB_SOURCE => keys.extend([("Enter", "Change"), ("r", "Scan again")]),
        TAB_SERIES => keys.extend([("Enter", "Choose role"), ("d", "Leave out / back")]),
        TAB_IMAGES => keys.extend([("\u{2190}\u{2192}", "Column"), ("Enter", "Change"), ("Space", "Mark"), ("d", "Leave out")]),
        _ => match app.output_row() {
            Some(OutputRow::Subject(_)) => keys.extend([("Enter", "Label"), ("n", "Number all")]),
            Some(OutputRow::KeepUids) => keys.push(("Space", "Toggle")),
            Some(OutputRow::Output) => keys.push(("Enter", "Edit")),
            _ => keys.push(("Enter", "Convert")),
        },
    }
    keys.extend([("F5", "Run"), ("q", "Quit")]);
    keys
}

fn draw_keys(f: &mut Frame, mut keys: Vec<(&str, &str)>, finish: crate::task::Finish, area: ratatui::layout::Rect) {
    for (k, what) in keys.iter_mut() {
        match *k {
            "F5" => *what = finish.label(),
            "q" => *what = finish.quit_label(),
            _ => {}
        }
    }
    let width = |keys: &[(&str, &str)]| 1 + keys.iter().map(|(k, w)| k.chars().count() + 1 + w.chars().count()).sum::<usize>()
        + 2 * keys.len().saturating_sub(1);
    for key in ["?", "\u{2191}\u{2193}", "r", "R", "P", "[ ]"] {
        if width(&keys) <= area.width as usize {
            break;
        }
        keys.retain(|(k, _)| *k != key);
    }
    let mut help = vec![Span::raw(" ")];
    for (i, (key, what)) in keys.into_iter().enumerate() {
        if i > 0 {
            help.push(Span::raw("  "));
        }
        help.push(Span::styled(key.to_string(), Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)));
        help.push(Span::styled(format!(":{what}"), Style::default().fg(Color::DarkGray)));
    }

    f.render_widget(Paragraph::new(Line::from(help)), area);
}

/// The keys of a custom entry on the Pipeline tab.
fn custom_keys<'a>(e: &crate::custom_pipelines::CustomEntry, tabs: &'a str) -> Vec<(&'a str, &'static str)> {
    use crate::custom_pipelines::CustomEntry as E;
    match e {
        E::New => vec![(tabs, "Tabs"), ("\u{2191}\u{2193}", "Choose a pipeline"), ("Enter", "New pipeline"), ("i", "Import"), ("F5", "Run"), ("q", "Quit")],
        E::Draft => vec![("Enter", "Open"), ("s", "Save as"), ("c", "Duplicate"), ("x", "Discard"), ("u", "Undo changes"), ("F5", "Run"), ("q", "Quit")],
        E::Saved(_) => vec![("Enter", "Open"), ("n", "Rename"), ("c", "Duplicate"), ("x", "Delete"), ("e", "Export"), ("i", "Import"),
                            ("D", "To dataset"), ("u", "Undo changes"), ("q", "Quit")],
    }
}

/// The Pipeline tab's keys: the preview's, a custom entry's, About's, or a pipeline's.
fn pipeline_keys<'a>(app: &App, tabs: &'a str) -> Vec<(&'a str, &'static str)> {
    if app.pipelines.preview.is_some() {
        vec![("\u{2190}\u{2192}", "Choose"), ("Enter", "Select"), ("\u{2191}\u{2193}", "Scroll"), ("Esc", "Close (nothing changes)")]
    } else if let Some(e) = app.highlighted_custom() {
        custom_keys(&e, tabs)
    } else if app.about_highlighted() {
        vec![(tabs, "Tabs"), ("\u{2191}\u{2193}", "Choose a pipeline"), ("Enter", "Copy link"), ("F5", "Run"), ("?", "Tip"), ("q", "Quit")]
    } else {
        vec![(tabs, "Tabs"), ("\u{2191}\u{2193}", "Choose a pipeline"), ("Enter", "Preview and apply"), ("F5", "Run"), ("?", "Tip"), ("q", "Quit")]
    }
}

/// The Variants tab's keys, for the focused row.
fn variants_keys<'a>(app: &App, tabs: &'a str) -> Vec<(&'a str, &'static str)> {
    use crate::app::VRow;
    let rows = app.variant_rows(&app.variants.last_listing());
    let row = rows.get(app.variants.focus).copied();
    let mut keys = vec![(tabs, "Tabs"), ("\u{2191}\u{2193}", "Navigate")];
    match row {
        Some(VRow::Name | VRow::MaxVariants) => keys.push(("Enter", "Edit")),
        Some(VRow::Axis(_)) => keys.extend([("Enter", "Edit values"), ("x", "Remove")]),
        Some(VRow::Pipeline(_) | VRow::SkipInvalid) => keys.push(("Space", "Toggle")),
        Some(VRow::Variant(_)) => keys.extend([("Space", "Exclude/include"), ("!", "Advice"), ("Enter", "Methods")]),
        _ => {}
    }
    keys.extend([("a", "Add axis"), ("s/S", "Save/Save as"), ("F5", "Run"), ("q", "Quit")]);
    keys
}
