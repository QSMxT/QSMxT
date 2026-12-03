//! The link between the running TUI and its page (the browser build's, or `qsmxt web`'s): the
//! page changes the open TUI's settings, and the TUI tells the page what it has chosen.
//!
//! **Page → TUI.** The page queues messages, each a JSON object; the TUI takes them without
//! waiting, every pass of its event loop (`qsmxt.page_command`, `qsmxt-browser-host`), and applies
//! each to the form as if the user had made the change there: what follows from it (the BIDS
//! filters of a new BIDS directory, the recommendation pop-ups) follows the same way. A message may
//! hold several of these keys; they are applied in this order, whatever order they are written in:
//!
//! - `"set": {"bids_dir": …, "output_dir": …, "config_file": …}`: the Input tab's fields (`null`
//!   clears one). Setting the BIDS directory switches the input to BIDS, as a finished download or
//!   conversion does.
//! - `"input_mode": "bids" | "nifti" | "dicom" | "example"`.
//! - `"load_config": "<path>"`: the settings of that TOML file, set on the form's rows.
//! - `"save_config": "<path>"`: the form's settings written to that TOML file (as `--config`
//!   reads it).
//! - `"load_pipeline": "<name>"`: a pipeline's settings on the form, as `--pipeline` names it (a
//!   built-in id or name, a saved pipeline in the BIDS directory's `code/qsmxt/pipelines/` or the
//!   library, or a file).
//! - `"include": ["<run key or pattern>", …]` (or `null`): the Input tab's run filter, exactly
//!   those runs (as `--include`), or every run.
//! - `"flags": ["--qsm-algorithm", "rts", "--do-r2starmap"]`: `qsmxt run`'s settings flags, as
//!   the command line applies them (`--flag=value` works too), set on the form's rows.
//! - `"set_mask": "<section>"`, a list of sections, or `{"sections": [...], "combine": "or" |
//!   "and", "refine": [...]}`: the mask recipe, in `--mask`, `--mask-combine` and `--mask-refine`'s
//!   grammar (`phase-quality,threshold:otsu,erode:1`).
//! - `"tab": "input" | "pipeline" | "reconstruction" | "variants" | "execution" | "methods"`.
//! - `"section": "masking"`: a Reconstruction section (its name in the sidebar), opened with focus
//!   on its settings.
//! - `"run": true`: start the run, as the TUI's own Run (F5) would, refused for the same reasons.
//! - `"new_pipeline": true`: the Pipeline tab's New pipeline… (its starting points, then a name).
//! - `"save_draft": "<name>"`: the untitled draft saved to the library under that name.
//! - `"discard_draft": true`: the untitled draft discarded (the page asks first).
//! - `"convert": {"from": "nifti" | "dicom", "inputs": ["<path>", …], "output": "<path>"}`: the
//!   Input tab in that conversion mode, with those images or folders (NIfTI files or folders of
//!   them; DICOM folders) and that output (none: next to the inputs), scanned at once, with the
//!   focus on what QSMxT found.
//!
//! The page's look and mask viewer ([`crate::look`], [`crate::mask_viewer`]) have four more,
//! applied first (`theme`, `viewer`) and last, and not echoed in the footer:
//!
//! - `"theme": {"background", "surface", "border", "text", "muted", "accent", "success",
//!   "warning", "danger"}`: the page's colour tokens, each `#rrggbb`; the TUI is drawn in them.
//! - `"page_runs": true`: the page runs what the TUI starts (Run, F5): the TUI sends
//!   `tui_run_started` with `in_page` and the command's `args`, and leaves, rather than running
//!   it in its own process.
//! - `"viewer": true | false | {"live": bool, "busy": bool, "preview": true}`: the page has (or no
//!   longer has) a mask viewer; live preview on or off; a preview is under way; preview now (as the Preview mask button).
//! - `"mask_stats": {"voxels", "volume_ml", "pieces", "holes", "threshold", "key", "edited",
//!   "run"}`: what the last preview found (of which run), shown on the Masking section.
//! - `"mask_error": "…"`: why the last preview failed, shown in the footer.
//! - `"previews": true | false`: the page can show images: the TUI sends `tui_preview` for the
//!   NIfTI image in focus.
//!
//! The footer says what the page changed, and a value that cannot be applied is an error there,
//! the rest of the message still applied. A key this TUI does not know (from a newer page) is
//! ignored quietly, logged at debug level: the footer is for what the user did. The page sends
//! only what `tui_state`'s `capabilities` lists.
//!
//! **TUI → page.** Events through `qsmxt.event`, as `qsmxt run`'s are ([`qsmxt_io::events`]):
//! - `tui_state`, when any of these change (and once at the start): `tab`, `input_mode`,
//!   `bids_dir`, `output_dir`, `config_file`, in the names above; `pipeline_open` (the pipeline the
//!   form has open: `{"kind": "builtin", "id"}`, `{"kind": "draft"}` or `{"kind": "saved", "slug",
//!   "name", "place"}`); `draft` (the untitled draft, `{"from", "from_name"}`, or null); and
//!   `capabilities`: the
//!   messages this TUI takes ([`CAPABILITIES`]), so a page sends a newer one only to a TUI that
//!   knows it.
//! - `tui_run_started`, when the TUI hands over to the run: `bids_dir`, `output_dir`, `command`.
//! - `tui_cursor`, once the page has sent its look, when the pointer over the TUI should change:
//!   `cursor` is `pointer` (a click acts there), `text` (a field to type in) or `default`.
//! - `tui_mask`, once the page has a viewer, when the mask's settings, the Masking section's focus
//!   or the viewer's state change ([`crate::mask_viewer::event`]): `focus`, `live`, `request`
//!   (bumped by the Preview mask button), `bids_dir`, `config_file`, `mask`, `combine`, `refine` (the recipe in
//!   `--mask`, `--mask-combine` and `--mask-refine`'s grammar), `key` (a fingerprint of the mask's
//!   settings, echoed in `mask_stats`), `config` (the whole configuration), or `error`, and
//!   `include`/`exclude` (the runs selected, as `--include`/`--exclude` patterns, or null).
//! - `tui_pipelines`, at the start and whenever the saved pipelines change: `library` (the
//!   folder) and `pipelines`, each `slug`, `name`, `description`, `modified` and `place`
//!   (`library` or `dataset`, the BIDS directory's).
//! - `tui_preview`, once the page has said it shows previews, when the image in focus in the
//!   NIfTI conversion changes: `magnitude` and `phase` (the paths of that scan's echo, or null)
//!   and `label`.

use std::path::Path;

use serde_json::{json, Map, Value};

use crate::app::{App, InputMode, Page, TAB_NAMES, TAB_PIPELINE, TAB_RECONSTRUCTION};
use crate::mask_viewer::{MaskStats, ViewerSet};

/// Whether the TUI opens its "Did you know?" tip and the announcements on its own at launch. Not in
/// the browser build, where the page is the front door; `?` and `n` still show them there.
pub(crate) fn launch_pop_ups() -> bool {
    !qsmxt_io::page::linked()
}

/// One change a message asks for, in the order they are applied.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Change {
    Theme(crate::look::Theme),
    PageRuns(bool),
    Viewer(ViewerSet),
    Set(Field, String),
    InputMode(InputMode),
    LoadConfig(String),
    SaveConfig(String),
    LoadPipeline(String),
    Flags(Vec<String>),
    SetMask(MaskSpec),
    Tab(usize),
    /// The Input tab's run filter: exactly these runs (`--include` patterns), or every run.
    Include(Option<Vec<String>>),
    Section(Page),
    Run,
    MaskStats(MaskStats),
    MaskError(String),
    Previews(bool),
    Convert(ConvertSpec),
    /// The Pipeline tab's New pipeline…: its starting-point list, then a name.
    NewPipeline,
    /// The untitled draft, saved under a name.
    SaveDraft(String),
    /// The untitled draft, discarded (the page has asked).
    DiscardDraft,
}

/// A conversion the page asks for: from NIfTI or DICOM, the inputs, and where to write.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ConvertSpec {
    pub from: InputMode,
    pub inputs: Vec<String>,
    pub output: Option<String>,
}

fn convert_spec(v: &Value) -> Result<ConvertSpec, String> {
    let o = v.as_object().ok_or("convert: give {\"from\", \"inputs\", \"output\"}")?;
    let from = match o.get("from").and_then(Value::as_str) {
        Some("nifti") => InputMode::NIfTI,
        Some("dicom") => InputMode::DicomToBids,
        _ => return Err("convert.from: nifti or dicom".into()),
    };
    let inputs = o.get("inputs").and_then(strings).filter(|i| !i.is_empty()).ok_or("convert.inputs: a list of paths")?;
    if inputs.iter().any(|i| i.contains(';')) {
        return Err("convert.inputs: a path with ; in it cannot be given".into());
    }
    let output = match o.get("output") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        _ => return Err("convert.output: a path".into()),
    };
    Ok(ConvertSpec { from, inputs, output })
}

/// A text field of the Input tab that the page can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    BidsDir,
    OutputDir,
    ConfigFile,
}

impl Field {
    const ALL: [(&'static str, Field, &'static str); 3] = [
        ("bids_dir", Field::BidsDir, "BIDS directory"),
        ("output_dir", Field::OutputDir, "output directory"),
        ("config_file", Field::ConfigFile, "config file"),
    ];

    fn label(self) -> &'static str {
        Self::ALL.iter().find(|(_, f, _)| *f == self).map_or("", |(_, _, l)| l)
    }
}

/// A mask recipe from the page: the `--mask` sections, and `--mask-combine` and `--mask-refine`.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct MaskSpec {
    pub sections: Vec<String>,
    pub combine: Option<String>,
    pub refine: Option<Vec<String>>,
}

/// A message read: its changes in order, the keys not known, and the values that were not usable.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Message {
    pub changes: Vec<Change>,
    pub unknown: Vec<String>,
    pub errors: Vec<String>,
}

const INPUT_MODES: [(&str, InputMode); 4] =
    [("bids", InputMode::Bids), ("nifti", InputMode::NIfTI), ("dicom", InputMode::DicomToBids), ("example", InputMode::Example)];

fn mode_name(mode: InputMode) -> &'static str {
    INPUT_MODES.iter().find(|(_, m)| *m == mode).map_or("bids", |(n, _)| n)
}

fn strings(v: &Value) -> Option<Vec<String>> {
    match v {
        Value::String(s) => Some(vec![s.clone()]),
        Value::Array(xs) => xs.iter().map(|x| x.as_str().map(str::to_string)).collect(),
        _ => None,
    }
}

fn mask_spec(v: &Value) -> Result<MaskSpec, String> {
    let bad = || "set_mask: give a section, a list of them, or {\"sections\", \"combine\", \"refine\"}".to_string();
    if let Some(sections) = strings(v) {
        return Ok(MaskSpec { sections, ..Default::default() });
    }
    let o = v.as_object().ok_or_else(bad)?;
    if let Some(k) = o.keys().find(|k| !["sections", "combine", "refine"].contains(&k.as_str())) {
        return Err(format!("set_mask: unknown key {k}"));
    }
    Ok(MaskSpec {
        sections: o.get("sections").map(|s| strings(s).ok_or_else(bad)).transpose()?.unwrap_or_default(),
        combine: o.get("combine").map(|c| c.as_str().map(str::to_string).ok_or_else(bad)).transpose()?,
        refine: o.get("refine").map(|r| strings(r).ok_or_else(bad)).transpose()?,
    })
}

/// Read a message from the page.
pub(crate) fn parse(text: &str) -> Result<Message, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("unreadable message from the page: {e}"))?;
    let Value::Object(o) = value else { return Err("a message from the page is a JSON object".into()) };
    let mut m = Message { unknown: o.keys().filter(|k| !CAPABILITIES.contains(&k.as_str())).cloned().collect(), ..Default::default() };
    if let Some(v) = o.get("theme") {
        match crate::look::theme(v) {
            Ok(t) => m.changes.push(Change::Theme(t)),
            Err(e) => m.errors.push(e),
        }
    }
    if let Some(v) = o.get("page_runs") {
        match v.as_bool() {
            Some(b) => m.changes.push(Change::PageRuns(b)),
            None => m.errors.push("page_runs: true or false".into()),
        }
    }
    if let Some(v) = o.get("viewer") {
        match crate::mask_viewer::viewer_set(v) {
            Ok(set) => m.changes.push(Change::Viewer(set)),
            Err(e) => m.errors.push(e),
        }
    }
    if let Some(set) = o.get("set") {
        match set.as_object() {
            Some(fields) => {
                for (key, v) in fields {
                    let Some((_, field, label)) = Field::ALL.iter().find(|(k, _, _)| k == key) else {
                        m.unknown.push(format!("set.{key}"));
                        continue;
                    };
                    match v {
                        Value::String(s) => m.changes.push(Change::Set(*field, s.clone())),
                        Value::Null => m.changes.push(Change::Set(*field, String::new())),
                        _ => m.errors.push(format!("set.{key}: the {label} is a string")),
                    }
                }
            }
            None => m.errors.push("set: give an object of fields".into()),
        }
    }
    if let Some(v) = o.get("input_mode") {
        match INPUT_MODES.iter().find(|(n, _)| v.as_str() == Some(n)) {
            Some((_, mode)) => m.changes.push(Change::InputMode(*mode)),
            None => m.errors.push(format!("input_mode {v}: not one of bids, nifti, dicom, example")),
        }
    }
    if let Some(v) = o.get("load_config") {
        match v.as_str() {
            Some(path) => m.changes.push(Change::LoadConfig(path.to_string())),
            None => m.errors.push("load_config: give the settings file's path".into()),
        }
    }
    if let Some(v) = o.get("load_pipeline") {
        match v.as_str() {
            Some(name) => m.changes.push(Change::LoadPipeline(name.to_string())),
            None => m.errors.push("load_pipeline: give the pipeline's name".into()),
        }
    }
    if let Some(v) = o.get("save_config") {
        match v.as_str() {
            Some(path) => m.changes.push(Change::SaveConfig(path.to_string())),
            None => m.errors.push("save_config: give the path to write the settings to".into()),
        }
    }
    if let Some(v) = o.get("flags") {
        match strings(v) {
            Some(words) => m.changes.push(Change::Flags(words)),
            None => m.errors.push("flags: give a list of qsmxt run's flags and their values".into()),
        }
    }
    if let Some(v) = o.get("set_mask") {
        match mask_spec(v) {
            Ok(spec) => m.changes.push(Change::SetMask(spec)),
            Err(e) => m.errors.push(e),
        }
    }
    if let Some(v) = o.get("include") {
        match v {
            Value::Null => m.changes.push(Change::Include(None)),
            Value::Array(a) if a.iter().all(Value::is_string) => m.changes.push(Change::Include(Some(a.iter().filter_map(|x| x.as_str().map(String::from)).collect()))),
            _ => m.errors.push("include: give a list of runs (--include patterns), or null".into()),
        }
    }
    parse_actions(&o, &mut m);
    Ok(m)
}

/// The rest of a page message: where the TUI shows, what it does, what the page reports back.
fn parse_actions(o: &Map<String, Value>, m: &mut Message) {
    if let Some(v) = o.get("tab") {
        match TAB_NAMES.iter().position(|t| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(t))) {
            Some(i) => m.changes.push(Change::Tab(i)),
            None => m.errors.push(format!("tab {v}: not one of {}", TAB_NAMES.join(", ").to_lowercase())),
        }
    }
    if let Some(v) = o.get("section") {
        match Page::RECONSTRUCTION.iter().find(|p| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(p.label()))) {
            Some(p) => m.changes.push(Change::Section(*p)),
            None => m.errors.push(format!("section {v}: not a Reconstruction section")),
        }
    }
    if o.get("new_pipeline") == Some(&Value::Bool(true)) {
        m.changes.push(Change::NewPipeline);
    }
    if let Some(v) = o.get("save_draft") {
        match v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            Some(name) => m.changes.push(Change::SaveDraft(name.to_string())),
            None => m.errors.push("save_draft: give the pipeline's name".into()),
        }
    }
    if o.get("discard_draft") == Some(&Value::Bool(true)) {
        m.changes.push(Change::DiscardDraft);
    }
    if o.get("run") == Some(&Value::Bool(true)) {
        m.changes.push(Change::Run);
    }
    if let Some(v) = o.get("mask_stats") {
        match serde_json::from_value::<MaskStats>(v.clone()) {
            Ok(stats) => m.changes.push(Change::MaskStats(stats)),
            Err(e) => m.errors.push(format!("mask_stats: {e}")),
        }
    }
    if let Some(v) = o.get("previews") {
        match v.as_bool() {
            Some(b) => m.changes.push(Change::Previews(b)),
            None => m.errors.push("previews: true or false".into()),
        }
    }
    if let Some(v) = o.get("convert") {
        match convert_spec(v) {
            Ok(spec) => m.changes.push(Change::Convert(spec)),
            Err(e) => m.errors.push(e),
        }
    }
    if let Some(v) = o.get("mask_error") {
        m.changes.push(Change::MaskError(v.as_str().map_or_else(|| v.to_string(), str::to_string)));
    }
}

impl App {
    /// Apply a message from the page, as the user's own edits, and say what it did in the footer.
    pub(crate) fn apply_page_message(&mut self, message: Message) {
        let mut done = Vec::new();
        let mut errors = message.errors;
        for change in message.changes {
            match self.apply_page_change(change) {
                Ok(Some(what)) => done.push(what),
                Ok(None) => {}
                Err(e) => errors.push(e),
            }
        }
        if !done.is_empty() {
            // The user is choosing on the page: the "Did you know?" pop-up is out of the way.
            self.tip_modal = None;
        }
        let mut status = Vec::new();
        if !done.is_empty() {
            status.push(format!("From the page: {}", done.join(", ")));
        }
        if !message.unknown.is_empty() {
            log::debug!("page message: ignored what this TUI does not know: {}", message.unknown.join(", "));
        }
        if !status.is_empty() {
            self.status_message = Some(status.join("; "));
        }
        if !errors.is_empty() {
            self.error_message = Some(format!("From the page: {}", errors.join("; ")));
        }
    }

    /// Applies one change: what to say it did in the footer (nothing for the viewer's own).
    fn apply_page_change(&mut self, change: Change) -> Result<Option<String>, String> {
        match change {
            Change::Theme(t) => self.look.theme = Some(t),
            Change::PageRuns(b) => self.page_runs = b,
            Change::Viewer(set) => self.set_viewer(set),
            Change::MaskStats(stats) => self.set_mask_stats(stats),
            Change::MaskError(e) => self.set_mask_error(e),
            Change::Previews(b) => self.page_previews = b,
            change => return self.apply_form_change(change).map(Some),
        }
        Ok(None)
    }

    fn apply_form_change(&mut self, change: Change) -> Result<String, String> {
        match change {
            Change::Set(field, value) => {
                if self.active_tab == 0 {
                    self.editing = false;
                }
                let what = format!("{} {}", field.label(), if value.is_empty() { "cleared" } else { &value });
                match field {
                    Field::BidsDir => {
                        self.form.bids_dir = value;
                        self.set_page_input_mode(InputMode::Bids);
                        self.filter_state.scanned_bids_dir = None;
                        let dir = self.form.bids_dir.clone();
                        self.filter_state.maybe_rescan(&dir);
                    }
                    Field::OutputDir => self.form.output_dir = value,
                    Field::ConfigFile => self.form.config_file = value,
                }
                Ok(what)
            }
            Change::InputMode(mode) => {
                self.set_page_input_mode(mode);
                Ok(format!("{} input", mode_name(mode)))
            }
            Change::LoadConfig(path) => {
                let config = qsmxt_io::pipeline::config::load_config(Path::new(&path)).map_err(|e| e.to_string())?;
                self.set_form_from_config(&config);
                Ok(format!("settings from {path}"))
            }
            Change::LoadPipeline(name) => {
                let bids = Some(self.form.bids_dir.trim()).filter(|b| !b.is_empty()).map(std::path::PathBuf::from);
                let found = qsmxt_io::library::find(&name, bids.as_deref()).map_err(|e| e.to_string())?;
                let config = qsmxt_io::library::config_of(&found).map_err(|e| e.to_string())?;
                self.set_form_from_config(&config);
                Ok(format!("pipeline {name}"))
            }
            Change::SaveConfig(path) => {
                let config = crate::command::config_from_app(self).map_err(|e| e.to_string())?;
                let toml = config.to_toml().map_err(|e| e.to_string())?;
                std::fs::write(&path, toml).map_err(|e| format!("{path}: {e}"))?;
                Ok(format!("settings written to {path}"))
            }
            Change::Flags(words) => self.set_page_flags(&words).map(|()| words.join(" ")),
            Change::SetMask(spec) => self.set_page_mask(&spec).map(|()| "mask recipe".to_string()),
            Change::Include(patterns) => {
                let f = &mut self.filter_state;
                f.include_pattern = patterns.as_ref().map_or_else(String::new, |p| p.join(" "));
                f.exclude_pattern.clear();
                f.apply_include_exclude();
                Ok(patterns.map_or_else(|| "every run".to_string(), |p| format!("{} run(s)", p.len())))
            }
            Change::Tab(i) => {
                self.active_tab = i;
                self.tab_focus = false;
                self.reset_view();
                self.sync_pipeline_mode();
                Ok(format!("{} tab", TAB_NAMES[i]))
            }
            Change::Section(page) => {
                self.active_tab = TAB_RECONSTRUCTION;
                self.tab_focus = false;
                self.sub_page[TAB_RECONSTRUCTION] = Some(page);
                self.reset_view();
                self.sync_pipeline_mode();
                Ok(format!("{} section", page.label()))
            }
            Change::Convert(spec) => Ok(self.set_page_conversion(spec)),
            Change::NewPipeline => {
                self.active_tab = TAB_PIPELINE;
                self.tab_focus = false;
                self.reset_view();
                self.sync_pipeline_mode();
                self.open_new_pipeline_picker();
                Ok("New pipeline…".into())
            }
            Change::SaveDraft(name) => {
                if self.pipelines.library.draft.is_none() {
                    return Err("there is no untitled pipeline to save".into());
                }
                self.use_name(crate::custom_pipelines::Naming::SaveDraft, &name)?;
                Ok(format!("saved as '{name}'"))
            }
            Change::DiscardDraft => {
                if self.pipelines.library.draft.is_none() {
                    return Err("there is no untitled pipeline to discard".into());
                }
                self.pipelines.library.pending = Some(crate::custom_pipelines::Pending::DiscardDraft);
                self.answer_custom(0);
                Ok("untitled pipeline discarded".into())
            }
            Change::Run => {
                self.try_run();
                match self.error_message.take() {
                    Some(e) => Err(e),
                    None => Ok("run".into()),
                }
            }
            Change::Theme(_) | Change::PageRuns(_) | Change::Viewer(_) | Change::MaskStats(_) | Change::MaskError(_) | Change::Previews(_) => {
                unreachable!("applied by apply_page_change")
            }
        }
    }

    /// The Input tab in the conversion's mode with its inputs and output, scanned now, the focus on
    /// what was found.
    fn set_page_conversion(&mut self, spec: ConvertSpec) -> String {
        self.active_tab = 0;
        self.tab_focus = false;
        self.editing = false;
        self.set_page_input_mode(spec.from);
        let inputs = spec.inputs.join("; ");
        let output = spec.output.unwrap_or_default();
        if spec.from == InputMode::NIfTI {
            self.nifti_state.input_dir = inputs;
            self.nifti_state.output_dir = output;
            self.nifti_state.scan_input_directory();
        } else {
            self.dicom_state.dicom_dir = inputs;
            self.dicom_state.output_dir = output;
            self.dicom_state.maybe_rescan();
        }
        self.active_field = App::INPUT_IO_FIELDS;
        format!("{} to convert: {}", mode_name(spec.from), spec.inputs.join(", "))
    }

    fn set_page_input_mode(&mut self, mode: InputMode) {
        if self.input_mode != mode {
            self.input_mode = mode;
            if self.active_tab == 0 {
                self.active_field = 0;
            }
            self.form_scroll_offset = 0;
        }
    }

    /// Apply `qsmxt run`'s settings flags to the form's config, and set the form to the result.
    fn set_page_flags(&mut self, words: &[String]) -> Result<(), String> {
        let given = flags_given(words)?;
        let mut config = crate::command::config_from_app(self).map_err(|e| e.to_string())?;
        qsmxt_io::settings::apply(&mut config, &given).map_err(|e| e.to_string())?;
        // `--use-custom-masks=` is off, as the setting says ("empty=off"), and as the form holds it.
        if config.masking.custom_mask_tool.as_deref() == Some("") {
            config.masking.custom_mask_tool = None;
        }
        self.hold(&config, "those settings")
    }

    /// Set the form to `config`, and refuse when the form cannot hold it, leaving the form as it
    /// was: nothing the page asked for is changed silently into something else, nor half-made.
    fn hold(&mut self, config: &qsmxt_engine::PipelineConfig, what: &str) -> Result<(), String> {
        let want = serde_json::to_value(config).unwrap_or_default();
        let before = crate::recommend::FormSnapshot::of(self);
        self.set_form_from_config(config);
        let got = crate::command::config_from_app(self).ok().and_then(|c| serde_json::to_value(c).ok());
        if got.as_ref() != Some(&want) {
            before.restore(self);
            return Err(format!("the form cannot hold {what} as given"));
        }
        Ok(())
    }

    /// Set the mask recipe through the form's config, refusing one the mask editor cannot hold.
    fn set_page_mask(&mut self, spec: &MaskSpec) -> Result<(), String> {
        let mut config = crate::command::config_from_app(self).map_err(|e| e.to_string())?;
        if !spec.sections.is_empty() {
            config.masking.sections =
                qsmxt_io::pipeline::config::parse_mask_sections(&spec.sections, "set_mask").map_err(|e| e.to_string())?;
        }
        if let Some(c) = &spec.combine {
            qsmxt_engine::schema::set(&mut config, "masking.combine", Value::String(c.clone()))
                .map_err(|e| format!("set_mask combine {c}: {e}"))?;
        }
        if let Some(refine) = &spec.refine {
            let mut ops = Vec::new();
            for s in refine {
                let op = qsmxt_engine::masking::parse_mask_op(s).map_err(|e| format!("set_mask refine {s}: {e}"))?;
                if op.is_generator() {
                    return Err(format!("set_mask refine {s}: it creates a mask rather than refining one; put it in a section"));
                }
                ops.push(op);
            }
            config.masking.refinements = ops;
        }
        self.hold(&config, "that mask recipe")
    }
}

/// `qsmxt run`'s settings flags in `words`: each `--flag` (or `--flag=value`) with the words after
/// it that are not flags as its values.
fn flags_given(words: &[String]) -> Result<Vec<qsmxt_engine::schema::cli_apply::Given>, String> {
    use qsmxt_engine::schema::cli_apply::Given;
    let mut given: Vec<Given> = Vec::new();
    for word in words {
        if let Some(flag) = word.strip_prefix("--") {
            let (long, value) = flag.split_once('=').map_or((flag, None), |(l, v)| (l, Some(v.to_string())));
            let g = Given::new(long, value.into_iter().collect()).ok_or_else(|| format!("--{long} is not one of qsmxt run's settings"))?;
            given.push(g);
        } else {
            given.last_mut().ok_or_else(|| format!("{word}: a value before any flag"))?.values.push(word.clone());
        }
    }
    Ok(given)
}

/// The page's messages this TUI takes, said in `tui_state`.
pub(crate) const CAPABILITIES: [&str; 21] = [
    "set", "input_mode", "load_config", "save_config", "flags", "set_mask", "tab", "section", "run", "theme", "viewer", "mask_stats",
    "mask_error", "page_runs", "previews", "convert", "load_pipeline", "new_pipeline", "save_draft", "discard_draft", "include",
];

/// The saved pipelines, as `tui_pipelines` gives them: the library's, then the BIDS directory's.
pub(crate) fn pipelines(app: &App) -> Value {
    use qsmxt_io::library::{self, Place};
    let bids = Some(app.form.bids_dir.trim()).filter(|b| !b.is_empty()).map(std::path::PathBuf::from);
    let dir = library::library_dir().ok();
    let mut saved = dir.as_deref().map(|d| library::list(d, Place::Library)).unwrap_or_default();
    if let Some(b) = &bids {
        saved.extend(library::list(&library::dataset_dir(b), Place::Dataset));
    }
    let list: Vec<Value> = saved.iter().map(|s| json!({
        "slug": s.slug, "name": s.name(), "description": s.header.description, "modified": s.header.modified,
        "place": if s.place == Place::Dataset { "dataset" } else { "library" },
    })).collect();
    json!({ "event": "tui_pipelines", "library": dir, "pipelines": list })
}

/// The pipeline the form has open, for `tui_state`: `builtin:<id>`, `draft`, `saved:<slug>`
/// (`place` saying whose), or null.
fn open_pipeline(app: &App) -> Value {
    use crate::custom_pipelines::Opened;
    let lib = &app.pipelines.library;
    match &lib.open {
        Some(Opened::BuiltIn(id)) => json!({ "kind": "builtin", "id": id }),
        Some(Opened::Draft) => json!({ "kind": "draft" }),
        Some(Opened::Saved(path)) => match lib.saved.iter().find(|s| s.path == *path) {
            Some(s) => json!({ "kind": "saved", "slug": s.slug, "name": s.name(),
                "place": if s.place == qsmxt_io::library::Place::Dataset { "dataset" } else { "library" } }),
            None => Value::Null,
        },
        None => Value::Null,
    }
}

/// What the page is told the TUI has chosen (`tui_state`).
pub(crate) fn state(app: &App) -> Value {
    let draft = app.pipelines.library.draft.as_ref().map(|d| json!({
        "from": d.from,
        "from_name": qsmxt_engine::pipelines::pipeline(d.from).map_or(d.from, |p| p.name),
    }));
    json!({
        "pipeline_open": open_pipeline(app),
        "draft": draft,
        "event": "tui_state",
        "capabilities": CAPABILITIES,
        "tab": TAB_NAMES[app.active_tab].to_lowercase(),
        "input_mode": mode_name(app.input_mode),
        "bids_dir": app.form.bids_dir,
        "output_dir": app.form.output_dir,
        "config_file": app.form.config_file,
    })
}

/// What a `tui_mask` is made from besides the configuration: focus, live, request, BIDS dir,
/// config file, and the run selection.
type MaskInputs = (bool, bool, u64, String, String, (Option<Vec<String>>, Option<Vec<String>>));

/// The link to the page for one TUI session.
#[derive(Debug, Default)]
pub(crate) struct PageLink {
    /// The `tui_state` last sent.
    sent: Option<Value>,
    /// The `tui_mask` last sent, and what it was made from: it is made again only when that
    /// changes (the form's configuration, the viewer's state), not on every pass of the loop.
    sent_mask: Option<Value>,
    mask_made_from: Option<(qsmxt_engine::PipelineConfig, MaskInputs)>,
    /// The `tui_pipelines` last sent, and when the library was last looked at.
    sent_pipelines: Option<Value>,
    pipelines_checked: Option<std::time::Instant>,
    /// The `tui_preview` last sent.
    sent_preview: Option<Value>,
    /// The pointer last asked for (`tui_cursor`).
    sent_cursor: &'static str,
    /// The page answered with something that is not a message (a page without the import): it is
    /// not asked again.
    off: bool,
}

impl PageLink {
    /// Whether this TUI is linked to a page (and has not stopped listening to it).
    pub(crate) fn linked(&self) -> bool {
        !self.off && qsmxt_io::page::linked()
    }

    /// Apply the messages the page has queued since the last pass.
    pub(crate) fn poll(&mut self, app: &mut App) {
        while !self.off {
            let Some(bytes) = next_message() else { break };
            let text = String::from_utf8_lossy(&bytes);
            let text = text.trim();
            if !text.starts_with('{') {
                self.off = true;
                break;
            }
            match parse(text) {
                Ok(message) => app.apply_page_message(message),
                Err(e) => app.error_message = Some(e),
            }
        }
    }

    /// Tell the page what the TUI has chosen, when it has changed.
    pub(crate) fn sync(&mut self, app: &App) {
        let now = state(app);
        if self.sent.as_ref() != Some(&now) {
            send(&now);
            self.sent = Some(now);
        }
        if app.viewer.linked {
            let config = app.config.clone().unwrap_or_else(|| crate::command::config_from_app(app).map_err(|e| e.to_string()));
            let inputs = (app.mask_in_focus(), app.viewer.live, app.viewer.request, app.form.bids_dir.clone(), app.form.config_file.clone(),
                          app.filter_state.get_include_exclude());
            let same = match (&config, &self.mask_made_from) {
                (Ok(c), Some((was, was_inputs))) => c == was && inputs == *was_inputs,
                _ => false,
            };
            if !same || self.sent_mask.is_none() {
                let mask = crate::mask_viewer::event(app, &config);
                self.mask_made_from = config.as_ref().ok().map(|c| (c.clone(), inputs));
                if self.sent_mask.as_ref() != Some(&mask) {
                    send(&mask);
                    self.sent_mask = Some(mask);
                }
            }
        } else {
            self.sent_mask = None;
            self.mask_made_from = None;
        }
        // The saved pipelines, looked at every two seconds at most (a page reads the same folder).
        // Only where there is a page to tell (the browser build).
        if qsmxt_io::page::linked() && self.pipelines_checked.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(2)) {
            self.pipelines_checked = Some(std::time::Instant::now());
            let now = pipelines(app);
            if self.sent_pipelines.as_ref() != Some(&now) {
                send(&now);
                self.sent_pipelines = Some(now);
            }
        }
        // The NIfTI image in focus, for the page's viewer.
        if app.page_previews && app.input_mode == InputMode::NIfTI && app.active_tab == 0 {
            if let Some((magnitude, phase, label)) = app.nifti_state.preview() {
                let preview = json!({ "event": "tui_preview", "magnitude": magnitude, "phase": phase, "label": label });
                if self.sent_preview.as_ref() != Some(&preview) {
                    send(&preview);
                    self.sent_preview = Some(preview);
                }
            }
        }
        // The pointer over what the mouse is on, once the page has sent its look.
        if app.look.theme.is_some() {
            let cursor = crate::look::cursor(app);
            if cursor != self.sent_cursor {
                send(&json!({ "event": "tui_cursor", "cursor": cursor }));
                self.sent_cursor = cursor;
            }
        }
    }

    /// Tell the page the TUI is handing over to the run `command`.
    pub(crate) fn run_started(&self, app: &App, command: &str) {
        let mut fields = Map::new();
        fields.insert("event".into(), "tui_run_started".into());
        fields.insert("bids_dir".into(), app.form.bids_dir.clone().into());
        fields.insert("output_dir".into(), app.form.output_dir.clone().into());
        fields.insert("command".into(), command.into());
        // The command's words, unquoted; and whether the page runs it (the TUI then leaves).
        fields.insert("args".into(), crate::command::command_words(app).into());
        fields.insert("in_page".into(), app.page_runs.into());
        send(&Value::Object(fields));
    }
}

fn next_message() -> Option<Vec<u8>> {
    if !qsmxt_io::page::linked() {
        return None;
    }
    qsmxt_io::page::page_command()
}

fn send(event: &Value) {
    if qsmxt_io::page::linked() {
        qsmxt_io::page::send_event(&event.to_string());
    }
}

#[cfg(test)]
#[path = "browser_protocol_tests.rs"]
mod protocol_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::new_for_trial()
    }

    #[test]
    fn a_message_is_read_in_a_fixed_order_with_unknown_keys_noted() {
        let m = parse(r#"{"tab": "Pipeline", "run": true, "set": {"bids_dir": "/data/x", "colour": "red"}, "input_mode": "bids", "zoom": 2}"#).unwrap();
        assert_eq!(m.changes, vec![
            Change::Set(Field::BidsDir, "/data/x".into()),
            Change::InputMode(InputMode::Bids),
            Change::Tab(1),
            Change::Run,
        ]);
        assert_eq!(m.unknown, vec!["zoom".to_string(), "set.colour".to_string()]);
        assert!(m.errors.is_empty());
        assert!(parse("[1]").is_err());
        assert!(parse("{").is_err());
        let bad = parse(r#"{"tab": "nowhere", "input_mode": 3, "set": {"output_dir": 1}}"#).unwrap();
        assert!(bad.changes.is_empty());
        assert_eq!(bad.errors.len(), 3, "{:?}", bad.errors);
    }

    #[test]
    fn a_mask_recipe_is_read_in_each_form() {
        let one = parse(r#"{"set_mask": "phase-quality,threshold:otsu"}"#).unwrap();
        assert_eq!(one.changes, vec![Change::SetMask(MaskSpec { sections: vec!["phase-quality,threshold:otsu".into()], ..Default::default() })]);
        let full = parse(r#"{"set_mask": {"sections": ["a", "b"], "combine": "and", "refine": "erode:1"}}"#).unwrap();
        assert_eq!(full.changes, vec![Change::SetMask(MaskSpec {
            sections: vec!["a".into(), "b".into()], combine: Some("and".into()), refine: Some(vec!["erode:1".into()]),
        })]);
        assert_eq!(parse(r#"{"set_mask": {"shape": 1}}"#).unwrap().errors.len(), 1);
    }

    #[test]
    fn setting_the_bids_directory_and_tab_is_as_if_typed() {
        let mut a = app();
        a.input_mode = InputMode::DicomToBids;
        a.active_tab = 3;
        a.apply_page_message(parse(r#"{"set": {"bids_dir": "/data/qsm-example", "output_dir": "/data/out"}, "tab": "input"}"#).unwrap());
        assert_eq!(a.form.bids_dir, "/data/qsm-example");
        assert_eq!(a.form.output_dir, "/data/out");
        assert_eq!(a.input_mode, InputMode::Bids);
        assert_eq!(a.active_tab, 0);
        assert!(a.error_message.is_none(), "{:?}", a.error_message);
        assert!(a.status_message.as_deref().unwrap().contains("BIDS directory /data/qsm-example"));
        let s = state(&a);
        assert_eq!((s["event"].as_str(), s["tab"].as_str(), s["input_mode"].as_str(), s["bids_dir"].as_str()),
                   (Some("tui_state"), Some("input"), Some("bids"), Some("/data/qsm-example")));
    }

    #[test]
    fn unknown_keys_are_ignored_quietly_failed_changes_noted_and_the_rest_applied() {
        let mut a = app();
        a.apply_page_message(parse(r#"{"zoom": 2, "tab": "methods", "load_config": "/no/such.toml"}"#).unwrap());
        assert_eq!(TAB_NAMES[a.active_tab], "Methods");
        assert!(!a.status_message.as_deref().unwrap().contains("zoom"), "an unknown key is not in the footer");
        assert!(a.error_message.as_deref().unwrap().contains("such.toml"));
    }

    #[test]
    fn include_sets_the_run_filter_and_null_clears_it() {
        let mut a = app();
        a.apply_page_message(parse(r#"{"include": ["sub-01_run-1", "sub-02_run-1"]}"#).unwrap());
        assert_eq!(a.filter_state.include_pattern, "sub-01_run-1 sub-02_run-1");
        a.apply_page_message(parse(r#"{"include": null}"#).unwrap());
        assert!(a.filter_state.include_pattern.is_empty());
    }

    #[test]
    fn flags_are_set_as_the_command_line_sets_them() {
        let mut a = app();
        a.apply_page_message(parse(r#"{"flags": ["--qsm-algorithm", "rts"]}"#).unwrap());
        assert!(a.error_message.is_none(), "{:?}", a.error_message);
        let c = serde_json::to_value(crate::command::config_from_app(&a).unwrap()).unwrap();
        assert_eq!(c["inversion"]["algorithm"], "rts");
        a.apply_page_message(parse(r#"{"flags": ["--no-such-flag"]}"#).unwrap());
        assert!(a.error_message.as_deref().unwrap().contains("--no-such-flag"));
    }

    #[test]
    fn run_is_refused_as_f5_is() {
        let mut a = app();
        a.apply_page_message(parse(r#"{"run": true}"#).unwrap());
        assert!(!a.should_run);
        assert!(a.error_message.as_deref().unwrap().contains("BIDS directory is required"));
        a.error_message = None;
        a.apply_page_message(parse(r#"{"set": {"bids_dir": "/data/x"}, "run": true}"#).unwrap());
        assert!(a.should_run);
    }

    #[test]
    fn a_mask_recipe_is_set_on_the_form() {
        let mut a = app();
        a.apply_page_message(parse(r#"{"set_mask": "magnitude,threshold:otsu,erode:2"}"#).unwrap());
        assert!(a.error_message.is_none(), "{:?}", a.error_message);
        let c = crate::command::config_from_app(&a).unwrap();
        assert_eq!(c.masking.sections.len(), 1);
        assert_eq!(c.masking.sections[0].refinements.len(), 1);
        a.apply_page_message(parse(r#"{"set_mask": "nonsense"}"#).unwrap());
        assert!(a.error_message.is_some());
    }

    #[test]
    fn the_viewer_and_a_section_are_set_quietly_and_in_order() {
        let mut a = app();
        let m = parse(r#"{"mask_stats": {"voxels": 3, "volume_ml": 0.1}, "section": "Masking", "viewer": {"live": true}}"#).unwrap();
        assert!(matches!(m.changes[0], Change::Viewer(_)) && matches!(m.changes[2], Change::MaskStats(_)), "{:?}", m.changes);
        a.apply_page_message(m);
        assert!(a.viewer.linked && a.viewer.live);
        assert_eq!((a.active_tab, a.page()), (TAB_RECONSTRUCTION, Some(Page::Masking)));
        assert!(a.status_message.as_deref().unwrap().contains("Masking section"));
        assert_eq!(a.viewer.stats.as_ref().map(|s| s.voxels), Some(3));
        a.status_message = None;
        a.apply_page_message(parse(r#"{"mask_stats": {"voxels": 4, "volume_ml": 0.1}}"#).unwrap());
        assert!(a.status_message.is_none(), "stats are not echoed in the footer");
        assert!(parse(r#"{"section": "nowhere"}"#).unwrap().errors[0].contains("nowhere"));
    }

    #[test]
    fn the_settings_are_saved_where_the_page_asks_and_load_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline_config.toml");
        let mut a = app();
        a.apply_page_message(parse(r#"{"flags": ["--qsm-algorithm", "rts"]}"#).unwrap());
        a.apply_page_message(parse(&format!(r#"{{"save_config": "{}"}}"#, path.display())).unwrap());
        assert!(a.error_message.is_none(), "{:?}", a.error_message);
        let mut b = app();
        b.apply_page_message(parse(&format!(r#"{{"load_config": "{}"}}"#, path.display())).unwrap());
        let c = serde_json::to_value(crate::command::config_from_app(&b).unwrap()).unwrap();
        assert_eq!(c["inversion"]["algorithm"], "rts");
    }

    #[test]
    fn a_conversion_opens_its_mode_with_the_inputs_scanned() {
        let dir = tempfile::tempdir().unwrap();
        for e in 1..=2 {
            qsmxt_io::testutils::write_magnitude(&dir.path().join(format!("a_mag_e{e}.nii")));
            qsmxt_io::testutils::write_phase(&dir.path().join(format!("a_phase_e{e}.nii")));
        }
        let path = dir.path().to_string_lossy().into_owned();
        let mut app = app();
        app.active_tab = 2;
        let m = parse(&format!(r#"{{"convert": {{"from": "nifti", "inputs": ["{path}"], "output": "/data/out-bids"}}, "previews": true}}"#)).unwrap();
        app.apply_page_message(m);
        assert_eq!((app.active_tab, app.input_mode), (0, InputMode::NIfTI));
        assert_eq!(app.nifti_state.files().len(), 4);
        assert_eq!(app.nifti_state.output_dir, "/data/out-bids");
        assert!(app.page_previews);
        assert_eq!(app.nifti_state.focus, crate::app::NiftiFocus::Filter);
        app.nifti_state.focus = crate::app::NiftiFocus::File(0);
        assert_eq!(app.nifti_state.preview().map(|p| p.2), Some("sub-01_acq-nifti echo 1".to_string()));
        let bad = parse(r#"{"convert": {"from": "bids", "inputs": []}}"#).unwrap();
        assert!(bad.changes.is_empty() && bad.errors.len() == 1);
    }

    #[test]
    fn a_saved_pipeline_is_loaded_and_listed() {
        // A pipeline the dataset carries (its code/qsmxt/pipelines/).
        let bids = tempfile::tempdir().unwrap();
        let dir = qsmxt_io::library::dataset_dir(bids.path());
        std::fs::create_dir_all(&dir).unwrap();
        let mut config = qsmxt_engine::PipelineConfig::default();
        qsmxt_engine::schema::set(&mut config, "inversion.algorithm", json!("tv")).unwrap();
        let header = qsmxt_engine::saved_pipeline::Header { name: "TV test".into(), description: "for the page".into(), ..Default::default() };
        let toml = qsmxt_engine::saved_pipeline::render(&header, &config).unwrap();
        std::fs::write(dir.join("tv-test.toml"), toml).unwrap();
        let mut app = app();
        app.form.bids_dir = bids.path().to_string_lossy().into_owned();
        app.apply_page_message(parse(r#"{"load_pipeline": "TV test"}"#).unwrap());
        let got = serde_json::to_value(crate::command::config_from_app(&app).unwrap()).unwrap();
        assert_eq!(got["inversion"]["algorithm"], "tv", "{:?}", app.error_message);
        let listed = pipelines(&app);
        let ours = listed["pipelines"].as_array().unwrap().iter().find(|p| p["slug"] == "tv-test").cloned().unwrap();
        assert_eq!((ours["name"].as_str(), ours["place"].as_str()), (Some("TV test"), Some("dataset")));
        app.apply_page_message(parse(r#"{"load_pipeline": "no such pipeline"}"#).unwrap());
        assert!(app.error_message.is_some());
    }

    /// The page saves and discards the untitled draft, and `tui_state` says what is open.
    #[test]
    fn the_page_saves_and_discards_the_draft() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new_for_trial();
        app.pipelines.library.dir = Some(dir.path().join("library"));
        app.active_tab = TAB_PIPELINE;
        app.track_pipeline(true);
        let mut c = crate::command::config_from_app(&app).unwrap();
        c.bg_removal.algorithm = qsmxt_engine::enums::BfAlgorithm::Lbv;
        app.set_form_from_config(&c);
        app.track_pipeline(true);
        assert_eq!(state(&app)["pipeline_open"]["kind"], "draft", "{:?}", state(&app));
        assert!(state(&app)["draft"].is_object());
        app.apply_page_message(parse(r#"{"save_draft": "LBV test"}"#).unwrap());
        assert!(app.error_message.is_none(), "{:?}", app.error_message);
        assert!(dir.path().join("library/lbv-test.toml").is_file());
        let s = state(&app);
        assert_eq!((s["pipeline_open"]["kind"].as_str(), s["pipeline_open"]["slug"].as_str()), (Some("saved"), Some("lbv-test")));
        assert!(s["draft"].is_null());
        app.apply_page_message(parse(r#"{"discard_draft": true}"#).unwrap());
        assert!(app.error_message.is_some(), "no draft to discard");
    }
}
