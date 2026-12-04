//! The Convert tasks: `qsmxt dicom-convert --tui` and `qsmxt nifti-convert --tui`. They work on
//! the same state as the Input tab's DICOM and NIfTI modes ([`crate::app::DicomConvertState`],
//! [`crate::app::NiftiState`]) and change it through the same code, split over three tabs:
//!
//! - **Source**: the folder (or images) and what QSMxT found there; Enter changes it.
//! - **Series** (DICOM): the classification `dicom-convert --dry-run --json` prints
//!   ([`qsmxt_io::dicom::classification`]), one row per series: Enter chooses its role, `d`
//!   leaves it out (or brings it back). **Images** (NIfTI): the Input tab's NIfTI table, echo
//!   times, field strength and B0.
//! - **Subjects & output**: each subject's label (DICOM: per patient, as `--subject`), the
//!   output directory, keeping the DICOM UIDs, and the conversion's progress and log.
//!
//! F5 is Convert and exit: the conversion runs (its log on Subjects & output), then the task
//! offers to open the dataset in the QSMxT TUI or quit. Linked to a page (`qsmxt web`), it exits as
//! soon as the dataset is written: the page opens it. `q` quits without converting.

use std::collections::HashMap;
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent};
use qsmxt_engine::dicom::SeriesType;

use crate::app::line_edit::{char_len, edit_line};
use crate::app::{App, Choice, ChoiceModal, ConvertStatus, DicomFocus, InputMode, NiftiFocus, ScanStatus, TAB_IMAGES, TAB_SERIES, TAB_SOURCE, TAB_SUBJECTS};
use crate::task::{Task, TaskSpec};

/// How a Convert task ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The dataset was written to this directory; `open_tui`: open it in `qsmxt tui` next. `log`:
    /// the conversion's log, printed once the TUI has gone.
    Converted { bids_dir: PathBuf, open_tui: bool, log: Vec<String> },
    /// Quit without converting; `failed`: the last conversion's error, when one was tried.
    Quit { failed: Option<String> },
}

/// A text field of a Convert task being typed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The DICOM folder, or the NIfTI images (`;`-separated).
    Source,
    Output,
    /// A NIfTI subject's label (by index into [`crate::app::NiftiState::subjects`]).
    NiftiSubject(usize),
}

/// A focusable row of the Subjects & output tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputRow {
    Subject(usize),
    Output,
    KeepUids,
    Convert,
}

/// A Convert task's own state (the rest is the Input tab's).
#[derive(Debug, Clone)]
pub struct Conversion {
    /// DICOM or NIfTI.
    pub from: InputMode,
    /// The focused row of the Series and Subjects & output tabs.
    pub series_row: usize,
    pub output_row: usize,
    /// The field being typed in, its text and cursor.
    pub editing: Option<Field>,
    pub text: String,
    pub cursor: usize,
    /// `--subject` and `--subject-map`, given once the scan has found the patients.
    pending_labels: Option<(Vec<String>, Option<String>)>,
    /// A series' type before `d` left it out, to bring it back.
    skipped: HashMap<String, SeriesType>,
    /// F5 started a conversion: when it ends, the task ends (or asks what next).
    pub converting: bool,
    /// The last conversion's error.
    pub failed: Option<String>,
    pub ended: Option<Ended>,
    /// Scroll offsets of the three tabs.
    pub scroll: [usize; 3],
}

impl Conversion {
    fn new(from: InputMode) -> Self {
        Self {
            from, series_row: 0, output_row: 0, editing: None, text: String::new(), cursor: 0, pending_labels: None,
            skipped: HashMap::new(), converting: false, failed: None, ended: None, scroll: [0; 3],
        }
    }

    pub fn dicom(&self) -> bool {
        self.from == InputMode::DicomToBids
    }
}

impl App {
    /// Start a Convert task: the source scanned (DICOM in the background) or proposed (NIfTI).
    pub(crate) fn start_convert(&mut self, spec: &TaskSpec) -> Result<(), String> {
        let path = |p: &PathBuf| p.to_string_lossy().to_string();
        match spec {
            TaskSpec::ConvertDicom { dir, output, subjects, subject_map, keep_uids } => {
                self.task = Task::CONVERT_DICOM;
                self.input_mode = InputMode::DicomToBids;
                let mut c = Conversion::new(InputMode::DicomToBids);
                if !subjects.is_empty() || subject_map.is_some() {
                    c.pending_labels = Some((subjects.clone(), subject_map.clone()));
                }
                self.convert = Some(c);
                let ds = &mut self.dicom_state;
                ds.dicom_dir = path(dir);
                ds.output_dir = output.as_ref().map(path).unwrap_or_default();
                ds.keep_uids = *keep_uids;
                ds.maybe_rescan();
            }
            TaskSpec::ConvertNifti { inputs, output } => {
                self.task = Task::CONVERT_NIFTI;
                self.input_mode = InputMode::NIfTI;
                self.convert = Some(Conversion::new(InputMode::NIfTI));
                let ns = &mut self.nifti_state;
                ns.input_dir = inputs.iter().map(path).collect::<Vec<_>>().join("; ");
                ns.output_dir = output.as_ref().map(path).unwrap_or_default();
                ns.scan_input_directory();
            }
            _ => return Ok(()),
        }
        self.active_tab = self.task.start;
        Ok(())
    }

    /// Where the dataset goes.
    pub fn convert_target(&self) -> PathBuf {
        match self.convert.as_ref().map(|c| c.from) {
            Some(InputMode::NIfTI) => self.nifti_state.target(),
            _ => self.dicom_state.target(),
        }
    }

    /// The box above the keys of a Convert task: what F5 does.
    pub fn convert_footer(&self) -> String {
        format!("F5 converts to {} and exits; q quits without converting", self.convert_target().display())
    }

    /// The header's name for the conversion.
    pub fn convert_header(&self) -> Option<String> {
        let c = self.convert.as_ref()?;
        Some(if c.dicom() {
            format!("DICOM → BIDS: {}", self.dicom_state.dicom_dir)
        } else {
            format!("NIfTI → BIDS: {}", self.nifti_state.input_dir)
        })
    }

    /// Each frame: a finished scan takes the `--subject` labels; a finished DICOM conversion ends
    /// the task (`bids_dir` from [`crate::app::DicomConvertState::poll_convert`]).
    pub(crate) fn poll_convert_task(&mut self, converted: Option<PathBuf>) {
        let Some(c) = self.convert.as_mut() else { return };
        if c.dicom() && self.dicom_state.scan_status == ScanStatus::Done {
            if let (Some((pairs, map)), Some(session)) = (c.pending_labels.take(), self.dicom_state.session.as_mut()) {
                let mut errors = Vec::new();
                if let Some(text) = map {
                    if let Err(e) = session.set_subject_labels_from(&text) {
                        errors.push(format!("--subject-map: {e}"));
                    }
                }
                for pair in pairs {
                    match pair.split_once('=') {
                        Some((patient, label)) => if let Err(e) = session.set_subject_label(patient.trim(), Some(label)) {
                            errors.push(format!("--subject {pair}: {e}"));
                        },
                        None => errors.push(format!("--subject {pair}: give PATIENT=LABEL")),
                    }
                }
                if !errors.is_empty() {
                    self.error_message = Some(errors.join("; "));
                }
            }
        }
        if let Some(dir) = converted {
            let ok = self.dicom_state.convert_status == ConvertStatus::Done;
            let error = (!ok).then(|| self.dicom_state.convert_errors.first().cloned().unwrap_or_else(|| "the conversion failed".into()));
            self.conversion_ended(dir, error);
        }
    }

    /// F5: convert, with the log on Subjects & output.
    pub(crate) fn convert_and_exit(&mut self) {
        let Some(c) = self.convert.as_mut() else { return };
        if c.converting {
            return;
        }
        c.editing = None;
        c.failed = None;
        let dicom = c.dicom();
        self.active_tab = TAB_SUBJECTS;
        if dicom {
            if self.dicom_state.scan_status == ScanStatus::Scanning {
                self.error_message = Some("Still scanning the DICOM folder: convert once it is done".into());
                return;
            }
            self.run_dicom_conversion();
            if self.dicom_state.convert_status == ConvertStatus::Converting {
                if let Some(c) = self.convert.as_mut() {
                    c.converting = true;
                }
            }
        } else {
            // Written at once (file copies, 4D images split); refused while anything is missing.
            self.run_nifti_conversion();
            let target = self.nifti_state.target();
            match self.nifti_state.convert_status {
                ConvertStatus::Done => {
                    if let Some(c) = self.convert.as_mut() {
                        c.converting = true;
                    }
                    self.conversion_ended(target, None);
                }
                ConvertStatus::Error => {
                    if let Some(c) = self.convert.as_mut() {
                        c.failed = self.error_message.clone();
                    }
                }
                _ => {}
            }
        }
    }

    /// A conversion ended: written (`error` none) or failed. Written, linked to a page the task
    /// ends; otherwise it asks whether to open the dataset in the QSMxT TUI.
    fn conversion_ended(&mut self, bids_dir: PathBuf, error: Option<String>) {
        let Some(c) = self.convert.as_mut() else { return };
        if !c.converting {
            return;
        }
        c.converting = false;
        if let Some(e) = error {
            self.error_message = Some(format!("The conversion failed: {e}"));
            c.failed = Some(e);
            return;
        }
        if qsmxt_io::page::linked() {
            let log = if c.dicom() { self.dicom_state.convert_log.clone() } else { self.nifti_state.convert_log.clone() };
            let Some(c) = self.convert.as_mut() else { return };
            c.ended = Some(Ended::Converted { bids_dir, open_tui: false, log });
            self.should_quit = true;
            return;
        }
        self.choice_modal = Some(ChoiceModal::new(Choice::AfterConvert, "Converted",
            format!("The BIDS dataset is in {}.", bids_dir.display()), &["Open in the QSMxT TUI", "Quit"]));
    }

    /// The answer to "Converted": open the dataset in the QSMxT TUI, or quit.
    pub(crate) fn answer_after_convert(&mut self, answer: usize) {
        let bids_dir = self.convert_target();
        let dicom = self.convert.as_ref().is_some_and(Conversion::dicom);
        let log = if dicom { self.dicom_state.convert_log.clone() } else { self.nifti_state.convert_log.clone() };
        if let Some(c) = self.convert.as_mut() {
            c.ended = Some(Ended::Converted { bids_dir, open_tui: answer == 0, log });
        }
        self.should_quit = true;
    }

    /// `q`: quit without converting (not while a conversion is being written).
    pub(crate) fn quit_convert(&mut self) {
        let Some(c) = self.convert.as_mut() else { return };
        if c.converting {
            self.error_message = Some("Converting: wait for it to finish".into());
            return;
        }
        c.ended = Some(Ended::Quit { failed: c.failed.clone() });
        self.should_quit = true;
    }

    /// Whether a Convert task's field takes the keys.
    pub(crate) fn convert_typing(&self) -> bool {
        self.convert.as_ref().is_some_and(|c| c.editing.is_some())
    }

    /// The keys of a Convert task's own tabs.
    pub(crate) fn handle_convert_key(&mut self, key: KeyEvent) {
        if self.convert_typing() {
            return self.handle_convert_editing(key);
        }
        if self.dicom_state.label_editing {
            return self.handle_label_editing(key);
        }
        if self.active_tab == TAB_IMAGES {
            // The Input tab's NIfTI table, but F5 and its Convert button end the task.
            let ns = &self.nifti_state;
            if !ns.editing && matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) && ns.focus == NiftiFocus::ConvertButton {
                return self.finish();
            }
            if !ns.editing && matches!(key.code, KeyCode::Up | KeyCode::Char('k')) && ns.focusable_items().first() == Some(&ns.focus) {
                return;
            }
            return self.handle_nifti_tab_key(key);
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return self.quit(),
            KeyCode::F(5) => return self.finish(),
            _ if self.switch_tab(key) => return,
            _ => {}
        }
        match self.active_tab {
            TAB_SOURCE => self.source_key(key),
            TAB_SERIES => self.series_key(key),
            TAB_SUBJECTS => self.output_key(key),
            _ => {}
        }
    }

    fn source_key(&mut self, key: KeyEvent) {
        if matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) {
            let text = if self.convert.as_ref().is_some_and(Conversion::dicom) { self.dicom_state.dicom_dir.clone() } else { self.nifti_state.input_dir.clone() };
            self.start_editing(Field::Source, text);
        } else if key.code == KeyCode::Char('r') {
            self.rescan_source();
        }
    }

    fn rescan_source(&mut self) {
        if self.convert.as_ref().is_some_and(Conversion::dicom) {
            self.dicom_state.scanned_dir = None;
            self.dicom_state.maybe_rescan();
        } else {
            self.nifti_state.scan_input_directory();
        }
    }

    /// The DICOM series rows, as the Series tab lists them.
    pub fn series_count(&self) -> usize {
        self.dicom_state.session.as_ref().map_or(0, |s| s.unique_series_count())
    }

    fn series_key(&mut self, key: KeyEvent) {
        let n = self.series_count();
        let Some(c) = self.convert.as_mut() else { return };
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => c.series_row = c.series_row.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => c.series_row = (c.series_row + 1).min(n.saturating_sub(1)),
            KeyCode::Enter | KeyCode::Char(' ') if n > 0 => {
                self.dicom_state.focus = DicomFocus::Series(c.series_row);
                self.open_series_type_modal();
            }
            // Leave the series out, or bring it back as it was.
            KeyCode::Char('d') | KeyCode::Delete if n > 0 => {
                let row = c.series_row;
                let Some(session) = self.dicom_state.session.as_mut() else { return };
                let Some(g) = session.unique_series().into_iter().nth(row) else { return };
                let key = format!("{}:{row}", g.acq_name);
                let now = session.series_ref(&g.refs[0]).series_type;
                let next = if now == SeriesType::Skip { c.skipped.remove(&key).unwrap_or(SeriesType::Extra) } else {
                    c.skipped.insert(key, now);
                    SeriesType::Skip
                };
                session.set_type_for_refs(&g.refs, next);
            }
            _ => {}
        }
    }

    /// The Subjects & output tab's rows.
    pub fn output_rows(&self) -> Vec<OutputRow> {
        let Some(c) = &self.convert else { return Vec::new() };
        let subjects = if c.dicom() { self.dicom_state.session.as_ref().map_or(0, |s| s.subjects.len()) } else { self.nifti_state.subjects().len() };
        let mut rows: Vec<OutputRow> = (0..subjects).map(OutputRow::Subject).collect();
        rows.push(OutputRow::Output);
        if c.dicom() {
            rows.push(OutputRow::KeepUids);
        }
        rows.push(OutputRow::Convert);
        rows
    }

    /// The focused row of the Subjects & output tab.
    pub fn output_row(&self) -> Option<OutputRow> {
        let rows = self.output_rows();
        let i = self.convert.as_ref()?.output_row.min(rows.len().saturating_sub(1));
        rows.get(i).copied()
    }

    fn output_key(&mut self, key: KeyEvent) {
        let rows = self.output_rows();
        let dicom = self.convert.as_ref().is_some_and(Conversion::dicom);
        let Some(c) = self.convert.as_mut() else { return };
        c.output_row = c.output_row.min(rows.len().saturating_sub(1));
        let row = rows.get(c.output_row).copied();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => c.output_row = c.output_row.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => c.output_row = (c.output_row + 1).min(rows.len().saturating_sub(1)),
            KeyCode::Enter | KeyCode::Char(' ') => match row {
                Some(OutputRow::Subject(i)) if dicom => {
                    let ds = &mut self.dicom_state;
                    let Some(sub) = ds.session.as_ref().and_then(|s| s.subjects.get(i)) else { return };
                    ds.label_text = sub.label().to_string();
                    ds.label_cursor = char_len(&ds.label_text);
                    ds.focus = DicomFocus::Subject(i);
                    ds.label_editing = true;
                }
                Some(OutputRow::Subject(k)) => {
                    let label = self.nifti_state.subjects().get(k).cloned().unwrap_or_default();
                    self.start_editing(Field::NiftiSubject(k), label);
                }
                Some(OutputRow::Output) => {
                    let text = if dicom { self.dicom_state.output_dir.clone() } else { self.nifti_state.output_dir.clone() };
                    let text = if text.trim().is_empty() { self.convert_target().to_string_lossy().to_string() } else { text };
                    self.start_editing(Field::Output, text);
                }
                Some(OutputRow::KeepUids) => self.dicom_state.keep_uids = !self.dicom_state.keep_uids,
                Some(OutputRow::Convert) => self.finish(),
                None => {}
            },
            // Every subject at once: numbered 01, 02, …, a shared start taken off; NIfTI also from
            // folders (f) or file names (x).
            KeyCode::Char(k @ ('n' | 's' | 'f' | 'x')) if matches!(row, Some(OutputRow::Subject(_))) => {
                let result = if dicom {
                    let Some(session) = self.dicom_state.session.as_mut() else { return };
                    match k {
                        'n' => { session.renumber_subjects(); Ok(()) }
                        's' => session.strip_subject_prefix(),
                        _ => Ok(()),
                    }
                } else {
                    let focus = std::mem::replace(&mut self.nifti_state.focus, NiftiFocus::Filter);
                    let r = self.nifti_batch_key(key.code);
                    self.nifti_state.focus = focus;
                    self.nifti_state.refresh();
                    r
                };
                if let Err(e) = result {
                    self.error_message = Some(e);
                }
            }
            _ => {}
        }
    }

    fn start_editing(&mut self, field: Field, text: String) {
        let Some(c) = self.convert.as_mut() else { return };
        c.cursor = char_len(&text);
        c.text = text;
        c.editing = Some(field);
    }

    fn handle_convert_editing(&mut self, key: KeyEvent) {
        let Some(c) = self.convert.as_mut() else { return };
        match key.code {
            KeyCode::Esc => c.editing = None,
            KeyCode::Enter => {
                let Some(field) = c.editing.take() else { return };
                let text = std::mem::take(&mut c.text).trim().to_string();
                let dicom = c.dicom();
                match field {
                    Field::Source if dicom => {
                        self.dicom_state.dicom_dir = text;
                        self.rescan_source();
                    }
                    Field::Source => {
                        self.nifti_state.input_dir = text;
                        self.rescan_source();
                    }
                    Field::Output if dicom => self.dicom_state.output_dir = text,
                    Field::Output => self.nifti_state.output_dir = text,
                    Field::NiftiSubject(k) => {
                        let ns = &mut self.nifti_state;
                        let Some(sub) = ns.subjects().get(k).cloned() else { return };
                        let images: Vec<usize> = (0..ns.files().len()).filter(|&i| ns.files()[i].sub == sub).collect();
                        let result = ns.set_cell(&images, crate::app::NiftiCol::Sub, &text);
                        ns.refresh();
                        if let Err(e) = result {
                            self.error_message = Some(e);
                        }
                    }
                }
            }
            _ => edit_line(&mut c.text, &mut c.cursor, key),
        }
    }
}

#[cfg(test)]
#[path = "convert_task_tests.rs"]
mod tests;
