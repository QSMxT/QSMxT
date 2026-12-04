//! The Pipeline tab's custom pipelines: the user's saved pipelines ([`qsmxt_io::library`]) and the
//! one untitled draft, between the defaults and the toolbox pipelines.
//!
//! - **What is open.** The form always has one pipeline open ([`Opened`]): a built-in (QSMxT's
//!   defaults at launch, or one chosen), the draft, or a saved pipeline.
//! - **Editing a built-in** makes the one *Untitled pipeline* draft, at the top of the custom
//!   pipelines. It is not written to the library until it is saved with a name (`s`), and goes
//!   with Discard (`x`). Editing another built-in later replaces it. It survives closing the TUI
//!   through the last session ([`crate::session`]).
//! - **A saved pipeline open** is saved as it is edited, a second after the form stops changing
//!   ([`App::track_pipeline`]), to its own file (the library's or the dataset's copy).
//! - **New pipeline…** asks for a starting point (any pipeline) and a name, then loads it.
//! - **Loading** a custom pipeline (Enter) goes through the same preview → Apply as a built-in:
//!   nothing changes before Apply. The dataset's own settings (orientation groups, custom
//!   derivatives) stay as the form has them: a saved pipeline does not hold them.
//! - **Safety net:** duplicate (`c`), and undo the changes since it was opened (`u`, one level).
//! - Rename (`n`, in place), delete (`x`, asked in the page), export (`e`), import (`i`) and copy to
//!   the dataset (`D`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent};
use qsmxt_engine::pipelines::{self, Change};
use qsmxt_engine::saved_pipeline::{self, DATASET_SETTINGS};
use qsmxt_engine::schema;
use qsmxt_engine::PipelineConfig;
use qsmxt_io::library::{self, Place, Saved};

use super::app::{App, Choice, ChoiceModal};

/// How long the form stays unchanged before an open saved pipeline is written.
const AUTOSAVE: Duration = Duration::from_secs(1);

/// The pipeline the form has open.
#[derive(Debug, Clone, PartialEq)]
pub enum Opened {
    /// A built-in pipeline, by id: read-only, so editing it makes the draft.
    BuiltIn(&'static str),
    /// The untitled draft.
    Draft,
    /// A saved pipeline, by its file.
    Saved(PathBuf),
}

/// The untitled draft: what it started from, and its settings while it is not open.
#[derive(Debug, Clone)]
pub struct Draft {
    /// The built-in it started from, by id.
    pub from: &'static str,
    pub config: PipelineConfig,
    /// The settings when it was started: what Discard and Undo go back to.
    pub start: PipelineConfig,
}

/// What a line typed in the tab is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Naming {
    /// A new pipeline, from built-in or custom pipeline `from` (a cursor of the list).
    New { from: usize },
    /// The draft, saved under a name.
    SaveDraft,
    /// A custom pipeline, renamed (in place, on its line).
    Rename(PathBuf),
    /// A copy of a custom pipeline (or the draft).
    Duplicate(Option<PathBuf>),
    /// A file to write a custom pipeline to.
    Export(PathBuf),
    /// A file to import into the library.
    Import,
}

/// The line being typed.
#[derive(Debug, Clone)]
pub struct NameEditor {
    pub naming: Naming,
    pub text: String,
}

/// What an in-page question about a custom pipeline does with its answer.
#[derive(Debug, Clone)]
pub enum Pending {
    Delete(PathBuf),
    DiscardDraft,
    Undo,
    /// A built-in was edited while the draft holds other edits: Save as… (the draft, first),
    /// Discard (the draft) or Cancel (the edit). The new edits started from `start`, on `from`.
    ReplaceDraft { from: &'static str, start: Box<PipelineConfig> },
    /// F5 with the open saved pipeline's variant holding results made with other settings:
    /// Replace results, Keep both (a new variant) or Cancel.
    VariantConflict,
}

/// The custom pipelines' state.
#[derive(Debug, Default, Clone)]
pub struct Library {
    /// The custom pipelines: the dataset's copies, then the library's.
    pub saved: Vec<Saved>,
    /// The BIDS directory `saved` was read with.
    listed_for: Option<String>,
    pub open: Option<Opened>,
    pub draft: Option<Draft>,
    /// The settings when the open pipeline was opened: what Undo goes back to.
    pub snapshot: Option<PipelineConfig>,
    /// The identity of the settings last loaded or saved (`cache::config_hash`).
    baseline: Option<String>,
    /// When the form first differed from `baseline`.
    changed_at: Option<Instant>,
    pub editor: Option<NameEditor>,
    pub pending: Option<Pending>,
    /// The draft to make of the new edits once the old one is saved ("Save as…" in
    /// [`Pending::ReplaceDraft`]).
    replace_after: Option<Draft>,
    /// The next run replaces the variant's results (`--replace`), or keeps them and runs as this
    /// new variant ("Keep both"): the answers to [`Pending::VariantConflict`].
    pub run_replace: bool,
    pub run_as: Option<String>,
    /// The library folder, when not the user's (tests); the tests of other things see none.
    pub dir: Option<PathBuf>,
}

/// A custom pipeline's entry in the list.
#[derive(Debug, Clone, PartialEq)]
pub enum CustomEntry {
    New,
    Draft,
    Saved(usize),
}

/// The changes loading `target` makes to `current`, as the preview lists them.
pub fn changes(current: &PipelineConfig, target: &PipelineConfig) -> Vec<Change> {
    saved_pipeline::differences(current, target).into_iter().filter_map(|d| {
        let s = schema::setting(d.path)?;
        Some(Change {
            path: s.path, label: s.label, section: s.section,
            from: schema::get(current, d.path).unwrap_or_default(), from_text: d.from,
            to: schema::get(target, d.path).unwrap_or_default(), to_text: d.to,
        })
    }).collect()
}

/// `target` with the dataset's own settings as `current` has them.
pub fn with_dataset_settings(mut target: PipelineConfig, current: &PipelineConfig) -> PipelineConfig {
    for path in DATASET_SETTINGS {
        if let Some(v) = schema::get(current, path) {
            let _ = schema::set(&mut target, path, v);
        }
    }
    target
}

impl App {
    fn library_mut(&mut self) -> &mut Library {
        &mut self.pipelines.library
    }

    /// The library folder: the user's ([`library::library_dir`]), or the one set for a test.
    fn library_dir(&self) -> Result<PathBuf, String> {
        match &self.pipelines.library.dir {
            Some(d) => Ok(d.clone()),
            None if cfg!(test) => Err("no library in tests".into()),
            None => library::library_dir().map_err(|e| e.to_string()),
        }
    }

    /// The custom pipelines, read again when the BIDS directory changed (or `force`).
    pub fn refresh_custom(&mut self, force: bool) {
        let bids = self.form.bids_dir.trim().to_string();
        if !force && self.pipelines.library.listed_for.as_deref() == Some(bids.as_str()) {
            return;
        }
        let mut saved = Vec::new();
        if !bids.is_empty() {
            saved.extend(library::list(&library::dataset_dir(std::path::Path::new(&bids)), Place::Dataset));
        }
        if let Ok(dir) = self.library_dir() {
            saved.extend(library::list(&dir, Place::Library));
        }
        let lib = self.library_mut();
        lib.saved = saved;
        lib.listed_for = Some(bids);
    }

    /// The custom pipeline entries, in the list's order.
    pub fn custom_entries(&self) -> Vec<CustomEntry> {
        // A Design task makes or changes one pipeline: the others are not listed to open.
        if self.design.is_some() {
            return vec![];
        }
        let lib = &self.pipelines.library;
        let mut e = vec![CustomEntry::New];
        if lib.draft.is_some() {
            e.push(CustomEntry::Draft);
        }
        e.extend((0..lib.saved.len()).map(CustomEntry::Saved));
        e
    }

    /// The open saved pipeline, if one is.
    pub fn open_saved(&self) -> Option<&Saved> {
        let lib = &self.pipelines.library;
        match &lib.open {
            Some(Opened::Saved(path)) => lib.saved.iter().find(|s| s.path == *path),
            _ => None,
        }
    }

    /// The name the header shows for the open pipeline: a saved pipeline's, or "Untitled
    /// pipeline"; `None` for a built-in (the header shows the pipeline the settings follow).
    pub fn open_pipeline_name(&self) -> Option<String> {
        match &self.pipelines.library.open {
            Some(Opened::Draft) => Some("Untitled pipeline".into()),
            Some(Opened::Saved(_)) => self.open_saved().map(|s| s.name().to_string()),
            _ => None,
        }
    }

    /// After each key: the draft when a built-in was edited, and an open saved pipeline saved a
    /// second after the form stopped changing (at once with `now`, on the way out).
    pub fn track_pipeline(&mut self, now: bool) {
        // A Design task writes its pipeline once, on Save and exit ([`crate::task`]).
        if self.design.is_some() {
            return;
        }
        if self.pipelines.library.pending.is_some() || self.pipelines.library.replace_after.is_some() {
            return;
        }
        let Ok(config) = super::command::config_from_app(self) else { return };
        let hash = qsmxt_engine::cache::config_hash(&config);
        let lib = &mut self.pipelines.library;
        let open = lib.open.get_or_insert(Opened::BuiltIn(pipelines::QSMXT_DEFAULTS)).clone();
        if lib.baseline.is_none() {
            lib.baseline = Some(hash.clone());
            lib.snapshot = Some(config.clone());
        }
        if let (Opened::Draft, Some(d)) = (&open, lib.draft.as_mut()) {
            d.config = config.clone();
        }
        if lib.baseline.as_deref() == Some(hash.as_str()) {
            lib.changed_at = None;
            return;
        }
        match open {
            Opened::BuiltIn(from) => {
                let start = lib.snapshot.clone().unwrap_or_default();
                if lib.draft.is_some() {
                    // Never replaced silently: the draft holds other edits.
                    self.ask(Pending::ReplaceDraft { from, start: Box::new(start) },
                        "You have an untitled pipeline with unsaved changes. Save the untitled pipeline first?",
                        &["Save as…", "Discard", "Cancel"]);
                    return;
                }
                lib.draft = Some(Draft { from, config, start });
                lib.open = Some(Opened::Draft);
            }
            Opened::Draft => {}
            Opened::Saved(path) => {
                let since = *lib.changed_at.get_or_insert_with(Instant::now);
                if !now && since.elapsed() < AUTOSAVE {
                    return;
                }
                lib.changed_at = None;
                lib.baseline = Some(hash);
                let Some(i) = lib.saved.iter().position(|s| s.path == path) else { return };
                match library::update(&lib.saved[i], &config) {
                    Ok(s) => lib.saved[i] = s,
                    Err(e) => self.error_message = Some(format!("Could not save the pipeline: {e}")),
                }
            }
        }
    }

    /// A pipeline was loaded into the form (Apply): it is open now, and its settings are the
    /// baseline and the snapshot Undo goes back to.
    pub(crate) fn opened(&mut self, open: Opened) {
        let lib = self.library_mut();
        lib.open = Some(open);
        lib.baseline = None;
        lib.snapshot = None;
        lib.changed_at = None;
        lib.run_replace = false;
        lib.run_as = None;
    }

    /// The settings of custom entry `e` (the draft's, or a saved pipeline's), and its name.
    fn custom_config(&self, e: &CustomEntry) -> Option<(String, PipelineConfig)> {
        let lib = &self.pipelines.library;
        match e {
            CustomEntry::New => None,
            CustomEntry::Draft => lib.draft.as_ref().map(|d| ("Untitled pipeline".to_string(), d.config.clone())),
            CustomEntry::Saved(i) => lib.saved.get(*i).map(|s| (s.name().to_string(), s.config.clone())),
        }
    }

    /// Open the preview of loading `target` (named `name`); Apply then opens it as `open`, first
    /// saving it as `create` (a new pipeline's name) when given.
    pub(crate) fn preview_load(&mut self, name: String, target: PipelineConfig, open: Option<Opened>, create: Option<String>) {
        let Ok(current) = super::command::config_from_app(self) else { return };
        let target = with_dataset_settings(target, &current);
        let changes = changes(&current, &target);
        if changes.is_empty() && create.is_none() && open == self.pipelines.library.open {
            self.status_message = Some(format!("{name} is already open"));
            return;
        }
        self.pipelines.preview = Some(super::pipelines_tab::PreviewModal::load(name, changes, target, open, create));
    }

    /// Apply a custom load: set the form to `target`, then open it (saving a new pipeline first).
    pub(crate) fn apply_load(&mut self, target: &PipelineConfig, open: Option<Opened>, create: Option<String>) -> Result<(), String> {
        let open = match create {
            Some(name) => {
                let (s, _) = library::save_in(&self.library_dir()?, &name, "", target, false).map_err(|e| e.to_string())?;
                self.refresh_custom(true);
                Some(Opened::Saved(s.path))
            }
            None => open,
        };
        self.load_into_form(target)?;
        if let Some(o) = open {
            self.opened(o);
        }
        Ok(())
    }

    /// The Pipeline tab's keys on a custom entry. Returns whether the key was one of theirs.
    pub fn handle_custom_key(&mut self, e: CustomEntry, key: KeyEvent) -> bool {
        let saved = |app: &App, i: usize| app.pipelines.library.saved.get(i).cloned();
        let edit = |app: &mut App, naming: Naming, text: String| {
            app.pipelines.library.editor = Some(NameEditor { naming, text });
        };
        match (key.code, &e) {
            (KeyCode::Enter, CustomEntry::New) => self.open_new_pipeline_picker(),
            (KeyCode::Enter, _) => {
                let Some((name, config)) = self.custom_config(&e) else { return true };
                let open = match &e {
                    CustomEntry::Saved(i) => saved(self, *i).map(|s| Opened::Saved(s.path)),
                    _ => Some(Opened::Draft),
                };
                self.preview_load(name, config, open, None);
            }
            (KeyCode::Char('s'), CustomEntry::Draft) => edit(self, Naming::SaveDraft, String::new()),
            (KeyCode::Char('x') | KeyCode::Delete, CustomEntry::Draft) => self.ask(Pending::DiscardDraft,
                "Discard the untitled pipeline? Its settings are not saved anywhere.", &["Discard", "Keep it"]),
            (KeyCode::Char('n'), CustomEntry::Saved(i)) => {
                if let Some(s) = saved(self, *i) { edit(self, Naming::Rename(s.path.clone()), s.name().to_string()) }
            }
            (KeyCode::Char('c'), CustomEntry::Saved(i)) => {
                if let Some(s) = saved(self, *i) { edit(self, Naming::Duplicate(Some(s.path.clone())), format!("{} copy", s.name())) }
            }
            (KeyCode::Char('c'), CustomEntry::Draft) => edit(self, Naming::Duplicate(None), String::new()),
            (KeyCode::Char('x') | KeyCode::Delete, CustomEntry::Saved(i)) => {
                if let Some(s) = saved(self, *i) {
                    let q = format!("Delete the pipeline '{}'? Results made with it keep their own copy of its settings.", s.name());
                    self.ask(Pending::Delete(s.path), &q, &["Delete", "Keep it"]);
                }
            }
            (KeyCode::Char('e'), CustomEntry::Saved(i)) => {
                if let Some(s) = saved(self, *i) { edit(self, Naming::Export(s.path.clone()), format!("{}.toml", s.slug)) }
            }
            (KeyCode::Char('i'), _) => edit(self, Naming::Import, String::new()),
            (KeyCode::Char('D'), CustomEntry::Saved(i)) => {
                if let Some(s) = saved(self, *i) { self.copy_to_dataset(&s) }
            }
            (KeyCode::Char('u'), _) => self.ask(Pending::Undo, "Undo every change since this pipeline was opened?", &["Undo", "Keep them"]),
            _ => return false,
        }
        true
    }

    fn ask(&mut self, pending: Pending, question: &str, buttons: &[&'static str]) {
        self.pipelines.library.pending = Some(pending);
        self.choice_modal = Some(ChoiceModal::new(Choice::CustomPipeline, "Pipeline", question.to_string(), buttons));
    }

    /// The answer to a question about a custom pipeline, by button: for a yes-or-no question the
    /// first does it.
    pub fn answer_custom(&mut self, answer: usize) {
        let Some(pending) = self.pipelines.library.pending.take() else { return };
        match pending {
            Pending::ReplaceDraft { from, start } => return self.answer_replace_draft(answer, from, *start),
            Pending::VariantConflict => return self.answer_variant_conflict(answer),
            _ if answer != 0 => return,
            _ => {}
        }
        match pending {
            Pending::ReplaceDraft { .. } | Pending::VariantConflict => {}
            Pending::Delete(path) => {
                let Some(s) = self.pipelines.library.saved.iter().find(|s| s.path == path).cloned() else { return };
                match library::delete(&s) {
                    Ok(()) => {
                        // The form keeps its settings, now as the draft.
                        if self.pipelines.library.open == Some(Opened::Saved(path)) {
                            let config = super::command::config_from_app(self).unwrap_or_default();
                            self.pipelines.library.draft = Some(Draft { from: pipelines::QSMXT_DEFAULTS, start: config.clone(), config });
                            self.pipelines.library.open = Some(Opened::Draft);
                        }
                        self.refresh_custom(true);
                        self.status_message = Some(format!("Deleted '{}'", s.name()));
                    }
                    Err(e) => self.error_message = Some(e.to_string()),
                }
            }
            Pending::DiscardDraft => {
                let Some(d) = self.pipelines.library.draft.take() else { return };
                if self.pipelines.library.open == Some(Opened::Draft) {
                    if let Err(e) = self.load_into_form(&d.start) {
                        self.error_message = Some(e);
                    }
                    self.opened(Opened::BuiltIn(d.from));
                }
                self.status_message = Some("Untitled pipeline discarded".into());
            }
            Pending::Undo => {
                let Some(snapshot) = self.pipelines.library.snapshot.clone() else { return };
                match self.load_into_form(&snapshot) {
                    Ok(()) => self.status_message = Some("Changes since it was opened undone".into()),
                    Err(e) => self.error_message = Some(e),
                }
            }
        }
    }

    /// Save as… (the draft, with a name typed on the Pipeline tab; then the new edits are the
    /// draft), Discard (the draft; the new edits are the draft) or Cancel (the edit: back to the
    /// built-in's settings).
    fn answer_replace_draft(&mut self, answer: usize, from: &'static str, start: PipelineConfig) {
        let config = super::command::config_from_app(self).unwrap_or_default();
        let new = Draft { from, config, start: start.clone() };
        match answer {
            0 => {
                self.pipelines.library.replace_after = Some(new);
                self.active_tab = super::app::TAB_PIPELINE;
                self.tab_focus = false;
                let k = self.custom_entries().iter().position(|e| *e == CustomEntry::Draft).unwrap_or(0);
                self.pipelines.cursor = pipelines::pipelines().len() + 1 + k;
                self.pipelines.library.editor = Some(NameEditor { naming: Naming::SaveDraft, text: String::new() });
            }
            1 => {
                let lib = &mut self.pipelines.library;
                lib.draft = Some(new);
                lib.open = Some(Opened::Draft);
                self.status_message = Some("The earlier untitled pipeline was discarded".into());
            }
            _ => {
                if let Err(e) = self.load_into_form(&start) {
                    self.error_message = Some(e);
                }
            }
        }
    }

    /// F5 with a saved pipeline open whose variant holds results made with other settings: the
    /// in-page question, or `false` when there is nothing to ask (no saved pipeline open, a new
    /// variant, the same settings, or already answered).
    pub fn ask_variant_conflict(&mut self) -> bool {
        let lib = &self.pipelines.library;
        if lib.run_replace || lib.run_as.is_some() {
            return false;
        }
        let Some(name) = self.open_saved().map(|s| s.name().to_string()) else { return false };
        let base = if self.form.output_dir.trim().is_empty() { &self.form.bids_dir } else { &self.form.output_dir };
        let base = qsmxt_io::home::expand_tilde(base.trim());
        let (Ok(variant), Ok(config)) = (qsmxt_io::variants::Variant::new(&name), super::command::run_config(self)) else { return false };
        let Some(differs) = qsmxt_io::variants::conflict(&base, &variant, &config) else { return false };
        let what = if differs.is_empty() { String::new() } else { format!(" ({differs})") };
        self.ask(Pending::VariantConflict,
            &format!("{name}'s results were made with different settings{what}."),
            &["Replace results", "Keep both", "Cancel"]);
        true
    }

    /// Replace results (run with `--replace`), Keep both (run as the next free "<name> (n)"
    /// variant, from the same saved pipeline) or Cancel.
    fn answer_variant_conflict(&mut self, answer: usize) {
        let Some(name) = self.open_saved().map(|s| s.name().to_string()) else { return };
        match answer {
            0 => self.pipelines.library.run_replace = true,
            1 => {
                let base = if self.form.output_dir.trim().is_empty() { &self.form.bids_dir } else { &self.form.output_dir };
                match qsmxt_io::variants::next_free(&qsmxt_io::home::expand_tilde(base.trim()), &name) {
                    Ok(v) => self.pipelines.library.run_as = Some(v.name),
                    Err(e) => return self.error_message = Some(e.to_string()),
                }
            }
            _ => return,
        }
        self.try_run();
    }

    fn copy_to_dataset(&mut self, s: &Saved) {
        let bids = self.form.bids_dir.trim().to_string();
        if bids.is_empty() {
            self.error_message = Some("Set the BIDS directory on the Input tab first".into());
            return;
        }
        let path = library::dataset_dir(std::path::Path::new(&bids)).join(format!("{}.toml", s.slug));
        match library::export_saved(s, &path) {
            Ok(()) => {
                self.status_message = Some(format!("Copied to {}", path.display()));
                self.refresh_custom(true);
            }
            Err(e) => self.error_message = Some(e.to_string()),
        }
    }

    /// The starting-point list for New pipeline…: every built-in, then every custom pipeline.
    pub(crate) fn open_new_pipeline_picker(&mut self) {
        let mut options: Vec<String> = pipelines::pipelines().iter().map(|p| p.name.to_string()).collect();
        options.extend(self.pipelines.library.saved.iter().map(|s| s.name().to_string()));
        let help = vec![String::new(); options.len()];
        self.algo_modal = Some(super::app::AlgoModal {
            target: super::app::AlgoModalTarget::NewPipelineFrom, title: "Start the new pipeline from".into(),
            options, help, cursor: 0, offset: Default::default(),
        });
    }

    /// The starting point chosen: ask for the name.
    pub(crate) fn new_pipeline_from(&mut self, from: usize) {
        self.pipelines.library.editor = Some(NameEditor { naming: Naming::New { from }, text: String::new() });
    }

    /// Keys while a name or path is typed: Enter uses it, Esc leaves it.
    pub fn handle_name_key(&mut self, key: KeyEvent) {
        let Some(ed) = self.pipelines.library.editor.as_mut() else { return };
        match key.code {
            KeyCode::Esc => {
                self.pipelines.library.editor = None;
                // Leaving Save as… of the question about the draft is its Cancel: the edit goes.
                if let Some(d) = self.pipelines.library.replace_after.take() {
                    if let Err(e) = self.load_into_form(&d.start) {
                        self.error_message = Some(e);
                    }
                }
            }
            KeyCode::Enter => {
                let ed = self.pipelines.library.editor.take().expect("checked above");
                if let Err(e) = self.use_name(ed.naming.clone(), ed.text.trim()) {
                    self.error_message = Some(e);
                    self.pipelines.library.editor = Some(ed);
                }
            }
            KeyCode::Backspace => { ed.text.pop(); }
            KeyCode::Char(c) => ed.text.push(c),
            _ => {}
        }
    }

    pub(crate) fn use_name(&mut self, naming: Naming, text: &str) -> Result<(), String> {
        if text.is_empty() {
            return Err("Type a name first (Esc leaves it)".into());
        }
        let find = |app: &App, path: &PathBuf| app.pipelines.library.saved.iter().find(|s| s.path == *path).cloned()
            .ok_or_else(|| "That pipeline is gone".to_string());
        let e = |e: qsmxt_io::error::QsmxtError| e.to_string();
        match naming {
            Naming::New { from } => {
                let n = pipelines::pipelines().len();
                let config = if from < n {
                    pipelines::target(&PipelineConfig::default(), pipelines::pipelines()[from].id, &self.view_facts())?
                } else {
                    self.pipelines.library.saved.get(from - n).map(|s| s.config.clone()).ok_or("That pipeline is gone")?
                };
                let slug = saved_pipeline::slug(text)?;
                if saved_pipeline::is_reserved(&slug) || self.pipelines.library.saved.iter().any(|s| s.slug == slug) {
                    return Err(format!("A pipeline called '{text}' already exists: choose another name"));
                }
                self.preview_load(text.to_string(), config, None, Some(text.to_string()));
            }
            Naming::SaveDraft => {
                let Some(d) = self.pipelines.library.draft.clone() else { return Ok(()) };
                let (s, _) = library::save_in(&self.library_dir()?, text, "", &d.config, false).map_err(e)?;
                self.pipelines.library.draft = None;
                if let Some(new) = self.pipelines.library.replace_after.take() {
                    // The question about the draft: saved, the new edits are the draft now.
                    self.pipelines.library.draft = Some(new);
                    self.pipelines.library.open = Some(Opened::Draft);
                } else if self.pipelines.library.open == Some(Opened::Draft) {
                    self.pipelines.library.open = Some(Opened::Saved(s.path.clone()));
                }
                self.refresh_custom(true);
                self.status_message = Some(format!("Saved as '{}'", s.name()));
            }
            Naming::Rename(path) => {
                let s = library::rename_saved(&find(self, &path)?, text).map_err(e)?;
                if self.pipelines.library.open == Some(Opened::Saved(path)) {
                    self.pipelines.library.open = Some(Opened::Saved(s.path.clone()));
                }
                self.refresh_custom(true);
            }
            Naming::Duplicate(path) => {
                let config = match path {
                    Some(p) => find(self, &p)?.config,
                    None => self.pipelines.library.draft.as_ref().map(|d| d.config.clone()).unwrap_or_default(),
                };
                let (s, _) = library::save_in(&self.library_dir()?, text, "", &config, false).map_err(e)?;
                self.refresh_custom(true);
                self.status_message = Some(format!("Duplicated as '{}'", s.name()));
            }
            Naming::Export(path) => {
                let file = qsmxt_io::home::expand_tilde(text);
                library::export_saved(&find(self, &path)?, &file).map_err(e)?;
                self.status_message = Some(format!("Wrote {}", file.display()));
            }
            Naming::Import => {
                let (s, dropped) = library::import_in(&self.library_dir()?, &qsmxt_io::home::expand_tilde(text), None, false).map_err(e)?;
                self.refresh_custom(true);
                let left = if dropped.is_empty() { String::new() } else { format!(" (left out, as they belong to a dataset: {})", dropped.join(", ")) };
                self.status_message = Some(format!("Imported '{}'{left}", s.name()));
            }
        }
        Ok(())
    }
}

// ─── Drawing ───

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

impl App {
    /// Custom entry `k`'s line in the list: its name (the text being typed, when it is renamed),
    /// whether it is open, and its tag ("dataset").
    pub fn custom_line(&self, k: usize) -> Option<(String, bool, Option<&'static str>)> {
        let lib = &self.pipelines.library;
        Some(match self.custom_entries().get(k)? {
            CustomEntry::New => match &lib.editor {
                Some(NameEditor { naming: Naming::New { .. }, text }) => (format!("Name: {text}▏"), false, None),
                _ => ("+ New pipeline…".into(), false, None),
            },
            CustomEntry::Draft => ("Untitled pipeline".into(), lib.open == Some(Opened::Draft), None),
            CustomEntry::Saved(i) => {
                let s = &lib.saved[*i];
                let name = match &lib.editor {
                    Some(NameEditor { naming: Naming::Rename(p), text }) if *p == s.path => format!("{text}▏"),
                    _ => s.name().to_string(),
                };
                (name, lib.open == Some(Opened::Saved(s.path.clone())), (s.place == Place::Dataset).then_some("dataset"))
            }
        })
    }

    /// The pane beside the list for custom entry `e`: what it is, how it differs from QSMxT's
    /// defaults, and its keys; or the line being typed.
    pub fn custom_details(&self, e: &CustomEntry) -> Vec<Line<'static>> {
        let title = |t: String| Line::from(Span::styled(t, Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)));
        let muted = Style::default().fg(Color::DarkGray);
        let lib = &self.pipelines.library;
        let mut lines = Vec::new();
        if let Some(ed) = &lib.editor {
            let prompt = match &ed.naming {
                Naming::New { .. } => "Name of the new pipeline",
                Naming::SaveDraft => "Save the untitled pipeline as",
                Naming::Rename(_) => "New name",
                Naming::Duplicate(_) => "Name of the copy",
                Naming::Export(_) => "File to write",
                Naming::Import => "Pipeline file to import",
            };
            lines.extend([title(prompt.into()), Line::from(""), Line::from(format!("{}▏", ed.text)), Line::from(""),
                Line::from(Span::styled("Enter to confirm, Esc to leave it", muted))]);
            return lines;
        }
        let (name, config) = match e {
            CustomEntry::New => {
                lines.extend([title("New pipeline".into()), Line::from(""),
                    Line::from("Start a pipeline of your own from QSMxT's defaults or any other pipeline, and give it a name. \
                                From then on it is saved as you change its settings.")]);
                return lines;
            }
            _ => match self.custom_config(e) { Some(x) => x, None => return lines },
        };
        lines.push(title(name));
        match e {
            CustomEntry::Draft => {
                let from = lib.draft.as_ref().and_then(|d| pipelines::pipeline(d.from)).map_or("", |p| p.name);
                lines.push(Line::from(Span::styled(format!("Not saved · started from {from}"), Style::default().fg(Color::Yellow))));
            }
            CustomEntry::Saved(i) => {
                let s = &lib.saved[*i];
                if !s.header.description.is_empty() {
                    lines.push(Line::from(s.header.description.clone()));
                }
                lines.push(Line::from(Span::styled(s.path.display().to_string(), muted)));
            }
            CustomEntry::New => {}
        }
        lines.push(Line::from(""));
        let d = saved_pipeline::differences(&PipelineConfig::default(), &config);
        lines.push(Line::from(Span::styled(match d.len() {
            0 => "The same settings as QSMxT's defaults".to_string(),
            1 => "1 setting differs from QSMxT's defaults:".to_string(),
            k => format!("{k} settings differ from QSMxT's defaults:"),
        }, Style::default().add_modifier(Modifier::BOLD))));
        for x in d {
            lines.push(Line::from(vec![Span::raw(format!("  {}  ", x.label)), Span::styled(x.from, muted),
                Span::styled(" → ", muted), Span::styled(x.to, Style::default().fg(Color::Green))]));
        }
        lines.push(Line::from(""));
        let keys = match e {
            CustomEntry::Draft => "Enter open · s save as… · c duplicate · x discard · u undo changes since opened",
            _ => "Enter open · n rename · c duplicate · x delete · e export · i import · D copy to dataset · u undo changes since opened",
        };
        lines.push(Line::from(Span::styled(keys, muted)));
        lines
    }
}

#[cfg(test)]
mod tests;
