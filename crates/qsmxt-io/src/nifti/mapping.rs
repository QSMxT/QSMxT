//! Loose NIfTI images → a BIDS dataset, through a mapping a person can read and edit.
//!
//! [`propose`](super::propose::propose) guesses each file's place in BIDS (magnitude or phase,
//! subject, session, run, echo) and its acquisition details (echo time, field strength, B0
//! direction), saying where each guess came from. The mapping is printed as JSON
//! (`qsmxt nifti-convert --dry-run --json`), edited by a person or a front end, read back
//! ([`read_mapping`], JSON or TSV) and written as a dataset ([`write_bids`]). [`check`] lists what
//! is still missing or contradictory; nothing is written while it lists anything.

use fs_err as fs;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::dicom::convert::nii_to_json_path;
use crate::error::QsmxtError;

/// What a file is in the dataset. `Other` files are left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Magnitude,
    Phase,
    Other,
}

impl Role {
    /// The BIDS `part-` value.
    pub fn part(self) -> Option<&'static str> {
        match self {
            Role::Magnitude => Some("mag"),
            Role::Phase => Some("phase"),
            Role::Other => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

/// Where a value came from: `sidecar`, `bids-name`, `name`, `folder`, `header`, `values`,
/// `order`, `default` or `user`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub from: String,
    pub confidence: Confidence,
}

impl Source {
    pub fn new(from: &str, confidence: Confidence) -> Self {
        Self { from: from.to_string(), confidence }
    }
}

/// How a phase image's values are stored. QSMxT scales phase to radians when it runs, so this is
/// information, not something to fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PhaseUnits {
    /// Within −π..π.
    Radians,
    /// Within 0..2π.
    RadiansPositive,
    /// Anything else, such as scanner integers (−4096..4095 or 0..4095).
    Scaled,
}

/// One image (or one volume of a 4D image) and where it goes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MappedFile {
    pub path: PathBuf,
    /// The volume of a 4D image (0-based); `None` for a 3D image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<usize>,
    pub role: Role,
    #[serde(default = "default_subject")]
    pub sub: String,
    #[serde(default)]
    pub ses: Option<String>,
    #[serde(default)]
    pub acq: Option<String>,
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub echo: Option<u32>,
    #[serde(default)]
    pub echo_time_ms: Option<f64>,
    /// Overrides the mapping's field strength for this file.
    #[serde(default)]
    pub field_strength_t: Option<f64>,
    /// Overrides the mapping's B0 direction for this file.
    #[serde(default)]
    pub b0_dir: Option<[f64; 3]>,
    // Written for readers of the mapping; recomputed, never read back.
    #[serde(default, skip_deserializing)]
    pub part: Option<String>,
    #[serde(default, skip_deserializing)]
    pub target: Option<String>,
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub sidecar: Option<PathBuf>,
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub dims: Option<Vec<usize>>,
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub value_range: Option<[f64; 2]>,
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub phase_units: Option<PhaseUnits>,
    /// The sidecar's protocol (ProtocolName, else SeriesDescription), which tells acquisitions
    /// apart.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    /// Where `role`, `sub`, `ses`, `run`, `echo` and `echo_time_ms` came from.
    #[serde(default, skip_deserializing)]
    pub sources: BTreeMap<String, Source>,
}

fn default_subject() -> String {
    "01".to_string()
}

impl MappedFile {
    /// A file with nothing known about it but its role.
    pub fn new(path: PathBuf, volume: Option<usize>, role: Role) -> Self {
        Self {
            path, volume, role, sub: default_subject(), ses: None, acq: None, run: None, echo: None,
            echo_time_ms: None, field_strength_t: None, b0_dir: None, part: None, target: None,
            sidecar: None, dims: None, value_range: None, phase_units: None, protocol: None, sources: BTreeMap::new(),
        }
    }

    /// The scan this file belongs to (all but echo and part).
    pub fn scan_key(&self) -> String {
        bids_stem(&self.sub, self.ses.as_deref(), self.acq.as_deref(), self.run.as_deref())
    }

    fn label(&self) -> String {
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match self.volume {
            Some(v) => format!("{name} (volume {})", v + 1),
            None => name,
        }
    }

    /// Its path in the dataset, relative to the dataset's root; `None` while its echo is unknown
    /// or it is left out.
    pub fn target_path(&self) -> Option<String> {
        let part = self.role.part()?;
        let echo = self.echo?;
        let ext = if self.volume.is_none() && !is_gz(&self.path) { "nii" } else { "nii.gz" };
        let mut dir = format!("sub-{}", self.sub);
        if let Some(ses) = &self.ses {
            dir.push_str(&format!("/ses-{ses}"));
        }
        Some(format!("{dir}/anat/{}_echo-{echo}_part-{part}_MEGRE.{ext}", self.scan_key()))
    }
}

fn is_gz(path: &Path) -> bool {
    path.to_string_lossy().to_ascii_lowercase().ends_with(".gz")
}

fn bids_stem(sub: &str, ses: Option<&str>, acq: Option<&str>, run: Option<&str>) -> String {
    let mut s = format!("sub-{sub}");
    for (key, value) in [("ses", ses), ("acq", acq), ("run", run)] {
        if let Some(v) = value {
            s.push_str(&format!("_{key}-{v}"));
        }
    }
    s
}

/// One scan of a mapping: its key (`sub-01_acq-nifti`), its echo numbers in order, and each
/// echo's time in ms where known.
#[derive(Debug, Clone, PartialEq)]
pub struct Acquisition {
    pub key: String,
    pub echoes: Vec<u32>,
    pub echo_times_ms: Vec<Option<f64>>,
}

/// Whether every scan has the same echoes at the same times (then one set of echo times can be
/// given for all).
pub fn same_echo_times(acquisitions: &[Acquisition]) -> bool {
    acquisitions.windows(2).all(|w| w[0].echoes == w[1].echoes && w[0].echo_times_ms == w[1].echo_times_ms)
}

/// Something still missing, contradictory or uncertain, with the files it is about (indices into
/// [`Mapping::files`]).
#[derive(Debug, Clone, Serialize)]
pub struct Issue {
    /// `echo_time`, `field_strength`, `echo`, `entity`, `duplicate`, `grid`, `echo_times`,
    /// `magnitude`, `phase` or `role`.
    pub what: String,
    pub message: String,
    pub files: Vec<usize>,
}

/// Every file's place in the dataset, and the acquisition details they share.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mapping {
    /// The field strength in tesla, for files without their own.
    #[serde(default)]
    pub field_strength_t: Option<f64>,
    /// The direction of B0 in the image's voxel axes; `None` takes it from the image's
    /// orientation (QSMxT's default for images without `B0_dir`).
    #[serde(default)]
    pub b0_dir: Option<[f64; 3]>,
    pub files: Vec<MappedFile>,
    #[serde(default, skip_deserializing)]
    pub sources: BTreeMap<String, Source>,
}

impl Mapping {
    /// Fills in each file's derived fields (part, target) after an edit.
    pub fn refresh(&mut self) {
        for f in &mut self.files {
            f.part = f.role.part().map(str::to_string);
            f.target = f.target_path();
        }
    }

    /// The scans of a mapping (its acquisitions): each one's echoes and their echo times.
    pub fn acquisitions(&self) -> Vec<Acquisition> {
        let mut by_key: BTreeMap<String, BTreeMap<u32, Option<f64>>> = BTreeMap::new();
        for (_, f) in self.included() {
            let Some(echo) = f.echo else { continue };
            let te = by_key.entry(f.scan_key()).or_default().entry(echo).or_insert(None);
            if te.is_none() {
                *te = f.echo_time_ms;
            }
        }
        by_key.into_iter().map(|(key, echoes)| Acquisition {
            key, echoes: echoes.keys().copied().collect(), echo_times_ms: echoes.values().copied().collect(),
        }).collect()
    }

    /// Sets the echo times of one scan (`key`), or of every scan (`None`), in its echoes' order:
    /// one time per echo, in ms.
    pub fn set_echo_times(&mut self, key: Option<&str>, tes_ms: &[f64]) -> Result<(), String> {
        let acquisitions = self.acquisitions();
        let chosen: Vec<&Acquisition> = acquisitions.iter().filter(|a| key.is_none_or(|k| a.key == k)).collect();
        if chosen.is_empty() {
            return Err("no scan with echoes to set".into());
        }
        for a in &chosen {
            if a.echoes.len() != tes_ms.len() {
                return Err(format!("{} has {} echoes: give {} echo times", a.key, a.echoes.len(), a.echoes.len()));
            }
        }
        for f in &mut self.files {
            let Some(a) = chosen.iter().find(|a| a.key == f.scan_key()) else { continue };
            if f.role == Role::Other {
                continue;
            }
            if let Some(i) = f.echo.and_then(|e| a.echoes.iter().position(|&x| x == e)) {
                f.echo_time_ms = Some(tes_ms[i]);
                f.sources.insert("echo_time_ms".into(), Source::new("user", Confidence::High));
            }
        }
        Ok(())
    }

    fn included(&self) -> impl Iterator<Item = (usize, &MappedFile)> {
        self.files.iter().enumerate().filter(|(_, f)| f.role != Role::Other)
    }
}

/// What still stands between the mapping and a dataset QSMxT can run: missing values first, then
/// contradictions. An empty list means [`write_bids`] will write it.
pub fn check(m: &Mapping) -> Vec<Issue> {
    let mut issues = Vec::new();
    let issue = |what: &str, message: String, files: Vec<usize>| Issue { what: what.into(), message, files };
    if m.included().next().is_none() {
        issues.push(issue("phase", "No magnitude or phase images are included.".into(), vec![]));
        return issues;
    }
    let bad_label = |s: &str| s.is_empty() || !s.chars().all(|c| c.is_ascii_alphanumeric());
    for (i, f) in m.included() {
        let labels = [("subject", Some(&f.sub)), ("session", f.ses.as_ref()), ("acquisition", f.acq.as_ref()), ("run", f.run.as_ref())];
        for (what, value) in labels {
            if let Some(v) = value.filter(|v| bad_label(v)) {
                issues.push(issue("entity", format!("{}: the {what} label \"{v}\" must be letters and digits only.", f.label()), vec![i]));
            }
        }
    }
    let no_echo: Vec<usize> = m.included().filter(|(_, f)| f.echo.is_none()).map(|(i, _)| i).collect();
    if !no_echo.is_empty() {
        issues.push(issue("echo", format!("{} not have an echo number.", count_files(no_echo.len(), "does", "do")), no_echo));
    }
    let no_te: Vec<usize> = m.included().filter(|(_, f)| f.echo_time_ms.is_none()).map(|(i, _)| i).collect();
    if !no_te.is_empty() {
        issues.push(issue("echo_time", format!("{} no echo time: there is no JSON sidecar with EchoTime, and none in the header or name. Give the echo times in ms.", count_files(no_te.len(), "has", "have")), no_te));
    }
    let no_field: Vec<usize> = m.included().filter(|(_, f)| f.field_strength_t.or(m.field_strength_t).is_none()).map(|(i, _)| i).collect();
    if !no_field.is_empty() {
        issues.push(issue("field_strength", "The field strength (T) is not known: no sidecar has MagneticFieldStrength. Give it in tesla.".into(), no_field));
    }
    for (i, f) in m.included() {
        if f.echo_time_ms.is_some_and(|t| !(t > 0.0 && t < 1000.0)) {
            issues.push(issue("echo_time", format!("{}: an echo time must be between 0 and 1000 ms.", f.label()), vec![i]));
        }
        if f.field_strength_t.or(m.field_strength_t).is_some_and(|b| !(b > 0.0 && b <= 30.0)) {
            issues.push(issue("field_strength", format!("{}: a field strength must be between 0 and 30 T.", f.label()), vec![i]));
        }
    }
    let mut targets: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, f) in m.included() {
        if let Some(t) = f.target_path() {
            targets.entry(t.replace(".nii.gz", ".nii")).or_default().push(i);
        }
    }
    let mut dup: Vec<_> = targets.into_iter().filter(|(_, v)| v.len() > 1).collect();
    dup.sort();
    for (target, files) in dup {
        issues.push(issue("duplicate", format!("{} files would all be {target}: give them different echoes, runs or subjects, or leave some out.", files.len()), files));
    }
    issues.extend(scan_issues(m));
    issues
}

fn count_files(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 file {one}") } else { format!("{n} files {many}") }
}

/// Per scan: phase present, echo times that rise with the echo number and agree between
/// magnitude and phase, and one image grid.
fn scan_issues(m: &Mapping) -> Vec<Issue> {
    let mut scans: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, f) in m.included() {
        scans.entry(f.scan_key()).or_default().push(i);
    }
    let mut issues = Vec::new();
    for (key, idx) in scans {
        let files: Vec<&MappedFile> = idx.iter().map(|&i| &m.files[i]).collect();
        if !files.iter().any(|f| f.role == Role::Phase) {
            issues.push(Issue { what: "phase".into(), message: format!("{key} has magnitude images but no phase: QSM needs the phase."), files: idx.clone() });
        }
        let mut by_echo: BTreeMap<u32, Vec<(usize, f64)>> = BTreeMap::new();
        for (&i, f) in idx.iter().zip(&files) {
            if let (Some(e), Some(t)) = (f.echo, f.echo_time_ms) {
                by_echo.entry(e).or_default().push((i, t));
            }
        }
        for (echo, tes) in &by_echo {
            if tes.iter().any(|(_, t)| (t - tes[0].1).abs() > 1e-6) {
                issues.push(Issue { what: "echo_times".into(), message: format!("{key}: echo {echo}'s images have different echo times."), files: tes.iter().map(|(i, _)| *i).collect() });
            }
        }
        let firsts: Vec<(u32, f64)> = by_echo.iter().map(|(e, v)| (*e, v[0].1)).collect();
        if firsts.windows(2).any(|w| w[1].1 <= w[0].1) {
            issues.push(Issue { what: "echo_times".into(), message: format!("{key}: echo times must rise with the echo number ({} ms).", firsts.iter().map(|(_, t)| fmt_ms(*t)).collect::<Vec<_>>().join(", ")), files: idx.clone() });
        }
        let grids: Vec<&Vec<usize>> = files.iter().filter_map(|f| f.dims.as_ref()).collect();
        if grids.iter().any(|g| g[..3.min(g.len())] != grids[0][..3.min(grids[0].len())]) {
            issues.push(Issue { what: "grid".into(), message: format!("{key}: its images are not all the same size, so they are not from one scan."), files: idx.clone() });
        }
    }
    issues
}

/// A number of milliseconds (or tesla) as people write it: `4.92`, `20`.
pub fn fmt_ms(t: f64) -> String {
    let r = (t * 1000.0).round() / 1000.0;
    format!("{r}")
}

/// Reads a mapping a person edited: the JSON `--dry-run --json` prints, or a TSV with a header row
/// naming any of `path volume role sub ses acq run echo echo_time_ms field_strength_t b0_dir`
/// (`path` and `role` required; empty cells are unknown; `b0_dir` as `x,y,z`).
pub fn read_mapping(path: &Path) -> crate::Result<Mapping> {
    let text = fs::read_to_string(path)?;
    let mut m = if text.trim_start().starts_with('{') {
        serde_json::from_str::<Mapping>(&text).map_err(|e| QsmxtError::Config(format!("{} is not a mapping QSMxT can read: {e}.", path.display())))?
    } else {
        read_tsv(&text).map_err(|e| QsmxtError::Config(format!("{}: {e}", path.display())))?
    };
    m.refresh();
    Ok(m)
}

fn read_tsv(text: &str) -> Result<Mapping, String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header: Vec<&str> = lines.next().ok_or("the file is empty.")?.split('\t').map(str::trim).collect();
    for required in ["path", "role"] {
        if !header.contains(&required) {
            return Err(format!("the header row has no \"{required}\" column."));
        }
    }
    let mut files = Vec::new();
    for (n, line) in lines.enumerate() {
        let cells: HashMap<&str, &str> = header.iter().copied().zip(line.split('\t').map(str::trim)).filter(|(_, v)| !v.is_empty()).collect();
        let row = n + 2;
        let num = |key: &str| -> Result<Option<f64>, String> {
            cells.get(key).map(|v| v.parse::<f64>().map_err(|_| format!("row {row}: {key} \"{v}\" is not a number."))).transpose()
        };
        let role = match cells.get("role").map(|r| r.to_ascii_lowercase()) {
            Some(r) if r == "magnitude" || r == "mag" => Role::Magnitude,
            Some(r) if r == "phase" => Role::Phase,
            Some(r) if r == "other" || r == "skip" => Role::Other,
            r => return Err(format!("row {row}: role must be magnitude, phase or other, not {:?}.", r.unwrap_or_default())),
        };
        let mut f = MappedFile::new(PathBuf::from(cells.get("path").ok_or(format!("row {row} has no path."))?), num("volume")?.map(|v| v as usize), role);
        if let Some(s) = cells.get("sub") {
            f.sub = s.to_string();
        }
        f.ses = cells.get("ses").map(|s| s.to_string());
        f.acq = cells.get("acq").map(|s| s.to_string());
        f.run = cells.get("run").map(|s| s.to_string());
        f.echo = num("echo")?.map(|e| e as u32);
        f.echo_time_ms = num("echo_time_ms")?;
        f.field_strength_t = num("field_strength_t")?;
        if let Some(b0) = cells.get("b0_dir") {
            let v: Vec<f64> = b0.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            f.b0_dir = Some(v.try_into().map_err(|_| format!("row {row}: b0_dir must be three numbers, x,y,z."))?);
        }
        files.push(f);
    }
    Ok(Mapping { field_strength_t: None, b0_dir: None, files, sources: BTreeMap::new() })
}

/// Writes the mapped images and their sidecars under `bids_dir`, with `dataset_description.json`
/// when there is none. Refuses, writing nothing, while [`check`] lists anything. Returns the
/// paths written.
pub fn write_bids(m: &Mapping, bids_dir: &Path) -> crate::Result<Vec<PathBuf>> {
    let issues = check(m);
    if !issues.is_empty() {
        let list: Vec<String> = issues.iter().map(|i| format!("  - {}", i.message)).collect();
        return Err(QsmxtError::Config(format!("The mapping is not complete:\n{}", list.join("\n"))));
    }
    let in_place = in_place(m, bids_dir)?;
    let mut written = Vec::new();
    let mut volumes: HashMap<PathBuf, qsm_core::io::Nifti4d> = HashMap::new();
    for (i, f) in m.included() {
        let dest = bids_dir.join(f.target_path().expect("checked: every included file has an echo"));
        fs::create_dir_all(dest.parent().expect("a path under the dataset"))?;
        match f.volume {
            None if in_place.contains(&i) => {}
            None => {
                fs::copy(&f.path, &dest)?;
            }
            Some(v) => {
                if let std::collections::hash_map::Entry::Vacant(e) = volumes.entry(f.path.clone()) {
                    e.insert(load_4d(&f.path)?);
                }
                let (data, (nx, ny, nz, nt), voxel, affine) = &volumes[&f.path];
                if v >= *nt {
                    return Err(QsmxtError::NiftiIo(format!("{} has {nt} volumes, not {}.", f.path.display(), v + 1)));
                }
                let n = nx * ny * nz;
                crate::nifti::write::write_volume(&dest, &data[v * n..(v + 1) * n], (*nx, *ny, *nz), *voxel, affine)?;
            }
        }
        write_sidecar(f, m, &dest)?;
        written.push(dest);
    }
    write_description(bids_dir)?;
    Ok(written)
}

/// The files already at their place in the dataset, which are left as they are (copying a file
/// onto itself empties it). Refuses when any other destination is one of the inputs, which
/// would be overwritten before it is read. Paths are compared resolved, so symlinks and relative
/// paths to one file count as that file (where the system resolves them; WASI does not).
fn in_place(m: &Mapping, bids_dir: &Path) -> crate::Result<Vec<usize>> {
    let resolved = |p: &Path| std::fs::canonicalize(p).or_else(|_| std::path::absolute(p)).ok().filter(|_| p.exists());
    let inputs: HashMap<PathBuf, &MappedFile> = m.included().filter_map(|(_, f)| Some((resolved(&f.path)?, f))).collect();
    let mut same = Vec::new();
    for (i, f) in m.included() {
        let Some(dest) = resolved(&bids_dir.join(f.target_path().expect("checked: every included file has an echo"))) else { continue };
        match inputs.get(&dest) {
            Some(_) if f.volume.is_none() && resolved(&f.path).as_ref() == Some(&dest) => same.push(i),
            Some(input) => return Err(QsmxtError::Config(format!(
                "{} would be written over {}, which is itself an input. Write the dataset to another folder.",
                f.label(), input.path.display()))),
            None => {}
        }
    }
    Ok(same)
}

fn load_4d(path: &Path) -> crate::Result<qsm_core::io::Nifti4d> {
    let bytes = fs::read(path)?;
    qsm_core::io::load_nifti_4d(&bytes).map_err(|e| QsmxtError::NiftiIo(format!("{}: {e}", path.display())))
}

/// The original sidecar's fields, if it had one, with the mapping's values over them.
fn write_sidecar(f: &MappedFile, m: &Mapping, dest: &Path) -> crate::Result<()> {
    let mut map = fs::read_to_string(nii_to_json_path(&f.path)).ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let te_s = f.echo_time_ms.expect("checked") / 1000.0;
    map.insert("EchoTime".into(), serde_json::json!((te_s * 1e9).round() / 1e9));
    map.insert("MagneticFieldStrength".into(), serde_json::json!(f.field_strength_t.or(m.field_strength_t).expect("checked")));
    if let Some(e) = f.echo {
        map.insert("EchoNumber".into(), serde_json::json!(e));
    }
    match f.b0_dir.or(m.b0_dir) {
        Some(b0) => {
            map.insert("B0_dir".into(), serde_json::json!(b0));
        }
        None => {
            map.remove("B0_dir");
        }
    }
    let json = serde_json::to_string_pretty(&serde_json::Value::Object(map)).unwrap_or_default();
    fs::write(nii_to_json_path(dest), json)?;
    Ok(())
}

fn write_description(bids_dir: &Path) -> crate::Result<()> {
    let desc = bids_dir.join("dataset_description.json");
    if desc.exists() {
        return Ok(());
    }
    let json = serde_json::json!({
        "Name": "QSMxT NIfTI conversion",
        "BIDSVersion": "1.10.0",
        "DatasetType": "raw",
        "GeneratedBy": [{"Name": "qsmxt", "Version": crate::version::describe_version(), "CodeURL": "https://github.com/QSMxT/qsmxt"}]
    });
    fs::write(desc, serde_json::to_string_pretty(&json).unwrap_or_default())?;
    Ok(())
}

#[cfg(test)]
#[path = "mapping_tests.rs"]
mod tests;
