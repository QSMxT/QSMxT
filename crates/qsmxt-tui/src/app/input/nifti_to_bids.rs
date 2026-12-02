//! NIfTI to BIDS: loose NIfTI images (files or folders of them) turned into a dataset through the
//! mapping `qsmxt nifti-convert` uses ([`qsmxt_io::nifti::mapping`]): QSMxT proposes where each
//! image goes (magnitude or phase, subject, session, run, echo) and its echo times, field strength
//! and B0 direction, saying where each guess came from; the user changes what is wrong and fills
//! in what is missing, sees what is still in the way, and converts.

use super::*;
use qsmxt_io::nifti::mapping::{self, Issue, Mapping, Role, Source};

/// Whether B0 is taken from each image's orientation unless the sidecars or the user give it
/// (QSMxT's own default for images without `B0_dir`); otherwise 0, 0, 1.
pub const B0_FROM_ORIENTATION_BY_DEFAULT: bool = true;

/// The field strengths `p` steps through.
const FIELD_PRESETS: [&str; 3] = ["1.5", "3", "7"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NiftiFocus {
    /// An image's row in the table (its column is [`NiftiState::col`]).
    File(usize),
    /// A row of echo times: one per scan, or one for all when they are the same.
    EchoTimes(usize),
    FieldStrength,
    /// Whether B0 comes from the images' orientation or is given.
    B0Mode,
    B0Direction,
    ConvertButton,
}

/// The column of the image table that Enter edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NiftiCol {
    Role,
    Sub,
    Ses,
    Run,
    Echo,
}

impl NiftiCol {
    pub const ALL: [NiftiCol; 5] = [NiftiCol::Role, NiftiCol::Sub, NiftiCol::Ses, NiftiCol::Run, NiftiCol::Echo];

    /// The mapping's name for it (its source key).
    pub fn key(self) -> &'static str {
        match self {
            NiftiCol::Role => "role",
            NiftiCol::Sub => "sub",
            NiftiCol::Ses => "ses",
            NiftiCol::Run => "run",
            NiftiCol::Echo => "echo",
        }
    }
}

/// A row of echo times: the scan it sets (`None`: every scan) and its label.
#[derive(Debug, Clone, PartialEq)]
pub struct EchoRow {
    pub key: Option<String>,
    pub label: String,
}

pub struct NiftiState {
    /// The images: files and folders, separated by `;`.
    pub input_dir: String,
    pub output_dir: String,
    /// QSMxT's proposal, with the user's changes.
    pub mapping: Option<Mapping>,
    /// The guesses a person should check.
    pub ambiguous: Vec<Issue>,
    /// What is still missing or contradictory ([`mapping::check`]): nothing is written while
    /// there is any.
    pub issues: Vec<Issue>,
    /// Why there is no proposal (no images found, a folder that is not there).
    pub scan_error: Option<String>,
    pub col: NiftiCol,
    /// The echo-time rows, and the text of each.
    pub echo_rows: Vec<EchoRow>,
    pub echo_texts: Vec<String>,
    pub field_strength: String,
    pub b0_from_orientation: bool,
    pub b0_direction: String,
    pub focus: NiftiFocus,
    pub editing: bool,
    /// The text of the table cell being edited.
    pub cell_text: String,
    pub cursor: usize,
    pub scroll_offset: usize,
    pub convert_status: ConvertStatus,
    pub convert_log: Vec<String>,
}

impl Default for NiftiState {
    fn default() -> Self {
        Self {
            input_dir: String::new(),
            output_dir: String::new(),
            mapping: None,
            ambiguous: Vec::new(),
            issues: Vec::new(),
            scan_error: None,
            col: NiftiCol::Role,
            echo_rows: Vec::new(),
            echo_texts: Vec::new(),
            field_strength: String::new(),
            b0_from_orientation: B0_FROM_ORIENTATION_BY_DEFAULT,
            b0_direction: "0, 0, 1".to_string(),
            focus: NiftiFocus::FieldStrength,
            editing: false,
            cell_text: String::new(),
            cursor: 0,
            scroll_offset: 0,
            convert_status: ConvertStatus::Idle,
            convert_log: Vec::new(),
        }
    }
}

fn ms_list(tes: &[Option<f64>]) -> String {
    tes.iter().map(|t| t.map_or("?".to_string(), mapping::fmt_ms)).collect::<Vec<_>>().join(", ")
}

impl NiftiState {
    /// The images and folders given, `;`-separated, `~` expanded.
    pub fn inputs(&self) -> Vec<std::path::PathBuf> {
        self.input_dir.split(';').map(str::trim).filter(|s| !s.is_empty())
            .map(qsmxt_io::home::expand_tilde).collect()
    }

    /// Ask QSMxT where the images go (`nifti-convert`'s proposal), replacing any changes.
    pub fn scan_input_directory(&mut self) {
        self.mapping = None;
        self.ambiguous.clear();
        self.issues.clear();
        self.scan_error = None;
        self.convert_status = ConvertStatus::Idle;
        self.convert_log.clear();
        let inputs = self.inputs();
        if inputs.is_empty() {
            self.refresh_rows();
            return;
        }
        match qsmxt_io::nifti::propose::propose(&inputs) {
            Ok(p) => {
                let m = p.mapping;
                self.field_strength = m.field_strength_t.map(mapping::fmt_ms).unwrap_or_default();
                match m.b0_dir {
                    Some(b) => {
                        self.b0_from_orientation = false;
                        self.b0_direction = b.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ");
                    }
                    None => self.b0_from_orientation = B0_FROM_ORIENTATION_BY_DEFAULT,
                }
                self.ambiguous = p.ambiguous;
                self.mapping = Some(m);
                self.focus = NiftiFocus::File(0);
            }
            Err(e) => self.scan_error = Some(e.to_string()),
        }
        self.refresh();
    }

    /// The field strength and B0 direction onto the mapping, and what is still in the way.
    pub fn refresh(&mut self) {
        let field = self.field_strength.trim().parse::<f64>().ok();
        let b0 = self.b0();
        if let Some(m) = &mut self.mapping {
            m.field_strength_t = field;
            m.b0_dir = b0;
            m.refresh();
            self.issues = mapping::check(m);
        }
        self.refresh_rows();
    }

    /// The B0 direction the mapping gets: none (from the images) or the three numbers given.
    fn b0(&self) -> Option<[f64; 3]> {
        if self.b0_from_orientation {
            return None;
        }
        let v: Vec<f64> = self.b0_direction.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        v.try_into().ok()
    }

    /// The echo-time rows from the mapping's scans: one for all when they are the same.
    fn refresh_rows(&mut self) {
        let acquisitions = self.mapping.as_ref().map(Mapping::acquisitions).unwrap_or_default();
        let (rows, texts): (Vec<EchoRow>, Vec<String>) = if acquisitions.len() > 1 && mapping::same_echo_times(&acquisitions) {
            (vec![EchoRow { key: None, label: format!("All {} scans", acquisitions.len()) }], vec![ms_list(&acquisitions[0].echo_times_ms)])
        } else {
            acquisitions.iter().map(|a| (EchoRow { key: Some(a.key.clone()), label: a.key.clone() }, ms_list(&a.echo_times_ms))).unzip()
        };
        self.echo_rows = rows;
        self.echo_texts = texts;
        let items = self.focusable_items();
        if !items.contains(&self.focus) {
            self.focus = *items.last().unwrap_or(&NiftiFocus::ConvertButton);
        }
    }

    /// Every image, in the mapping's order.
    pub fn files(&self) -> &[mapping::MappedFile] {
        self.mapping.as_ref().map_or(&[], |m| m.files.as_slice())
    }

    /// The first phase image (its sidecar says the manufacturer and readout, for the rules).
    pub fn first_phase(&self) -> Option<&std::path::Path> {
        self.files().iter().find(|f| f.role == Role::Phase).map(|f| f.path.as_path())
    }

    /// A table cell's text.
    pub fn cell(f: &mapping::MappedFile, col: NiftiCol) -> String {
        match col {
            NiftiCol::Role => match f.role {
                Role::Magnitude => "magnitude",
                Role::Phase => "phase",
                Role::Other => "left out",
            }.to_string(),
            NiftiCol::Sub => f.sub.clone(),
            NiftiCol::Ses => f.ses.clone().unwrap_or_default(),
            NiftiCol::Run => f.run.clone().unwrap_or_default(),
            NiftiCol::Echo => f.echo.map(|e| e.to_string()).unwrap_or_default(),
        }
    }

    /// Whether a cell's value is a guess resting on little evidence.
    pub fn weak(f: &mapping::MappedFile, col: NiftiCol) -> bool {
        f.sources.get(col.key()).is_some_and(|s| s.confidence == mapping::Confidence::Low)
    }

    pub fn focusable_items(&self) -> Vec<NiftiFocus> {
        let mut items: Vec<NiftiFocus> = (0..self.files().len()).map(NiftiFocus::File).collect();
        items.extend((0..self.echo_rows.len()).map(NiftiFocus::EchoTimes));
        items.extend([NiftiFocus::FieldStrength, NiftiFocus::B0Mode]);
        if !self.b0_from_orientation {
            items.push(NiftiFocus::B0Direction);
        }
        items.push(NiftiFocus::ConvertButton);
        items
    }

    pub fn focus_next(&mut self) {
        let items = self.focusable_items();
        if let Some(pos) = items.iter().position(|f| f == &self.focus) {
            if pos + 1 < items.len() {
                self.focus = items[pos + 1];
            }
        }
    }

    pub fn focus_prev(&mut self) -> bool {
        let items = self.focusable_items();
        if let Some(pos) = items.iter().position(|f| f == &self.focus) {
            if pos > 0 {
                self.focus = items[pos - 1];
                return true;
            }
        }
        false // at the top, caller should go back to IO fields
    }

    /// The magnitude and phase images of the focused image's scan and echo, for the page's
    /// viewer, with a label.
    pub fn preview(&self) -> Option<(Option<String>, Option<String>, String)> {
        let NiftiFocus::File(i) = self.focus else { return None };
        let f = self.files().get(i)?;
        if f.role == Role::Other {
            return None;
        }
        let find = |role: Role| self.files().iter()
            .find(|g| g.role == role && g.scan_key() == f.scan_key() && g.echo == f.echo)
            .map(|g| g.path.to_string_lossy().into_owned());
        let label = format!("{} echo {}", f.scan_key(), f.echo.map_or("?".into(), |e| e.to_string()));
        Some((find(Role::Magnitude), find(Role::Phase), label))
    }

    /// Sets a cell of image `i` from the user's text.
    fn set_cell(&mut self, i: usize, col: NiftiCol, text: &str) -> Result<(), String> {
        let Some(f) = self.mapping.as_mut().and_then(|m| m.files.get_mut(i)) else { return Ok(()) };
        let text = text.trim();
        let label = |what: &str| -> Result<Option<String>, String> {
            if text.is_empty() {
                return Ok(None);
            }
            if !text.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Err(format!("the {what} label is letters and digits only"));
            }
            Ok(Some(text.to_string()))
        };
        match col {
            NiftiCol::Role => {}
            NiftiCol::Sub => f.sub = label("subject")?.ok_or("a subject label is needed")?,
            NiftiCol::Ses => f.ses = label("session")?,
            NiftiCol::Run => f.run = label("run")?,
            NiftiCol::Echo => {
                f.echo = if text.is_empty() { None } else { Some(text.parse::<u32>().ok().filter(|&e| e > 0).ok_or("an echo is a number from 1")?) }
            }
        }
        f.sources.insert(col.key().into(), Source::new("user", mapping::Confidence::High));
        Ok(())
    }

    /// The next role for image `i`: magnitude → phase → left out.
    fn cycle_role(&mut self, i: usize) {
        if let Some(f) = self.mapping.as_mut().and_then(|m| m.files.get_mut(i)) {
            f.role = match f.role {
                Role::Magnitude => Role::Phase,
                Role::Phase => Role::Other,
                Role::Other => Role::Magnitude,
            };
            f.sources.insert("role".into(), Source::new("user", mapping::Confidence::High));
        }
    }

    /// Where the dataset goes: the output given, else `bids_output` next to the first input.
    pub fn target(&self) -> std::path::PathBuf {
        let given = self.output_dir.trim();
        if !given.is_empty() {
            return qsmxt_io::home::expand_tilde(given);
        }
        let first = self.inputs().into_iter().next();
        let base = first.as_deref().and_then(|p| if p.is_dir() { p.parent() } else { p.parent().and_then(|d| d.parent()) });
        base.map_or_else(|| std::path::PathBuf::from("bids_output"), |b| b.join("bids_output"))
    }

    /// What is about to be written, in one line.
    pub fn summary(&self) -> Option<String> {
        let m = self.mapping.as_ref()?;
        let included: Vec<&mapping::MappedFile> = m.files.iter().filter(|f| f.role != Role::Other).collect();
        let subjects: std::collections::BTreeSet<&str> = included.iter().map(|f| f.sub.as_str()).collect();
        let scans = m.acquisitions().len();
        let field = m.field_strength_t.map_or("? T".to_string(), |b| format!("{} T", mapping::fmt_ms(b)));
        let b0 = if m.b0_dir.is_none() { "B0 from orientation" } else { "B0 given" };
        Some(format!("{} images → {} subject{}, {} scan{} · {field} · {b0} → {}", included.len(), subjects.len(),
            if subjects.len() == 1 { "" } else { "s" }, scans, if scans == 1 { "" } else { "s" }, self.target().display()))
    }
}

impl App {
    /// Write the dataset (fast: file copies, and 4D images split), then switch to it in BIDS mode.
    fn run_nifti_conversion(&mut self) {
        self.nifti_state.refresh();
        let Some(m) = self.nifti_state.mapping.clone() else {
            self.error_message = Some("Give the NIfTI images (files or folders) first".to_string());
            return;
        };
        if let Some(first) = self.nifti_state.issues.first() {
            self.error_message = Some(format!("Not yet: {}", first.message));
            return;
        }
        let target = self.nifti_state.target();
        self.nifti_state.convert_log.clear();
        match mapping::write_bids(&m, &target) {
            Ok(written) => {
                self.nifti_state.convert_log.push(format!("Done: {} images written to {}", written.len(), target.display()));
                self.nifti_state.convert_status = ConvertStatus::Done;
                self.form.bids_dir = target.to_string_lossy().to_string();
                self.input_mode = InputMode::Bids;
                self.form_scroll_offset = 0;
                self.filter_state.scanned_bids_dir = None; // force rescan
            }
            Err(e) => {
                self.nifti_state.convert_log.push(format!("ERROR: {e}"));
                self.nifti_state.convert_status = ConvertStatus::Error;
                self.error_message = Some(format!("NIfTI conversion failed: {e}"));
            }
        }
    }

    // ─── NIfTI tab key handling ───

    pub(super) fn handle_nifti_tab_key(&mut self, key: KeyEvent) {
        if self.nifti_state.editing {
            self.handle_nifti_editing(key);
            return;
        }
        if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
            self.should_quit = true;
            return;
        }
        // 1..=N, Tab, Shift-Tab: one rule for every tab (see `switch_tab`).
        if self.switch_tab(key) {
            return;
        }
        if matches!(key.code, KeyCode::Up | KeyCode::Char('k')) {
            if !self.nifti_state.focus_prev() {
                // At top of NIfTI section, go back to IO fields
                self.active_field = Self::INPUT_IO_FIELDS - 1;
            }
            return;
        }
        if key.code == KeyCode::F(5) {
            self.try_run();
            return;
        }
        if matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) {
            self.activate_nifti_focus();
            return;
        }
        let ns = &mut self.nifti_state;
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => ns.focus_next(),
            KeyCode::Left | KeyCode::Char('h') if matches!(ns.focus, NiftiFocus::File(_)) => {
                let i = NiftiCol::ALL.iter().position(|c| *c == ns.col).unwrap_or(0);
                ns.col = NiftiCol::ALL[i.saturating_sub(1)];
            }
            KeyCode::Right | KeyCode::Char('l') if matches!(ns.focus, NiftiFocus::File(_)) => {
                let i = NiftiCol::ALL.iter().position(|c| *c == ns.col).unwrap_or(0);
                ns.col = NiftiCol::ALL[(i + 1).min(NiftiCol::ALL.len() - 1)];
            }
            // Leave an image out.
            KeyCode::Delete | KeyCode::Char('d') => {
                if let NiftiFocus::File(i) = ns.focus {
                    if let Some(f) = ns.mapping.as_mut().and_then(|m| m.files.get_mut(i)) {
                        f.role = Role::Other;
                        f.sources.insert("role".into(), Source::new("user", mapping::Confidence::High));
                    }
                    ns.refresh();
                }
            }
            // The usual field strengths, in turn.
            KeyCode::Char('p') if ns.focus == NiftiFocus::FieldStrength => {
                let next = FIELD_PRESETS.iter().position(|p| *p == ns.field_strength.trim()).map_or(1, |i| (i + 1) % FIELD_PRESETS.len());
                ns.field_strength = FIELD_PRESETS[next].to_string();
                ns.refresh();
            }
            // Ask QSMxT again, from the images (the changes made here are dropped).
            KeyCode::Char('r') => ns.scan_input_directory(),
            _ => {}
        }
    }

    /// Enter or Space on the NIfTI section: edit a cell or field, change a role or B0's source,
    /// or convert.
    fn activate_nifti_focus(&mut self) {
        let ns = &mut self.nifti_state;
        let text = match ns.focus {
            NiftiFocus::File(i) if ns.col == NiftiCol::Role => {
                ns.cycle_role(i);
                ns.refresh();
                return;
            }
            NiftiFocus::File(i) => match ns.files().get(i) {
                Some(f) => NiftiState::cell(f, ns.col),
                None => return,
            },
            // Unknown times start empty, not as a row of question marks.
            NiftiFocus::EchoTimes(k) => ns.echo_texts.get(k).filter(|t| !t.contains('?')).cloned().unwrap_or_default(),
            NiftiFocus::FieldStrength => ns.field_strength.clone(),
            NiftiFocus::B0Mode => {
                ns.b0_from_orientation = !ns.b0_from_orientation;
                ns.refresh();
                return;
            }
            NiftiFocus::B0Direction => ns.b0_direction.clone(),
            NiftiFocus::ConvertButton => {
                self.run_nifti_conversion();
                return;
            }
        };
        ns.cell_text = text;
        ns.cursor = char_len(&ns.cell_text);
        ns.editing = true;
    }

    fn handle_nifti_editing(&mut self, key: KeyEvent) {
        let ns = &mut self.nifti_state;
        match key.code {
            KeyCode::Esc => ns.editing = false,
            KeyCode::Enter => {
                ns.editing = false;
                let text = std::mem::take(&mut ns.cell_text);
                let result = match ns.focus {
                    NiftiFocus::File(i) => ns.set_cell(i, ns.col, &text),
                    NiftiFocus::EchoTimes(k) => {
                        let key = ns.echo_rows.get(k).and_then(|r| r.key.clone());
                        let tes: Result<Vec<f64>, _> = text.split(',').map(|s| s.trim().parse::<f64>()).collect();
                        match (tes, ns.mapping.as_mut()) {
                            (Ok(tes), Some(m)) => m.set_echo_times(key.as_deref(), &tes),
                            (Err(_), _) => Err("echo times are numbers in ms, separated by commas".into()),
                            (_, None) => Ok(()),
                        }
                    }
                    NiftiFocus::FieldStrength => {
                        ns.field_strength = text;
                        Ok(())
                    }
                    NiftiFocus::B0Direction => {
                        ns.b0_direction = text;
                        if ns.b0().is_some() { Ok(()) } else { Err("the B0 direction is three numbers: x, y, z".into()) }
                    }
                    NiftiFocus::B0Mode | NiftiFocus::ConvertButton => Ok(()),
                };
                ns.refresh();
                if let Err(e) = result {
                    self.error_message = Some(e);
                }
            }
            _ => edit_line(&mut ns.cell_text, &mut ns.cursor, key),
        }
    }
}
