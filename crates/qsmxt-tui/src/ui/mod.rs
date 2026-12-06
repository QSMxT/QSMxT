//! Drawing: a frame of the [`App`], by part: the tabs (Input, the row-based tabs, Methods), the
//! footer, and the pop-ups.

mod convert;
mod help_bar;
mod input;
mod mask_viewer;
mod methods;
mod modals;
mod update_window;
mod rows;
mod variants;
mod widgets;
#[cfg(test)]
pub(super) mod tests;
#[cfg(test)]
mod orientation_block_tests;

use help_bar::*;
use input::*;
use methods::*;
use modals::*;
use rows::*;
use widgets::*;

use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Wrap},
    Frame,
};

use super::app::{AlgoModal, App, ChoiceModal, NewsModal, PipelineRow, TipModal, TAB_INPUT, TAB_METHODS, TAB_PIPELINE};
use super::command;

/// Draw a frame of `app`, brought up to date first by [`App::prepare_frame`].
///
/// Drawing changes nothing the config or the form's settings depend on. What it does write is
/// what the frame turned out to be, which the input that follows it is matched against: where
/// each clickable thing is (`hits`, for the mouse), whether the sections went in a sidebar
/// (`sidebar_layout`) and how wide the notes are (`note_width`), both from the terminal's size,
/// and the scroll offsets that keep the focused row on screen (and a pop-up's list offset). The
/// keys follow what is on screen, so these are worked out where the screen is.
///
/// The config it shows is the one [`App::prepare_frame`] built ([`App::config`]).
pub fn draw(f: &mut Frame, app: &mut App) {
    // A frame drawn from a config the form no longer builds would show settings that are not the
    // form's: the form must not change between preparing a frame and drawing it.
    debug_assert_eq!(app.config, Some(command::config_from_app(app).map_err(|e| e.to_string())),
                     "the frame was not prepared for this form (App::prepare_frame)");
    app.in_frame = true;
    draw_frame(f, app);
    app.in_frame = false;
}

fn draw_frame(f: &mut Frame, app: &mut App) {
    // Each drawer records where its clickable things are.
    app.hits.clear();
    // The Reconstruction tab's sections are a sidebar when there is room beside the rows.
    app.sidebar_layout.set(f.area().width >= super::tabs::SIDEBAR_MIN_WIDTH);
    // Compute command preview height dynamically
    // A Design task says where Save and exit writes, in place of the command it does not run.
    // A Convert task says where it writes.
    let (title, cmd) = match (&app.design, &app.convert) {
        (Some(_), _) => ("Saving", app.design_footer()),
        (_, Some(_)) => ("Converting", app.convert_footer()),
        _ => ("Command preview", command::build_command_string(app)),
    };
    // A task's box starts with its finish buttons ([ Save and exit ] [ Discard ]).
    let buttons = if app.design.is_some() || app.convert.is_some() { finish_buttons(app) } else { Vec::new() };
    let buttons_width: usize = buttons.iter().map(|s| s.width()).sum();
    // The Run task's box ends in its Run button (F5); the command wraps beside it.
    let run = (app.design.is_none() && app.convert.is_none()).then(|| run_button(app));
    let run_width = run.as_ref().map_or(0, |b| b.width() + 1);
    let available_width = (f.area().width.saturating_sub(4) as usize).saturating_sub(run_width); // borders + padding
    let cmd_lines = (cmd.len() + buttons_width)
        .checked_div(available_width)
        .map(|v| (v + 1).clamp(1, 6))
        .unwrap_or(1);
    let preview_height = cmd_lines as u16 + 2; // +2 for borders

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(super::tabs::header_height()), // tab bar
            Constraint::Min(8),               // form
            Constraint::Length(preview_height), // command preview (dynamic)
            Constraint::Length(1),             // help bar
        ])
        .split(f.area());

    super::tabs::draw_header(f, app, chunks[0]);
    draw_form(f, app, chunks[1]);
    if let Some(run) = run {
        draw_run_box(f, app, title, run, &cmd, chunks[2]);
    } else {
        draw_finish_box(f, app, title, buttons, &cmd, chunks[2]);
    }
    draw_help_bar(f, app, chunks[3]);

    // The pop-ups in the order they are drawn, the one with the keys last, on top.
    for kind in app.open_modals() {
        use crate::app::ModalKind as M;
        let area = f.area();
        match kind {
            M::Options => if let Some(ref modal) = app.algo_modal { draw_algo_modal(f, modal, area, &app.hits) },
            M::Recommendations => if let Some(ref mut modal) = app.rec_modal { draw_checklist_modal(f, modal, area, &app.hits) },
            M::References => if let Some(ref mut modal) = app.refs.modal { draw_checklist_modal(f, modal, area, &app.hits) },
            M::PipelinePreview => if let Some(ref mut modal) = app.pipelines.preview {
                super::pipelines_tab::draw_preview(f, modal, area, &app.hits)
            },
            M::Tip => if let Some(ref modal) = app.tip_modal { draw_tip_modal(f, modal, area, &app.hits) },
            M::Choice => if let Some(ref modal) = app.choice_modal { draw_choice_modal(f, modal, area, &app.hits) },
            M::Axis => if let Some(ref modal) = app.axis_modal { variants::draw_axis_modal(f, modal, area, &app.hits) },
            M::News => if let Some(ref mut modal) = app.announcements.modal { draw_news_modal(f, modal, area, &app.hits) },
            M::Update => update_window::draw_update_window(f, &app.update, area, &app.hits),
        }
    }
}

/// A task's finish buttons, as F5 and `q` name them in the footer: `[ Save and exit ]  [ Discard ]`
/// (a Design task) or `[ Convert and exit ]  [ Quit ]` (a Convert task), then a gap.
fn finish_buttons(app: &App) -> Vec<Span<'static>> {
    let finish = Style::default().fg(Color::Green).add_modifier(Modifier::BOLD);
    let quit = Style::default().fg(Color::Gray);
    vec![
        Span::styled(format!("[ {} ]", app.task.finish.label()), finish),
        Span::raw("  "),
        Span::styled(format!("[ {} ]", app.task.finish.quit_label()), quit),
        Span::raw("  "),
    ]
}

/// A task's box: its finish buttons (clickable: [`crate::mouse::Hit::Finish`] and
/// [`crate::mouse::Hit::Quit`]), then where it writes.
fn draw_finish_box(f: &mut Frame, app: &App, title: &str, buttons: Vec<Span<'static>>, text: &str, area: Rect) {
    let block = Block::default().borders(Borders::ALL).title(format!(" {title} "));
    let inner = block.inner(area);
    let mut x = inner.x;
    for (i, span) in buttons.iter().enumerate() {
        let w = span.width() as u16;
        let hit = match i {
            0 => Some(crate::mouse::Hit::Finish),
            2 => Some(crate::mouse::Hit::Quit),
            _ => None,
        };
        if let Some(hit) = hit {
            let width = w.min(inner.right().saturating_sub(x));
            app.hits.add(Rect { x, y: inner.y, width, height: 1.min(inner.height) }, hit);
        }
        x = x.saturating_add(w);
    }
    let mut spans = buttons;
    spans.push(Span::styled(text.to_string(), Style::default().fg(Color::Green)));
    f.render_widget(Paragraph::new(Line::from(spans)).block(block).wrap(Wrap { trim: false }), area);
}

/// The Run task's button, named as F5 and the Execution tab's button are ([`App::run_action`]):
/// green, or grey while F5 would be refused ([`App::run_refusal`]).
fn run_button(app: &App) -> Span<'static> {
    let style = match app.run_refusal() {
        None => Style::default().fg(Color::Green).add_modifier(Modifier::BOLD | Modifier::REVERSED),
        Some(_) => Style::default().fg(Color::DarkGray),
    };
    Span::styled(format!(" ▶ {} ", app.run_action().0), style)
}

/// The Run task's box: the command, wrapped left of the Run button at its right end (clickable:
/// [`crate::mouse::Hit::Finish`], as F5 is). While F5 would be refused, the box's foot says why;
/// a click then says so as F5 does, and shows where to fix it.
fn draw_run_box(f: &mut Frame, app: &App, title: &str, button: Span<'static>, cmd: &str, area: Rect) {
    let mut block = Block::default().borders(Borders::ALL).title(format!(" {title} "));
    if let Some(why) = app.run_refusal() {
        block = block.title_bottom(Line::from(Span::styled(format!(" {why} "), Style::default().fg(Color::DarkGray))).right_aligned());
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    let width = (button.width() as u16).min(inner.width);
    let at = Rect { x: inner.right().saturating_sub(width), y: inner.y, width, height: 1.min(inner.height) };
    let text = Rect { width: inner.width.saturating_sub(width + 1), ..inner };
    f.render_widget(Paragraph::new(Line::from(Span::styled(cmd.to_string(), Style::default().fg(Color::Green)))).wrap(Wrap { trim: false }), text);
    f.render_widget(Paragraph::new(Line::from(button)), at);
    app.hits.add(at, crate::mouse::Hit::Finish);
}

fn draw_form(f: &mut Frame, app: &mut App, area: ratatui::layout::Rect) {
    if app.convert.is_some() && convert::is_convert_tab(app.active_tab) {
        convert::draw(f, app, area);
        return;
    }
    if app.active_tab == TAB_INPUT {
        draw_input_tab(f, app, area);
        return;
    }
    if app.active_tab == TAB_PIPELINE {
        super::pipelines_tab::draw(f, app, area);
        return;
    }
    if app.active_tab == super::app::TAB_VARIANTS {
        variants::draw_variants_tab(f, app, area);
        return;
    }
    if App::is_rows_tab(app.active_tab) {
        draw_rows_tab(f, app, area);
        return;
    }
    if app.active_tab == TAB_METHODS {
        draw_methods_tab(f, app, area);
    }
}
