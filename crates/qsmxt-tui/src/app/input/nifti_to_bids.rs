//! NIfTI to BIDS: loose NIfTI images (files or folders of them) turned into a dataset through the
//! mapping `qsmxt nifti-convert` uses ([`qsmxt_io::nifti::mapping`]): QSMxT proposes where each
//! image goes (magnitude or phase, subject, session, run, echo) and its echo times, field strength
//! and B0 direction, saying where each guess came from; the user changes what is wrong and fills
//! in what is missing, sees what is still in the way, and converts.
//!
//! Many subjects are edited together ([`qsmxt_io::nifti::batch`]): images grouped under their
//! subject (collapsed when there are many), marked and changed at once, filtered; echo times one
//! row per acquisition; field strength and B0 one value for all; subject labels renumbered or
//! taken from folders or names in one step. The keys are in `nifti_keys.rs`.

use super::*;
use qsmxt_io::nifti::batch::{self, EchoGroup};
use qsmxt_io::nifti::mapping::{self, Issue, Mapping, Role, Source};
use std::collections::BTreeSet;

/// Whether B0 is taken from each image's orientation unless the sidecars or the user give it
/// (QSMxT's own default for images without `B0_dir`); otherwise 0, 0, 1.
pub const B0_FROM_ORIENTATION_BY_DEFAULT: bool = true;

/// More subjects than this start collapsed, one row each.
const COLLAPSE_ABOVE: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NiftiFocus {
    /// The counts line, whose Enter edits the filter.
    Filter,
    /// A subject's header row (index into [`NiftiState::subjects`]).
    Subject(usize),
    /// An image's row in the table (its column is [`NiftiState::col`]).
    File(usize),
    /// A row of echo times: one per acquisition group, then one for all groups when there are
    /// several.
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

/// A row of the image table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NiftiRow {
    Subject(usize),
    File(usize),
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
    /// The images marked for changing together.
    pub marked: BTreeSet<usize>,
    /// Only images whose path or subject has this in it are listed.
    pub filter: String,
    /// The subjects shown as one row.
    pub collapsed: BTreeSet<String>,
    /// The echo-time groups, and the text of each row (the groups', then "all" when several).
    pub echo_groups: Vec<EchoGroup>,
    pub echo_texts: Vec<String>,
    pub field_strength: String,
    pub b0_from_orientation: bool,
    pub b0_direction: String,
    pub focus: NiftiFocus,
    pub editing: bool,
    /// The text of the cell or field being edited.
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
            marked: BTreeSet::new(),
            filter: String::new(),
            collapsed: BTreeSet::new(),
            echo_groups: Vec::new(),
            echo_texts: Vec::new(),
            field_strength: String::new(),
            b0_from_orientation: B0_FROM_ORIENTATION_BY_DEFAULT,
            b0_direction: "0, 0, 1".to_string(),
            focus: NiftiFocus::ConvertButton,
            editing: false,
            cell_text: String::new(),
            cursor: 0,
            scroll_offset: 0,
            convert_status: ConvertStatus::Idle,
            convert_log: Vec::new(),
        }
    }
}

pub(crate) fn ms_list(tes: &[Option<f64>]) -> String {
    tes.iter().map(|t| t.map_or("?".to_string(), mapping::fmt_ms)).collect::<Vec<_>>().join(", ")
}

pub(crate) fn b0_text(b: [f64; 3]) -> String {
    b.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")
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
        self.marked.clear();
        self.collapsed.clear();
        self.scan_error = None;
        self.convert_status = ConvertStatus::Idle;
        self.convert_log.clear();
        let inputs = self.inputs();
        if !inputs.is_empty() {
            match qsmxt_io::nifti::propose::propose(&inputs) {
                Ok(p) => {
                    self.ambiguous = p.ambiguous;
                    let mut m = p.mapping;
                    // B0 from each image's orientation unless the sidecars give it.
                    if !B0_FROM_ORIENTATION_BY_DEFAULT && batch::b0_directions(&m).iter().all(|b| b.value.is_none()) {
                        batch::set_b0_direction(&mut m, Some([0.0, 0.0, 1.0]));
                    }
                    self.mapping = Some(m);
                }
                Err(e) => self.scan_error = Some(e.to_string()),
            }
        }
        self.take_shared_values();
        let subjects = self.subjects();
        if subjects.len() > COLLAPSE_ABOVE {
            self.collapsed = subjects.into_iter().collect();
        }
        self.focus = if self.mapping.is_some() { NiftiFocus::Filter } else { NiftiFocus::ConvertButton };
        self.refresh();
    }

    /// The field strength and B0 fields from the mapping: its one value, when all images share it.
    pub(crate) fn take_shared_values(&mut self) {
        let Some(m) = &self.mapping else { return };
        self.field_strength = match batch::field_strengths(m).as_slice() {
            [one] => one.value.map(mapping::fmt_ms).unwrap_or_default(),
            _ => String::new(),
        };
        match batch::b0_directions(m).as_slice() {
            [one] => {
                self.b0_from_orientation = one.value.is_none();
                if let Some(b) = one.value {
                    self.b0_direction = b0_text(b);
                }
            }
            _ => self.b0_from_orientation = false,
        }
    }

    /// What is still in the way, and the rows, after a change.
    pub fn refresh(&mut self) {
        if let Some(m) = &mut self.mapping {
            m.refresh();
            self.issues = mapping::check(m);
            self.echo_groups = batch::echo_groups(m);
        } else {
            self.echo_groups.clear();
        }
        self.echo_texts = self.echo_groups.iter().map(|g| ms_list(&g.echo_times_ms)).collect();
        if self.echo_groups.len() > 1 {
            self.echo_texts.push(String::new());
        }
        let items = self.focusable_items();
        if !items.contains(&self.focus) {
            self.focus = *items.first().unwrap_or(&NiftiFocus::ConvertButton);
        }
    }

    /// The B0 direction the user gives: none (from the images) or the three numbers given.
    pub(crate) fn b0(&self) -> Option<[f64; 3]> {
        if self.b0_from_orientation {
            return None;
        }
        let v: Vec<f64> = self.b0_direction.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        v.try_into().ok()
    }

    /// Every image, in the mapping's order.
    pub fn files(&self) -> &[mapping::MappedFile] {
        self.mapping.as_ref().map_or(&[], |m| m.files.as_slice())
    }

    /// The subjects, in the order of their first image.
    pub fn subjects(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for f in self.files() {
            if !out.contains(&f.sub) {
                out.push(f.sub.clone());
            }
        }
        out
    }

    /// Whether image `i` passes the filter.
    fn shown(&self, i: usize) -> bool {
        let needle = self.filter.trim().to_lowercase();
        needle.is_empty() || self.files().get(i).is_some_and(|f| {
            f.path.to_string_lossy().to_lowercase().contains(&needle) || f.sub.to_lowercase().contains(&needle)
        })
    }

    /// The images of subject `k` that the filter shows.
    pub fn images_of(&self, k: usize) -> Vec<usize> {
        let Some(sub) = self.subjects().get(k).cloned() else { return Vec::new() };
        (0..self.files().len()).filter(|&i| self.files()[i].sub == sub && self.shown(i)).collect()
    }

    /// The table's rows: each subject's header (when there are several) and its images (unless
    /// collapsed), as the filter leaves them.
    pub fn rows(&self) -> Vec<NiftiRow> {
        let subjects = self.subjects();
        let headers = subjects.len() > 1;
        let mut rows = Vec::new();
        for (k, sub) in subjects.iter().enumerate() {
            let images = self.images_of(k);
            if images.is_empty() {
                continue;
            }
            if headers {
                rows.push(NiftiRow::Subject(k));
            }
            if !headers || !self.collapsed.contains(sub) {
                rows.extend(images.into_iter().map(NiftiRow::File));
            }
        }
        rows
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

    /// The first phase image (its sidecar says the manufacturer and readout, for the rules).
    pub fn first_phase(&self) -> Option<&std::path::Path> {
        self.files().iter().find(|f| f.role == Role::Phase).map(|f| f.path.as_path())
    }

    /// The rows of echo times: one per group, then "all groups" when there are several.
    pub fn echo_rows(&self) -> usize {
        self.echo_groups.len() + usize::from(self.echo_groups.len() > 1)
    }

    pub fn focusable_items(&self) -> Vec<NiftiFocus> {
        if self.mapping.is_none() {
            return vec![NiftiFocus::ConvertButton];
        }
        let mut items = vec![NiftiFocus::Filter];
        items.extend(self.rows().into_iter().map(|r| match r {
            NiftiRow::Subject(k) => NiftiFocus::Subject(k),
            NiftiRow::File(i) => NiftiFocus::File(i),
        }));
        items.extend((0..self.echo_rows()).map(NiftiFocus::EchoTimes));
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

    /// The images a change on the focused row applies to: the marked ones when the row is one of
    /// them (or a subject's header: its images), else that image alone.
    pub(crate) fn targets(&self) -> Vec<usize> {
        match self.focus {
            NiftiFocus::File(i) if self.marked.contains(&i) => self.marked.iter().copied().collect(),
            NiftiFocus::File(i) => vec![i],
            NiftiFocus::Subject(k) => self.images_of(k),
            _ => Vec::new(),
        }
    }

    /// Sets a cell of the images in `targets` from the user's text.
    pub(crate) fn set_cell(&mut self, targets: &[usize], col: NiftiCol, text: &str) -> Result<(), String> {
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
        let echo = if col == NiftiCol::Echo && !text.is_empty() {
            Some(text.parse::<u32>().ok().filter(|&e| e > 0).ok_or("an echo is a number from 1")?)
        } else {
            None
        };
        let value = match col {
            NiftiCol::Sub => Some(label("subject")?.ok_or("a subject label is needed")?),
            NiftiCol::Ses => label("session")?,
            NiftiCol::Run => label("run")?,
            NiftiCol::Role | NiftiCol::Echo => None,
        };
        let Some(m) = self.mapping.as_mut() else { return Ok(()) };
        for &i in targets {
            let Some(f) = m.files.get_mut(i) else { continue };
            match col {
                NiftiCol::Role => {}
                NiftiCol::Sub => f.sub = value.clone().unwrap_or_default(),
                NiftiCol::Ses => f.ses = value.clone(),
                NiftiCol::Run => f.run = value.clone(),
                NiftiCol::Echo => f.echo = echo,
            }
            f.sources.insert(col.key().into(), Source::new("user", mapping::Confidence::High));
        }
        Ok(())
    }

    /// The images in `targets` get `role`.
    pub(crate) fn set_role(&mut self, targets: &[usize], role: Role) {
        let Some(m) = self.mapping.as_mut() else { return };
        for &i in targets {
            if let Some(f) = m.files.get_mut(i) {
                f.role = role;
                f.sources.insert("role".into(), Source::new("user", mapping::Confidence::High));
            }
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

    /// How many images, of how many, subjects and marks: the table's counts line.
    pub fn counts(&self) -> String {
        let used = self.files().iter().filter(|f| f.role != Role::Other).count();
        let subjects = self.subjects().len();
        let mut s = format!("{used} of {} images used · {subjects} subject{}", self.files().len(), if subjects == 1 { "" } else { "s" });
        if !self.marked.is_empty() {
            s.push_str(&format!(" · {} marked", self.marked.len()));
        }
        s
    }

    /// What will be written, in one line.
    pub fn summary(&self) -> Option<String> {
        let m = self.mapping.as_ref()?;
        let included: Vec<&mapping::MappedFile> = m.files.iter().filter(|f| f.role != Role::Other).collect();
        let subjects: BTreeSet<&str> = included.iter().map(|f| f.sub.as_str()).collect();
        let scans = m.acquisitions().len();
        let field = match batch::field_strengths(m).as_slice() {
            [one] => one.value.map_or("? T".to_string(), |b| format!("{} T", mapping::fmt_ms(b))),
            many => format!("{} field strengths", many.len()),
        };
        let b0 = match batch::b0_directions(m).as_slice() {
            [one] if one.value.is_none() => "B0 from orientation",
            [_] => "B0 given",
            _ => "B0 differs",
        };
        Some(format!("{} images → {} subject{}, {} scan{} · {field} · {b0} → {}", included.len(), subjects.len(),
            if subjects.len() == 1 { "" } else { "s" }, scans, if scans == 1 { "" } else { "s" }, self.target().display()))
    }
}
