//! TUI tasks: the one TUI, started for a particular task with some of its tabs and its own finish
//! action. `qsmxt tui` is the task with every tab, finished by Run (F5); the others are subsets of
//! it, so no screen is drawn twice.
//!
//! - **Run** (`qsmxt tui`): every tab; F5 runs, `q` quits.
//! - **Design a pipeline** (`qsmxt pipelines new --tui`, `qsmxt pipelines edit <name> --tui`): the
//!   Pipeline, Reconstruction and Methods tabs. F5 is Save and exit: a new pipeline is named and
//!   saved to the library, as the Pipeline tab's New pipeline… saves it; an edited one is written
//!   back to its own file. `q` is Discard, asked first when anything changed. A dataset
//!   (`--bids`) is only for planning the Methods tab's graph on its runs. Nothing is saved while
//!   the settings change: the pipeline is written once, by Save and exit.
//!
//! - **Convert** (`qsmxt dicom-convert --tui <dir> [<out>]`, `qsmxt nifti-convert --tui <in>
//!   [<out>]`): the Source, Series (DICOM) or Images (NIfTI), and Subjects & output tabs, on the
//!   same state and screens as the Input tab's DICOM and NIfTI modes ([`crate::convert_task`]). F5
//!   is Convert and exit; `q` quits without converting.
//!
//! A task is a [`Task`]: its tabs (indices into [`crate::app::TAB_NAMES`]), the one it starts on, and how it
//! finishes ([`Finish`]). Tab digits, Tab/Shift-Tab, the tab bar and the mouse go over the task's
//! tabs only, numbered from 1 in their order.

use std::path::PathBuf;

use qsmxt_engine::PipelineConfig;
use qsmxt_io::library::{self, Found, Saved};

#[cfg(test)]
use super::app::TAB_NAMES;
use super::app::{App, Choice, ChoiceModal, TAB_EXECUTION, TAB_IMAGES, TAB_INPUT, TAB_METHODS, TAB_PIPELINE, TAB_RECONSTRUCTION,
    TAB_SERIES, TAB_SOURCE, TAB_SUBJECTS, TAB_VARIANTS};

/// The exit status of a task left without doing its job: a Design task discarded, a Convert task
/// quit before converting. Not 1, so a script or the page can tell it from an error.
pub const EXIT_DISCARDED: i32 = 3;

/// How a task finishes: what F5 does, and what quitting means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finish {
    /// Run the pipeline (or write the SLURM scripts); `q` quits.
    Run,
    /// Save the designed pipeline and exit; `q` discards it.
    SavePipeline,
    /// Convert to BIDS and exit; `q` quits without converting.
    Convert,
}

impl Finish {
    /// What F5 is called in the footer.
    pub fn label(self) -> &'static str {
        match self {
            Finish::Run => "Run",
            Finish::SavePipeline => "Save and exit",
            Finish::Convert => "Convert and exit",
        }
    }

    /// What `q` is called in the footer.
    pub fn quit_label(self) -> &'static str {
        match self {
            Finish::Run | Finish::Convert => "Quit",
            Finish::SavePipeline => "Discard",
        }
    }
}

/// A task: the tabs it shows, in order, the tab it starts on, and how it finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Task {
    /// What the task is called in the page's messages (`tui_state`'s `task`).
    pub id: &'static str,
    pub tabs: &'static [usize],
    pub start: usize,
    pub finish: Finish,
}

impl Task {
    /// `qsmxt tui`: everything.
    pub const RUN: Task = Task {
        id: "run",
        tabs: &[TAB_INPUT, TAB_PIPELINE, TAB_RECONSTRUCTION, TAB_VARIANTS, TAB_EXECUTION, TAB_METHODS],
        start: TAB_INPUT,
        finish: Finish::Run,
    };
    /// `qsmxt pipelines new|edit --tui`: a pipeline's settings, saved by name.
    pub const DESIGN: Task = Task {
        id: "design",
        tabs: &[TAB_PIPELINE, TAB_RECONSTRUCTION, TAB_METHODS],
        start: TAB_PIPELINE,
        finish: Finish::SavePipeline,
    };
    /// `qsmxt dicom-convert --tui`: a DICOM folder to a BIDS dataset.
    pub const CONVERT_DICOM: Task = Task {
        id: "convert-dicom",
        tabs: &[TAB_SOURCE, TAB_SERIES, TAB_SUBJECTS],
        start: TAB_SOURCE,
        finish: Finish::Convert,
    };
    /// `qsmxt nifti-convert --tui`: loose NIfTI images to a BIDS dataset.
    pub const CONVERT_NIFTI: Task = Task {
        id: "convert-nifti",
        tabs: &[TAB_SOURCE, TAB_IMAGES, TAB_SUBJECTS],
        start: TAB_SOURCE,
        finish: Finish::Convert,
    };

    /// Whether the task shows `tab`.
    pub fn has(&self, tab: usize) -> bool {
        self.tabs.contains(&tab)
    }

    /// Where `tab` is in the task's tab bar (its digit less one).
    pub fn position(&self, tab: usize) -> Option<usize> {
        self.tabs.iter().position(|&t| t == tab)
    }

    /// The tab names, in the task's order.
    #[cfg(test)]
    pub fn names(&self) -> Vec<&'static str> {
        self.tabs.iter().map(|&t| TAB_NAMES[t]).collect()
    }
}

impl Default for Task {
    fn default() -> Self {
        Task::RUN
    }
}

/// What a task is started with, from the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskSpec {
    /// `qsmxt tui [DIR]`: with `bids`, the Input tab starts on that BIDS directory.
    Run { bids: Option<PathBuf> },
    /// `qsmxt pipelines new --tui [--bids DIR] [--from PIPELINE]`: a new pipeline, started from
    /// `from` (a built-in id or name, a saved pipeline or a file; QSMxT's defaults if none).
    NewPipeline { bids: Option<PathBuf>, from: Option<String> },
    /// `qsmxt pipelines edit NAME --tui [--bids DIR]`: a saved pipeline (the dataset's copy, the
    /// library's, or a file), written back to its own file.
    EditPipeline { name: String, bids: Option<PathBuf> },
    /// `qsmxt dicom-convert --tui DIR [OUT]`: the folder scanned at once; `subjects` are
    /// `--subject PATIENT=LABEL`s and `subject_map` `--subject-map`'s text, given once the scan
    /// has found the patients.
    ConvertDicom { dir: PathBuf, output: Option<PathBuf>, subjects: Vec<String>, subject_map: Option<String>, keep_uids: bool },
    /// `qsmxt nifti-convert --tui INPUTS... [OUT]`: QSMxT's mapping proposed at once.
    ConvertNifti { inputs: Vec<PathBuf>, output: Option<PathBuf> },
}

/// The pipeline a Design task makes or changes.
#[derive(Debug, Clone)]
pub enum Target {
    /// A new pipeline, started from the pipeline named `from` (as the header shows it); saved
    /// to the library under a name asked for on Save and exit.
    New { from: String },
    /// A saved pipeline, written back to its own file.
    Edit(Box<Saved>),
}

/// A Design task's state.
#[derive(Debug, Clone)]
pub struct Design {
    pub target: Target,
    /// The settings it started with: changed from these, quitting asks first.
    pub start: PipelineConfig,
    /// Where it was saved, once it has been: the task then ends ([`Done::Saved`]).
    pub done: Option<Done>,
}

/// How a Design task ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// Saved as `name`, to `path`.
    Saved { name: String, path: PathBuf },
    Discarded,
}

impl App {
    /// Start `spec`'s task: its tabs, its first tab and, for a Design task, the pipeline on the
    /// form. A pipeline that cannot be opened is an error, before the TUI starts.
    pub fn start_task(&mut self, spec: &TaskSpec) -> Result<(), String> {
        let (target, config, bids) = match spec {
            TaskSpec::Run { bids } => {
                if let Some(dir) = bids {
                    self.form.bids_dir = dir.to_string_lossy().to_string();
                    self.input_mode = super::app::InputMode::Bids;
                }
                return Ok(());
            }
            TaskSpec::NewPipeline { bids, from } => {
                let (name, config) = match from {
                    None => (qsmxt_engine::pipelines::pipeline(qsmxt_engine::pipelines::QSMXT_DEFAULTS)
                        .map_or("QSMxT defaults".to_string(), |p| p.name.to_string()), PipelineConfig::default()),
                    Some(f) => {
                        let found = library::find(f, bids.as_deref()).map_err(|e| e.to_string())?;
                        (found_name(&found), library::config_of(&found).map_err(|e| e.to_string())?)
                    }
                };
                (Target::New { from: name }, config, bids)
            }
            TaskSpec::ConvertDicom { .. } | TaskSpec::ConvertNifti { .. } => return self.start_convert(spec),
            TaskSpec::EditPipeline { name, bids } => match library::find(name, bids.as_deref()).map_err(|e| e.to_string())? {
                Found::BuiltIn(id) => return Err(format!(
                    "'{name}' is a built-in pipeline and cannot be changed. Start a pipeline of your own from it: \
                     qsmxt pipelines new --tui --from {id}")),
                Found::Saved(s) => {
                    let config = s.config.clone();
                    (Target::Edit(s), config, bids)
                }
            },
        };
        self.task = Task::DESIGN;
        self.active_tab = Task::DESIGN.start;
        if let Some(b) = bids {
            self.form.bids_dir = b.to_string_lossy().to_string();
            self.filter_state.maybe_rescan(&self.form.bids_dir.clone());
        }
        self.load_into_form(&config)?;
        let start = super::command::config_from_app(self).map_err(|e| e.to_string())?;
        self.design = Some(Design { target, start, done: None });
        Ok(())
    }

    /// F5: the task's finish action.
    pub fn finish(&mut self) {
        match self.task.finish {
            Finish::Run => self.try_run(),
            Finish::SavePipeline => self.ask_save(),
            Finish::Convert => self.convert_and_exit(),
        }
    }

    /// `q`: quit, or for a Design task with changes, ask whether to discard them.
    pub fn quit(&mut self) {
        match self.task.finish {
            Finish::Run => return self.should_quit = true,
            Finish::Convert => return self.quit_convert(),
            Finish::SavePipeline => {}
        }
        if !self.design_changed() {
            return self.end_design(Done::Discarded);
        }
        self.choice_modal = Some(ChoiceModal::new(Choice::DiscardDesign, "Discard",
            format!("Discard your changes to {}? Nothing is saved.", self.design_name()), &["Discard", "Keep editing"]));
    }

    /// Whether the Design task's settings differ from those it started with.
    pub fn design_changed(&self) -> bool {
        let Some(d) = &self.design else { return false };
        super::command::config_from_app(self).is_ok_and(|c| !qsmxt_engine::saved_pipeline::differences(&d.start, &c).is_empty())
    }

    /// The pipeline being designed, as the header and questions name it.
    pub fn design_name(&self) -> String {
        match self.design.as_ref().map(|d| &d.target) {
            Some(Target::New { .. }) | None => "the new pipeline".into(),
            Some(Target::Edit(s)) => format!("'{}'", s.name()),
        }
    }

    /// The header's name for the pipeline being designed.
    pub fn design_header(&self) -> Option<String> {
        Some(match &self.design.as_ref()?.target {
            Target::New { from } => format!("New pipeline (from {from})"),
            Target::Edit(s) => s.name().to_string(),
        })
    }

    /// The footer of a Design task, in place of the command: where Save and exit writes.
    pub fn design_footer(&self) -> String {
        match self.design.as_ref().map(|d| &d.target) {
            Some(Target::Edit(s)) => format!("F5 saves '{}' to {} and exits; q discards the changes", s.name(), crate::convert_task::shown(&s.path)),
            _ => {
                let dir = self.library_folder().map_or_else(|e| format!("your library ({e})"), |d| crate::convert_task::shown(&d));
                format!("F5 names the new pipeline, saves it to {dir} and exits; q discards it")
            }
        }
    }

    /// Save and exit: a new pipeline asks for its name first; an edited one is written at once.
    fn ask_save(&mut self) {
        match self.design.as_ref().map(|d| &d.target) {
            Some(Target::New { .. }) => {
                self.choice_modal = Some(ChoiceModal::new(Choice::SaveDesign, "Save and exit",
                    "Name the new pipeline. It is saved to your library.".into(), &["Save and exit", "Cancel"]).with_input(""));
            }
            Some(Target::Edit(_)) => {
                if let Err(e) = self.save_design(None) {
                    self.error_message = Some(e);
                }
            }
            None => {}
        }
    }

    /// The answer to Save and exit's name question: save under the name (asked again, with the
    /// reason, if it cannot be), or go back to the settings.
    pub fn answer_save(&mut self, answer: usize, name: String) {
        if answer != 0 {
            return;
        }
        if let Err(e) = self.save_design(Some(name.trim())) {
            self.choice_modal = Some(ChoiceModal::new(Choice::SaveDesign, "Save and exit", e, &["Save and exit", "Cancel"]).with_input(&name));
        }
    }

    /// The answer to Discard's question.
    pub fn answer_discard(&mut self, answer: usize) {
        if answer == 0 {
            self.end_design(Done::Discarded);
        }
    }

    /// Write the designed pipeline, with the same naming and places as the Pipeline tab, and end
    /// the task.
    fn save_design(&mut self, name: Option<&str>) -> Result<(), String> {
        let config = super::command::config_from_app(self).map_err(|e| e.to_string())?;
        let Some(design) = &self.design else { return Ok(()) };
        let saved = match (&design.target, name) {
            (Target::Edit(s), _) => library::update(s, &config).map_err(|e| e.to_string())?,
            (Target::New { .. }, name) => {
                let name = name.unwrap_or_default();
                if name.is_empty() {
                    return Err("Type a name for the new pipeline".into());
                }
                let slug = qsmxt_engine::saved_pipeline::slug(name)?;
                if qsmxt_engine::saved_pipeline::is_reserved(&slug) {
                    return Err(format!("'{name}' is a built-in pipeline's name: choose another"));
                }
                let (s, _) = library::save_in(&self.library_folder()?, name, "", &config, false).map_err(|e| e.to_string())?;
                s
            }
        };
        self.end_design(Done::Saved { name: saved.name().to_string(), path: saved.path });
        Ok(())
    }

    fn end_design(&mut self, done: Done) {
        if let Some(d) = self.design.as_mut() {
            d.done = Some(done);
        }
        self.should_quit = true;
    }

    /// The library folder the Pipeline tab saves to (the one set for a test, else the user's).
    fn library_folder(&self) -> Result<PathBuf, String> {
        match &self.pipelines.library.dir {
            Some(d) => Ok(d.clone()),
            None => library::library_dir().map_err(|e| e.to_string()),
        }
    }
}

fn found_name(found: &Found) -> String {
    match found {
        Found::BuiltIn(id) => qsmxt_engine::pipelines::pipeline(id).map_or(id.to_string(), |p| p.name.to_string()),
        Found::Saved(s) => s.name().to_string(),
    }
}

#[cfg(test)]
#[path = "task_tests.rs"]
mod tests;
