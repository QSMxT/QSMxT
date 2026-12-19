//! The Pipeline tab: start from QSMxT's defaults or an original toolbox's pipeline, then adjust
//! any step on the tabs that follow ([`qsmxt_engine::pipelines`]).
//!
//! - **The list** is the engine's ([`pipelines::pipelines`]): QSMxT's defaults, then the
//!   toolboxes. Beside it, the step-by-step comparison of the highlighted pipeline with the form's
//!   settings ([`pipelines::changes`]), under a note of the pipeline's known gap with the
//!   toolbox's own when it has one (MEDI's bipolar echo fit), as in the preview.
//! - **Choosing** (Enter) opens a preview of every change ([`PreviewModal`]): Apply (preselected:
//!   choosing the pipeline is the request) or Cancel. Nothing changes before Apply.
//! - **Applying** resets every reconstruction page, shown settings and hidden ones
//!   ([`pipelines::covers`]; not the Input page or the Outputs and Execution tabs), then sets the
//!   form to the engine's config for the pipeline ([`pipelines::target`]), as every front end
//!   chooses it; the mask preset picker names the preset whose recipe it is. The choice is remembered in the form (and so in the config:
//!   `reference_pipeline`). The reasoned recommendations its choices trigger (PDF's iteration
//!   count), which are not part of it, then open their pop-up as after any change.
//! - **A pipeline that cannot run on the form's settings** ([`pipelines::unavailable`]: HEIDI's
//!   while orientations are grouped) is greyed out in the list, says why beside it, and Enter
//!   does not choose it.
//! - **About**, first in the list in a group of its own, says what the toolbox pipelines are
//!   ([`ABOUT`]): a page to open, not text above the list. Enter there copies its link.
//! - **The status** ([`pipelines::status`]: "MEDI toolbox", "MEDI toolbox · 1 departure",
//!   "Custom") sits in the header's rule on every tab, cached by the form's fingerprint. `P` on a
//!   settings page comes here.

use crossterm::event::{KeyCode, KeyEvent};
use qsmxt_engine::pipelines::{self, Change, Pipeline, Status};
use qsmxt_engine::schema::{self, Section, ViewFacts};

use super::app::{App, Page};

/// The About page: what the toolbox pipelines are, plainly.
pub const ABOUT: [&str; 3] = [
    "Each toolbox pipeline is a set of QSMxT options taken from a reference toolbox's own \
     pipeline. They are not QSMxT's recommendations. QSM-CI measures how closely each matches \
     the original toolbox; the parity page shows the results:",
    "https://qsmxt.github.io/QSM-CI/parity.html",
    "Results can often be improved by choosing different options. QSMxT's defaults are its own \
     recommendation.",
];

/// The Pipeline tab's state.
#[derive(Debug, Clone, Default)]
pub struct PipelinesState {
    /// The highlighted pipeline, an index into [`pipelines::pipelines`]; one past the last is
    /// About.
    pub cursor: usize,
    /// The preview of the changes choosing it makes, while open.
    pub preview: Option<PreviewModal>,
    /// The status, and the fingerprint of the form it was worked out for.
    cached: Option<(String, Status)>,
    /// The comparison beside the list, for the highlighted pipeline, with its fingerprint.
    compared: Option<(String, Result<Compared, String>)>,
    /// The custom pipelines and the one open ([`super::custom_pipelines`]).
    pub library: super::custom_pipelines::Library,
}

/// What choosing a pipeline does to the form's settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Compared {
    pub changes: Vec<Change>,
    /// The stages it resets to the defaults, by name.
    pub stages: Vec<&'static str>,
    /// Reasoned recommendations on its settings, which are not part of it: "PDF CG iterations:
    /// 300 (reason)".
    pub advice: Vec<String>,
}

/// The preview of the changes choosing a pipeline makes.
#[derive(Debug, Clone)]
pub struct PreviewModal {
    pub pipeline: Pipeline,
    pub compared: Compared,
    /// Apply (0) or Cancel (1).
    pub button: usize,
    pub scroll: u16,
    /// A custom pipeline's load, in place of choosing `pipeline` ([`super::custom_pipelines`]).
    pub load: Option<Box<Load>>,
}

/// Loading a custom pipeline: its name, its settings, what is open after Apply, and the name of
/// a new pipeline to save first.
#[derive(Debug, Clone)]
pub struct Load {
    pub name: String,
    pub target: qsmxt_engine::PipelineConfig,
    pub open: Option<super::custom_pipelines::Opened>,
    pub create: Option<String>,
}

impl PreviewModal {
    /// The preview of loading a custom pipeline.
    pub fn load(name: String, changes: Vec<Change>, target: qsmxt_engine::PipelineConfig,
                open: Option<super::custom_pipelines::Opened>, create: Option<String>) -> Self {
        PreviewModal {
            pipeline: pipelines::pipelines().remove(0),
            compared: Compared { changes, stages: vec![], advice: vec![] },
            button: 0, scroll: 0, load: Some(Box::new(Load { name, target, open, create })),
        }
    }

    /// What it loads, as its title and buttons name it.
    fn name(&self) -> String {
        self.load.as_ref().map_or_else(|| self.pipeline.name.to_string(), |l| l.name.clone())
    }
}

/// The page a stage's settings are on.
fn page_of(section: Section) -> Option<Page> {
    Some(match section {
        Section::Geometry => Page::Geometry,
        Section::Masking => Page::Masking,
        Section::Motion => Page::Motion,
        Section::MultiOrientation => Page::MultiOrientation,
        Section::FieldMap => Page::FieldMap,
        Section::Background => Page::Background,
        Section::Inversion => Page::Inversion,
        Section::Reference => Page::Reference,
        Section::Separation => Page::Separation,
        _ => return None,
    })
}

impl App {
    /// What the settings view knows about the data: the echo count, field strength, manufacturer.
    pub fn view_facts(&self) -> ViewFacts {
        let f = self.rule_facts();
        ViewFacts {
            num_echoes: f.echo_count,
            field_strength: f.field_strength,
            manufacturer: f.manufacturer,
            readout_polarity: f.readout_polarity,
            echo_times: f.echo_times,
            b0_direction: f.b0_direction.map(|(x, y, z)| [x, y, z]),
            ..Default::default()
        }
    }

    /// Which pipeline the form follows, cached until the form changes.
    pub fn pipeline_status(&mut self) -> Status {
        let print = self.rec_fingerprint();
        if let Some((p, s)) = &self.pipelines.cached {
            if *p == print {
                return s.clone();
            }
        }
        let s = self.current_config().as_ref().as_ref()
            .map(|c| pipelines::status(c, &self.view_facts()))
            .unwrap_or(Status { pipeline: None, departures: vec![] });
        self.pipelines.cached = Some((print, s.clone()));
        s
    }

    /// The status the header shows, from the cache ([`Self::pipeline_status`] fills it before each
    /// frame, in [`App::prepare_frame`]).
    pub fn pipeline_status_text(&self) -> Option<String> {
        self.pipelines.cached.as_ref().map(|(_, s)| s.text())
    }

    /// Whether About is highlighted rather than a pipeline.
    pub fn about_highlighted(&self) -> bool {
        self.pipelines.cursor == pipelines::pipelines().len()
    }

    /// The highlighted custom entry, if one is (cursors after About).
    pub fn highlighted_custom(&self) -> Option<super::custom_pipelines::CustomEntry> {
        let n = pipelines::pipelines().len();
        self.pipelines.cursor.checked_sub(n + 1).and_then(|k| self.custom_entries().into_iter().nth(k))
    }

    /// The list's lines, top to bottom: the cursor each is, or `None` for a heading or a blank
    /// line. About, QSMxT's defaults, the custom pipelines (New pipeline…, the draft, the saved
    /// ones), then the toolboxes. A cursor is an index into [`pipelines::pipelines`], one past
    /// the last for About, and after that the custom entries in order.
    pub fn pipeline_list_lines(&self) -> Vec<Option<usize>> {
        let n = pipelines::pipelines().len();
        let mut lines = vec![Some(n), None, None, Some(0), None, None];
        // A Design task lists no custom pipelines ([`App::custom_entries`]), nor their heading.
        if self.design.is_none() {
            lines.extend((0..self.custom_entries().len()).map(|k| Some(n + 1 + k)));
            lines.extend([None, None]);
        }
        lines.extend((1..n).map(Some));
        lines
    }

    /// The cursors in the list's order.
    fn pipeline_order(&self) -> Vec<usize> {
        self.pipeline_list_lines().into_iter().flatten().collect()
    }

    /// The highlighted pipeline (the last while About is highlighted).
    pub fn highlighted_pipeline(&self) -> Pipeline {
        let list = pipelines::pipelines();
        list[if self.pipelines.cursor < list.len() { self.pipelines.cursor } else { 0 }].clone()
    }

    /// What choosing the highlighted pipeline does to the form's settings, cached until either
    /// changes.
    pub fn highlighted_changes(&mut self) -> Result<Compared, String> {
        let id = self.highlighted_pipeline().id;
        let print = format!("{id}{}", self.rec_fingerprint());
        if let Some((p, c)) = &self.pipelines.compared {
            if *p == print {
                return c.clone();
            }
        }
        let c = self.compare(id);
        self.pipelines.compared = Some((print, c.clone()));
        c
    }

    fn compare(&self, id: &str) -> Result<Compared, String> {
        let facts = self.view_facts();
        let config = super::command::config_from_app(self).map_err(|e| e.to_string())?;
        let changes = pipelines::changes(&config, id, &facts)?;
        let (stages, _) = pipelines::covers(&config, id, &facts)?;
        let target = pipelines::target(&config, id, &facts)?;
        let advice = qsmxt_engine::recommendations::recommendations(&target, &self.rule_facts()).into_iter()
            .filter(|r| r.kind == qsmxt_engine::recommendations::Kind::Reasoned && !r.dismissed)
            .map(|r| format!("{} {}", r.label, r.recommended.name))
            .collect();
        Ok(Compared { changes, stages: stages.iter().map(|s| s.label()).collect(), advice })
    }

    /// The Pipeline tab's keys.
    pub fn handle_pipeline_tab_key(&mut self, key: KeyEvent) {
        if self.pipelines.preview.is_some() {
            return self.handle_pipeline_preview_key(key);
        }
        if self.pipelines.library.editor.is_some() {
            return self.handle_name_key(key);
        }
        self.refresh_custom(false);
        let order = self.pipeline_order();
        let at = order.iter().position(|&c| c == self.pipelines.cursor).unwrap_or(0);
        // A custom entry's own keys (Enter, s, n, c, x, e, i, D, u), before moving and switching.
        if let Some(e) = self.highlighted_custom() {
            let nav = matches!(key.code, KeyCode::Up | KeyCode::Down | KeyCode::Home | KeyCode::End | KeyCode::Esc
                | KeyCode::Tab | KeyCode::BackTab | KeyCode::F(_) | KeyCode::Char('k' | 'j' | 'q'))
                || matches!(key.code, KeyCode::Char(c) if c.is_ascii_digit());
            if !nav && self.handle_custom_key(e, key) {
                return;
            }
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit(),
            _ if self.switch_tab(key) => {}
            KeyCode::F(5) => self.finish(),
            KeyCode::Up | KeyCode::Char('k') if at == 0 => self.tab_focus = true,
            KeyCode::Up | KeyCode::Char('k') => self.pipelines.cursor = order[at - 1],
            KeyCode::Down | KeyCode::Char('j') => self.pipelines.cursor = order[(at + 1).min(order.len() - 1)],
            KeyCode::Home => self.pipelines.cursor = order[0],
            KeyCode::End => self.pipelines.cursor = order[order.len() - 1],
            // Import works anywhere in the list.
            KeyCode::Char('i') if self.design.is_none() => { self.pipelines.library.editor = Some(super::custom_pipelines::NameEditor {
                naming: super::custom_pipelines::Naming::Import, text: String::new() }); }
            // About: Enter copies its link (it may wrap where the pane is narrow).
            KeyCode::Enter if self.about_highlighted() => {
                self.clipboard = Some(ABOUT[1].to_string());
                self.status_message = Some("Link copied to clipboard".to_string());
            }
            KeyCode::Enter => self.open_pipeline_preview(),
            _ => {}
        }
    }

    /// Why pipeline `id` cannot be chosen on the form's settings, if it cannot
    /// ([`pipelines::unavailable`]).
    pub fn pipeline_unavailable(&self, id: &str) -> Option<&'static str> {
        super::command::config_from_app(self).ok().and_then(|c| pipelines::unavailable(&c, id))
    }

    /// Open the preview of choosing the highlighted pipeline. A pipeline the form already
    /// follows has nothing to change, and says so; one that is not available says why.
    pub fn open_pipeline_preview(&mut self) {
        let pipeline = self.highlighted_pipeline();
        if let Some(why) = self.pipeline_unavailable(pipeline.id) {
            self.status_message = Some(format!("{} is not available: {why}", pipeline.name));
            return;
        }
        match self.highlighted_changes() {
            Err(e) => self.error_message = Some(e),
            Ok(c) if c.changes.is_empty() && self.pipeline_status().pipeline.as_ref() == Some(&pipeline) => {
                self.status_message = Some(format!("The settings already follow {}", pipeline.name));
            }
            Ok(compared) => self.pipelines.preview = Some(PreviewModal { pipeline, compared, button: 0, scroll: 0, load: None }),
        }
    }

    fn handle_pipeline_preview_key(&mut self, key: KeyEvent) {
        let Some(m) = self.pipelines.preview.as_mut() else { return };
        match key.code {
            KeyCode::Left | KeyCode::Char('h') | KeyCode::BackTab => m.button = 0,
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Tab => m.button = 1,
            KeyCode::Up | KeyCode::Char('k') => m.scroll = m.scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => m.scroll += 1,
            KeyCode::Esc => self.pipelines.preview = None,
            KeyCode::Enter => {
                let Some(m) = self.pipelines.preview.take() else { return };
                if m.button != 0 {
                    return;
                }
                let done = match &m.load {
                    Some(l) => self.apply_load(&l.target, l.open.clone(), l.create.clone()),
                    None => self.choose_pipeline(m.pipeline.id).map(|()| {
                        self.opened(super::custom_pipelines::Opened::BuiltIn(m.pipeline.id));
                    }),
                };
                match done {
                    Ok(()) => self.status_message = Some(format!("Pipeline: {}", m.name())),
                    Err(e) => self.error_message = Some(e),
                }
            }
            _ => {}
        }
    }

    /// Choose pipeline `id`: reset the pages it covers, shown settings and hidden ones, then set
    /// the form to the engine's config for it ([`pipelines::target`]), until the form follows it.
    /// A pipeline [`pipelines::unavailable`] on the form's settings is refused with the reason.
    /// The form is left as it was if it cannot.
    pub fn choose_pipeline(&mut self, id: &str) -> Result<(), String> {
        let facts = self.view_facts();
        let config = super::command::config_from_app(self).map_err(|e| e.to_string())?;
        let name = pipelines::pipeline(id).map_or(id, |p| p.name);
        if let Some(why) = pipelines::unavailable(&config, id) {
            return Err(format!("{name} is not available: {why}"));
        }
        let (stages, _) = pipelines::covers(&config, id, &facts)?;
        let target = pipelines::target(&config, id, &facts)?;
        let trial = self.trial_with(&stages, &target);
        let built = super::command::config_from_app(&trial).map_err(|e| e.to_string())?;
        let left = pipelines::changes(&built, id, &facts)?;
        if !left.is_empty() {
            let names: Vec<&str> = left.iter().map(|c| c.label).collect();
            return Err(format!("{name} cannot be set here: {}", names.join(", ")));
        }
        self.take_form(trial);
        Ok(())
    }

    /// A copy of the form with the pages of `stages` reset, shown settings and hidden ones, then
    /// set to `target`.
    fn trial_with(&self, stages: &[Section], target: &qsmxt_engine::PipelineConfig) -> App {
        let mut trial = self.clone_form();
        for page in stages.iter().filter_map(|s| page_of(*s)) {
            trial.reset_page(page);
        }
        // And the settings out of view (under an option that is off), which would otherwise come
        // back with their old values when it is turned on: the config does not carry them.
        for s in schema::settings().iter().filter(|s| stages.contains(&s.section)) {
            if let Some(field) = super::app::field_of_path(s.path) {
                trial.reset_field(field);
            }
        }
        trial.set_form_from_config(target);
        trial
    }

    /// The form becomes `trial`'s, and the recommendations its settings trigger are offered.
    fn take_form(&mut self, trial: App) {
        self.form = trial.form;
        self.pipeline_state = trial.pipeline_state;
        self.filter_state = trial.filter_state;
        self.pipelines.cached = None;
        // The recommendations its choices trigger, which are not part of it, are offered now.
        self.check_recommendations_after_pipeline();
    }

    /// Set the form to a whole config (a custom pipeline's): every reconstruction page reset, then
    /// set. Refused, with the settings it cannot hold, when the form cannot express it.
    pub(crate) fn load_into_form(&mut self, target: &qsmxt_engine::PipelineConfig) -> Result<(), String> {
        let trial = self.trial_with(&pipelines::STAGES, target);
        let built = super::command::config_from_app(&trial).map_err(|e| e.to_string())?;
        let left = qsmxt_engine::saved_pipeline::differences(&built, target);
        if !left.is_empty() {
            let names: Vec<&str> = left.iter().map(|d| d.label).collect();
            return Err(format!("These settings cannot be set here: {}", names.join(", ")));
        }
        self.take_form(trial);
        Ok(())
    }
}

// ─── Drawing ───

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;

fn muted() -> Style {
    Style::default().fg(Color::DarkGray)
}

/// The changes, under the sub-tab each is on, as current → pipeline value.
fn change_lines(changes: &[Change]) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut section = None;
    let label_w = changes.iter().map(|c| c.label.chars().count()).max().unwrap_or(0) + 2;
    for c in changes {
        if section != Some(c.section) {
            section = Some(c.section);
            lines.push(Line::from(Span::styled(format!("{} › {}", c.section.tab().label(), c.section.label()), muted().add_modifier(Modifier::BOLD))));
        }
        lines.push(Line::from(vec![
            Span::styled(format!("  {:label_w$}", c.label), Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(c.from_text.clone(), Style::default().fg(Color::Gray)),
            Span::styled(" → ", muted()),
            Span::styled(c.to_text.clone(), Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)),
        ]));
    }
    lines
}

/// The pipeline's known gap with the toolbox's own (MEDI's bipolar echo fit), when it has one,
/// then a blank line: shown first with its details and in its preview, so it is read before
/// choosing.
fn note_lines(p: &Pipeline) -> Vec<Line<'static>> {
    p.note.map_or_else(Vec::new, |n| vec![
        Line::from(vec![
            Span::styled("Note: ", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
            Span::raw(n),
        ]),
        Line::from(""),
    ])
}

/// What the comparison says beyond the changes: what is reset, and the recommendations that are
/// not part of the pipeline.
fn summary_lines(c: &Compared) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for a in &c.advice {
        lines.push(Line::from(vec![
            Span::styled("ⓘ ", Style::default().fg(Color::Cyan)),
            Span::styled(format!("Recommended, not part of the pipeline: {a}"), Style::default().fg(Color::Gray)),
        ]));
    }
    lines
}

/// The entry line `line` of the list is, as [`draw`] draws it ([`App::pipeline_list_lines`]).
pub(super) fn list_entry(app: &App, line: usize) -> Option<usize> {
    app.pipeline_list_lines().get(line).copied().flatten()
}

/// The Pipeline tab: the list on the left, styled as the Reconstruction tab's sidebar (headings,
/// a blank line between the groups, the highlighted entry a filled bar, yellow while the list has
/// focus), and the highlighted pipeline's comparison on the right.
pub fn draw(f: &mut Frame, app: &mut App, area: Rect) {
    let block = super::tabs::panel(app);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let width = 40.min(inner.width);
    let cols = Layout::default().direction(Direction::Horizontal)
        .constraints([Constraint::Length(width), Constraint::Min(20)]).split(inner);

    app.refresh_custom(false);
    let status = app.pipeline_status();
    let builtin_open = matches!(app.pipelines.library.open, None | Some(super::custom_pipelines::Opened::BuiltIn(_)));
    let current = status.pipeline.as_ref().map(|p| p.id).filter(|_| builtin_open);
    let config = super::command::config_from_app(app).ok();
    let unavailable = |id: &str| config.as_ref().and_then(|c| pipelines::unavailable(c, id));
    let cursor = app.pipelines.cursor;
    let focused = !app.tab_focus;
    let room = width.saturating_sub(1) as usize;
    let heading = |name: &str| Line::from(Span::styled(format!(" {name}"), super::tabs::sidebar_heading_style()));
    let all = pipelines::pipelines();
    let n = all.len();
    let bar = |text: String, mark: &str, off: bool| {
        let bg = if focused { Color::Yellow } else { Color::Cyan };
        let fg = if off { Color::DarkGray } else { Color::Black };
        let st = Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD);
        let pad = room.saturating_sub(text.chars().count() + mark.chars().count());
        Line::from(vec![Span::styled(text, st), Span::styled(" ".repeat(pad), st), Span::styled(mark.to_string(), st)])
    };
    let headings = if app.design.is_some() { ["DEFAULTS", "TOOLBOX PIPELINES", ""] } else { ["DEFAULTS", "CUSTOM PIPELINES", "TOOLBOX PIPELINES"] };
    let (mut list, mut blank, mut heading_at) = (Vec::new(), true, 0);
    for entry in app.pipeline_list_lines() {
        let Some(c) = entry else {
            // Each gap is a blank line, then a heading.
            if blank { list.push(Line::from("")) } else {
                list.push(heading(headings[heading_at.min(2)]));
                heading_at += 1;
            }
            blank = !blank;
            continue;
        };
        blank = true;
        let (name, mark, off, tag) = if c == n {
            (" About".to_string(), String::new(), false, None)
        } else if c < n {
            let p = &all[c];
            (format!(" {}", p.name), if current == Some(p.id) { " ●".into() } else { String::new() }, unavailable(p.id).is_some(), None)
        } else {
            match app.custom_line(c - n - 1) {
                Some((name, open, tag)) => (format!(" {name}"), if open { " ●".into() } else { String::new() }, false, tag),
                None => continue,
            }
        };
        if c == cursor {
            list.push(bar(format!(" ▸{name}"), &mark, off));
        } else if off {
            list.push(Line::from(Span::styled(format!("  {name}"), muted())));
        } else {
            let mut spans = vec![Span::raw(format!("  {name}"))];
            if let Some(t) = tag {
                spans.push(Span::styled(format!(" {t}"), muted()));
            }
            spans.push(Span::styled(mark, Style::default().fg(Color::Green)));
            list.push(Line::from(spans));
        }
    }
    let side = Rect { width: width.saturating_sub(1), ..cols[0] };
    app.hits.add(Rect { height: (list.len() as u16).min(side.height), ..side }, super::mouse::Hit::Pipelines);
    f.render_widget(Paragraph::new(list), side);
    // The divider, as the sidebar's, meeting the panel's border.
    let buf = f.buffer_mut();
    let x = cols[0].x + width.saturating_sub(1);
    for y in cols[0].y..cols[0].bottom() {
        buf[(x, y)].set_symbol("│").set_fg(Color::DarkGray);
    }
    if buf[(x, area.y)].symbol() == "─" { buf[(x, area.y)].set_symbol("┬"); }
    if buf[(x, area.bottom() - 1)].symbol() == "─" { buf[(x, area.bottom() - 1)].set_symbol("┴"); }

    let pad = Rect { x: cols[1].x + 1, width: cols[1].width.saturating_sub(1), ..cols[1] };
    if let Some(e) = app.highlighted_custom() {
        let right = app.custom_details(&e);
        f.render_widget(Paragraph::new(right).wrap(Wrap { trim: false }), pad);
        return;
    }
    if app.about_highlighted() {
        f.render_widget(Paragraph::new(about_lines()).wrap(Wrap { trim: false }), pad);
        return;
    }
    let p = app.highlighted_pipeline();
    let mut right = vec![Line::from(Span::styled(p.toolbox.unwrap_or(p.name).to_string(), Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)))];
    right.push(Line::from(""));
    right.extend(note_lines(&p));
    if let Some(why) = unavailable(p.id) {
        right.push(Line::from(vec![
            Span::styled("Not available: ", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
            Span::styled(why, Style::default().fg(Color::Gray)),
        ]));
        f.render_widget(Paragraph::new(right).wrap(Wrap { trim: false }), pad);
        return;
    }
    match app.highlighted_changes() {
        Err(e) => right.push(Line::from(Span::styled(e, Style::default().fg(Color::Red)))),
        Ok(c) => {
            if c.changes.is_empty() {
                right.push(Line::from(Span::styled("Your settings already follow it.", Style::default().fg(Color::Green))));
            } else {
                let n = c.changes.len();
                right.push(Line::from(Span::styled(
                    format!("Choosing it changes {n} setting{}:", if n == 1 { "" } else { "s" }), Style::default().add_modifier(Modifier::BOLD))));
                right.extend(change_lines(&c.changes));
            }
            right.push(Line::from(""));
            right.extend(summary_lines(&c));
        }
    }
    f.render_widget(Paragraph::new(right).wrap(Wrap { trim: false }), pad);
}

/// The About page, beside the list.
fn about_lines() -> Vec<Line<'static>> {
    vec![
        Line::from(Span::styled("About toolbox pipelines", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD))),
        Line::from(""),
        Line::from(ABOUT[0]),
        Line::from(Span::styled(ABOUT[1], Style::default().fg(Color::Blue).add_modifier(Modifier::UNDERLINED))),
        Line::from(""),
        Line::from(ABOUT[2]),
    ]
}

/// The preview: every change, what is reset, then Apply / Cancel.
pub fn draw_preview(f: &mut Frame, m: &mut PreviewModal, area: Rect, hits: &super::mouse::Hits) {
    let w = area.width.saturating_sub(8).min(110);
    let mut lines = vec![Line::from("")];
    if m.load.is_none() {
        lines.extend(note_lines(&m.pipeline));
    }
    let what = m.load.as_ref().map_or_else(|| p_name(&m.pipeline), |l| format!("'{}'", l.name));
    lines.extend([
        Line::from(Span::styled(
            format!("Choosing {what} changes these settings:"),
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD))),
        Line::from(""),
    ]);
    lines.extend(change_lines(&m.compared.changes));
    lines.push(Line::from(""));
    lines.extend(summary_lines(&m.compared));
    // Lines as they wrap in the text area.
    let text_w = w.saturating_sub(6).max(10) as usize;
    let body = lines.iter().map(|l| l.width().max(1).div_ceil(text_w) as u16).sum::<u16>();
    let h = (body + 6).min(area.height.saturating_sub(2));
    let popup = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height.saturating_sub(h)) / 2, width: w, height: h };
    f.render_widget(Clear, popup);
    hits.add(popup, super::mouse::Hit::Popup);
    let block = Block::default().borders(Borders::ALL).border_type(BorderType::Plain)
        .border_style(Style::default().fg(Color::Cyan))
        .title(Span::styled(format!(" {} ", m.name()), Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)));
    let inner = block.inner(popup);
    f.render_widget(block, popup);
    let parts = Layout::default().direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1), Constraint::Length(1), Constraint::Length(1)]).split(inner);
    let max_scroll = body.saturating_sub(parts[0].height);
    m.scroll = m.scroll.min(max_scroll);
    let text = Rect { x: parts[0].x + 2, width: parts[0].width.saturating_sub(4), ..parts[0] };
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).scroll((m.scroll, 0)), text);
    let button = |label: String, on: bool| if on {
        Span::styled(format!(" {label} "), Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD))
    } else {
        Span::styled(format!(" {label} "), Style::default().fg(Color::Gray))
    };
    let buttons = Line::from(vec![
        button(format!("Apply {}", m.name()), m.button == 0), Span::raw("    "), button("Cancel".into(), m.button == 1),
    ]).alignment(ratatui::layout::Alignment::Center);
    hits.add_buttons(parts[1], std::slice::from_ref(&buttons));
    f.render_widget(Paragraph::new(buttons), parts[1]);
    f.render_widget(Paragraph::new(Line::from(vec![
        Span::styled("←→", Style::default().fg(Color::Yellow)), Span::styled(" choose   ", muted()),
        Span::styled("Enter", Style::default().fg(Color::Yellow)), Span::styled(" select   ", muted()),
        Span::styled("Esc", Style::default().fg(Color::Yellow)), Span::styled(" close (nothing changes)", muted()),
    ])).alignment(ratatui::layout::Alignment::Center), parts[3]);
}

/// The pipeline's name as the preview's sentence starts.
fn p_name(p: &Pipeline) -> String {
    match p.toolbox {
        Some(t) if p.is_toolbox() => format!("the {} pipeline ({t})", p.name),
        _ => "QSMxT's defaults".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEvent, KeyModifiers};

    fn key(app: &mut App, code: KeyCode) {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn screen(app: &mut App) -> String {
        use ratatui::{backend::TestBackend, Terminal};
        let mut t = Terminal::new(TestBackend::new(140, 42)).unwrap();
        app.prepare_frame();
        t.draw(|f| super::super::ui::draw(f, app)).unwrap();
        let buf = t.backend().buffer();
        (0..buf.area.height)
            .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string())
            .collect::<Vec<_>>().join("\n")
    }

    fn four_echoes() -> App {
        let mut app = App::new_for_trial();
        app.filter_state.num_echoes = "4".into();
        app
    }

    /// Every pipeline can be set on the form's rows, and the form then follows it with no
    /// departures; QSMxT's defaults bring it back.
    #[test]
    fn every_pipeline_applies_through_the_form() {
        for p in pipelines::pipelines() {
            let mut app = four_echoes();
            app.choose_pipeline(p.id).unwrap_or_else(|e| panic!("{}: {e}", p.id));
            let s = app.pipeline_status();
            assert_eq!(s.pipeline.as_ref().map(|x| x.id), Some(p.id), "{}: {}", p.id, s.text());
            assert!(s.departures.is_empty(), "{}: {:?}", p.id, s.departures);
            app.choose_pipeline(pipelines::QSMXT_DEFAULTS).unwrap();
            assert_eq!(app.pipeline_status().text(), "QSMxT defaults", "after {}", p.id);
        }
    }

    /// The recommendations a pipeline's choices trigger are not part of it, but open their
    /// pop-up once it is applied: PDF's iterations under the MEDI toolbox. DECOMPOSE's per-echo
    /// QSM is what its authors ran, so it is part of its pipeline and offers nothing.
    #[test]
    fn applying_offers_the_recommendations_it_does_not_include() {
        let mut app = four_echoes();
        app.check_recommendations();
        app.choose_pipeline("medi-toolbox").unwrap();
        let m = app.rec_modal.as_ref().expect("a recommendation pop-up");
        assert!(m.findings.iter().any(|r| r.setting == "bg_removal.pdf.n_cg"), "{:?}", m.findings);
        assert!(m.rows[0].checked, "it starts ticked");
        assert!(app.refs.modal.is_none() && app.advice.pending.is_empty(), "no reference pipeline pop-up");
        app.rec_modal = None;
        app.choose_pipeline("decompose").unwrap();
        assert!(super::super::command::config_from_app(&app).unwrap().qsm.per_echo, "DECOMPOSE's QSM is per echo");
        assert!(!app.rule_view().iter().any(|r| r.rule == "decompose.qsm-per-echo" && r.departs));
    }

    /// Nothing carries over from a pipeline chosen before, shown or hidden: the form's config is
    /// the same as choosing the pipeline on a fresh form, and QSMxT's defaults are the defaults.
    #[test]
    fn nothing_carries_over_between_pipelines() {
        let config = |app: &App| serde_json::to_value(super::super::command::config_from_app(app).unwrap()).unwrap();
        let fresh = |id: &str| { let mut app = four_echoes(); app.choose_pipeline(id).unwrap(); config(&app) };
        let ids = pipelines::ids();
        let mut app = four_echoes();
        for id in ids.iter().chain(ids.iter().rev()) {
            app.choose_pipeline(id).unwrap();
            assert_eq!(config(&app), fresh(id), "{id}");
        }
        app.choose_pipeline("chi-sep-ilsqr").unwrap();
        app.choose_pipeline(pipelines::QSMXT_DEFAULTS).unwrap();
        assert_eq!(config(&app), config(&four_echoes()), "QSMxT defaults are the defaults");
    }

    /// A value changed on a covered page goes back to the pipeline's; changing a setting after
    /// choosing is a departure; the command says the pipeline and the departure.
    #[test]
    fn departures_show_in_the_header_and_the_command() {
        let mut app = four_echoes();
        app.choose_pipeline("medi-toolbox").unwrap();
        assert!(super::super::command::build_command_string(&app).contains("--pipeline medi-toolbox"));
        *app.field_text_mut("inversion.medi.lambda").expect("MEDI's lambda row") = "500".into();
        assert_eq!(app.pipeline_status().text(), "MEDI toolbox · 1 departure");
        let header = screen(&mut app).lines().nth(1).unwrap_or_default().to_string();
        assert!(header.contains("Pipeline: MEDI toolbox · 1 departure"), "{header}");
        let cmd = super::super::command::build_command_string(&app);
        assert!(cmd.contains("--pipeline medi-toolbox --medi-lambda 500"), "{cmd}");
        app.choose_pipeline("medi-toolbox").unwrap();
        assert_eq!(app.pipeline_status().text(), "MEDI toolbox");
    }

    /// About, at the top of the list above the defaults, says what the toolbox pipelines are;
    /// Enter there copies the link and changes no setting.
    #[test]
    fn about_explains_the_toolbox_pipelines() {
        let mut app = four_echoes();
        let n = pipelines::pipelines().len();
        key(&mut app, KeyCode::Char('2'));
        let text = screen(&mut app);
        assert!(!text.contains("About toolbox pipelines"), "a page to open, not text on the tab");
        let (about, defaults) = (text.find("   About").unwrap(), text.find("DEFAULTS").unwrap());
        assert!(about < defaults, "About is above the defaults:\n{text}");
        assert_eq!(app.pipelines.cursor, 0, "the tab opens on QSMxT's defaults");
        key(&mut app, KeyCode::Up);
        assert!(app.about_highlighted(), "↑ from the defaults reaches About");
        let text = screen(&mut app);
        assert!(text.contains("▸ About") && text.contains("About toolbox pipelines"), "{text}");
        assert!(text.contains("https://qsmxt.github.io/QSM-CI/parity.html") && text.contains("not QSMxT's recommendations")
            && text.contains("QSM-CI measures how closely each matches") && !text.contains("reproduc"), "{text}");
        key(&mut app, KeyCode::Enter);
        assert!(app.pipelines.preview.is_none());
        assert_eq!(app.pipeline_status().text(), "QSMxT defaults");
        assert_eq!(app.clipboard.as_deref(), Some(ABOUT[1]), "Enter copies the link");
        key(&mut app, KeyCode::Down);
        assert_eq!(app.pipelines.cursor, 0, "↓ from About goes to the defaults");
        key(&mut app, KeyCode::End);
        assert_eq!(app.pipelines.cursor, n - 1);
        key(&mut app, KeyCode::Home);
        assert!(app.about_highlighted(), "Home is About");
        key(&mut app, KeyCode::Up);
        assert!(app.tab_focus, "↑ from About goes to the tab bar");
        // The lines for the mouse: About, a blank, DEFAULTS, the defaults; a blank, CUSTOM
        // PIPELINES and New pipeline…; then (with no custom pipelines) the toolboxes.
        let e = |l| list_entry(&app, l);
        assert_eq!((e(0), e(1), e(2), e(3)), (Some(n), None, None, Some(0)));
        assert_eq!((e(4), e(5), e(6)), (None, None, Some(n + 1)));
        assert_eq!((e(7), e(8), e(9)), (None, None, Some(1)));
    }

    /// Decision 194: while orientations are grouped, the HEIDI package's pipeline is greyed out in
    /// the list with the reason beside it, and neither Enter nor choosing it changes anything;
    /// without grouping it is offered as before.
    #[test]
    fn the_heidi_pipeline_is_greyed_out_while_orientations_are_grouped() {
        use ratatui::{backend::TestBackend, Terminal};
        let mut app = four_echoes();
        app.filter_state.orientation_group = "acq".into();
        key(&mut app, KeyCode::Char('2'));
        let heidi = pipelines::pipelines().iter().position(|p| p.id == "heidi").unwrap();
        // Greyed out in the list (not highlighted), as the other entries are not.
        let mut t = Terminal::new(TestBackend::new(140, 42)).unwrap();
        app.prepare_frame();
        t.draw(|f| super::super::ui::draw(f, &mut app)).unwrap();
        let buf = t.backend().buffer();
        // The colour of the list entry `name` (the list is the first 40 columns, one char a cell).
        let fg_of = |name: &str| (0..buf.area.height).find_map(|y| {
            let line: String = (0..40).map(|x| buf[(x, y)].symbol()).collect();
            let at = line.find(name)?;
            Some(buf[(line[..at].chars().count() as u16, y)].fg)
        });
        assert_eq!(fg_of("HEIDI package"), Some(Color::DarkGray), "greyed out");
        assert_ne!(fg_of("MEDI toolbox"), Some(Color::DarkGray), "the others are not");
        app.pipelines.cursor = heidi;
        let text = screen(&mut app);
        assert!(text.contains("Not available: HEIDI doesn't run on multi-orientation data"), "{text}");
        assert!(!text.contains("Choosing it changes"), "{text}");
        key(&mut app, KeyCode::Enter);
        assert!(app.pipelines.preview.is_none(), "no preview");
        assert_eq!(app.status_message.as_deref(), Some("HEIDI package is not available: HEIDI doesn't run on multi-orientation data"));
        assert_eq!(app.choose_pipeline("heidi").unwrap_err(), "HEIDI package is not available: HEIDI doesn't run on multi-orientation data");
        assert!(!super::super::command::config_from_app(&app).unwrap().inversion.heidi.enabled);
        assert_ne!(app.pipeline_status().pipeline.map(|p| p.id), Some("heidi"));
        // Without grouping it is offered.
        app.filter_state.orientation_group.clear();
        let text = screen(&mut app);
        assert!(!text.contains("Not available") && text.contains("Choosing it changes"), "{text}");
        key(&mut app, KeyCode::Enter);
        assert!(app.pipelines.preview.is_some());
    }

    /// A known gap is noted with its details and in the preview (STI Suite's STAR-QSM path: its
    /// own brain mask is not available).
    #[test]
    fn a_known_gap_is_noted_and_previewed() {
        let mut app = four_echoes();
        key(&mut app, KeyCode::Char('2'));
        let star = pipelines::pipelines().iter().position(|p| p.id == "sti-suite-star").expect("STI Suite STAR-QSM");
        // The list's cursor is an index into `pipelines()` (the custom pipelines sit between the
        // defaults and the toolboxes on screen).
        app.pipelines.cursor = star;
        let text = screen(&mut app);
        assert!(text.contains("Note: STI Suite's STAR-QSM path"), "{text}");
        key(&mut app, KeyCode::Enter);
        let text = screen(&mut app);
        assert!(text.contains("Apply STI Suite") && text.contains("Note: STI Suite's STAR-QSM path"), "{text}");
    }

    /// The tab: the list, the comparison, Enter's preview, and Apply.
    #[test]
    fn the_tab_previews_then_applies() {
        let mut app = four_echoes();
        key(&mut app, KeyCode::Char('2'));
        assert_eq!(app.active_tab, super::super::app::TAB_PIPELINE);
        let text = screen(&mut app);
        assert!(text.contains("TOOLBOX PIPELINES") && text.contains("Pipeline: QSMxT defaults") && !text.contains("Note:"), "{text}");
        // MEDI, the first toolbox pipeline (below the custom pipelines on screen).
        app.pipelines.cursor = 1;
        let text = screen(&mut app);
        assert!(text.contains("MEDI toolbox 2024.11.26") && text.contains("Choosing it changes"), "{text}");
        // A pipeline with no known gap has no note (MEDI's bipolar gap closed in QSM.rs#496).
        assert!(!text.contains("Note:"), "{text}");
        key(&mut app, KeyCode::Enter);
        let text = screen(&mut app);
        assert!(text.contains("Apply MEDI toolbox") && !text.contains("Note:"), "{text}");
        assert_eq!(app.pipeline_status().text(), "QSMxT defaults", "nothing changes before Apply");
        key(&mut app, KeyCode::Enter);
        assert!(app.pipelines.preview.is_none());
        assert_eq!(app.pipeline_status().text(), "MEDI toolbox");
        // Esc on a preview changes nothing.
        app.pipelines.cursor = 0;
        key(&mut app, KeyCode::Enter);
        assert!(app.pipelines.preview.is_some());
        key(&mut app, KeyCode::Esc);
        assert_eq!(app.pipeline_status().text(), "MEDI toolbox");
        // P from a settings page comes back here.
        app.check_recommendations();
        let _ = screen(&mut app);
        key(&mut app, KeyCode::Char('3'));
        assert_eq!(app.active_tab, super::super::app::TAB_RECONSTRUCTION, "rec {:?} ref {:?}", app.rec_modal.is_some(), app.refs.modal.is_some());
        key(&mut app, KeyCode::Down);
        key(&mut app, KeyCode::Char('P'));
        assert_eq!(app.active_tab, super::super::app::TAB_PIPELINE);
    }
}

#[cfg(test)]
mod live {
    use super::*;
    use crossterm::event::{KeyEvent, KeyModifiers};

    /// As the event loop runs it (a check and a draw before each key): after Apply the
    /// recommendation the pipeline does not include (PDF's iterations) opens its pop-up, ticked
    /// (`A` applies it), and no reference pipeline pop-up follows it.
    #[test]
    fn keys_after_apply_like_the_event_loop() {
        let mut app = App::new();
        let step = |app: &mut App, code: KeyCode| {
            app.check_recommendations();
            let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 42)).unwrap();
            app.prepare_frame();
            t.draw(|f| super::super::ui::draw(f, app)).unwrap();
            app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
        };
        for k in [KeyCode::Esc, KeyCode::Char('2')] {
            step(&mut app, k);
        }
        // MEDI, the first toolbox pipeline (below the custom pipelines in the list).
        app.pipelines.cursor = 1;
        for k in [KeyCode::Enter, KeyCode::Enter] {
            step(&mut app, k);
        }
        assert_eq!(app.pipeline_status().text(), "MEDI toolbox");
        let m = app.rec_modal.as_ref().expect("Apply offers PDF's iteration count");
        assert!(m.findings.iter().any(|r| r.setting == "bg_removal.pdf.n_cg"), "{:?}", m.findings);
        assert!(m.rows[0].checked, "it starts ticked");
        step(&mut app, KeyCode::Char('a'));
        assert_eq!(super::super::command::config_from_app(&app).unwrap().bg_removal.pdf.n_cg, 300);
        step(&mut app, KeyCode::Char('3'));
        assert!(app.rec_modal.is_none() && app.refs.modal.is_none(), "no reference pipeline pop-up: the pipeline is the authors'");
        assert_eq!(app.active_tab, super::super::app::TAB_RECONSTRUCTION, "a digit after the pop-up switches tab");
    }
}
