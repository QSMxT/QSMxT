//! The first guess at a [`Mapping`] for loose NIfTI images, from their sidecars, BIDS-like names,
//! folders, headers and, where those say nothing, the range of their values.
//!
//! Each guess records where it came from ([`Source`]). A guess that rests on file order alone, or
//! that the files contradict, is listed as ambiguous for a person to confirm.

use fs_err as fs;
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use super::mapping::{fmt_ms, Confidence, Issue, MappedFile, Mapping, PhaseUnits, Role, Source};
use crate::dicom::convert::nii_to_json_path;
use crate::error::QsmxtError;
use Confidence::{High, Low, Medium};

/// A proposal: the mapping, and the guesses a person should check.
pub struct Proposal {
    pub mapping: Mapping,
    pub ambiguous: Vec<Issue>,
}

fn re(s: &str) -> Regex {
    Regex::new(s).expect("a valid pattern")
}

static PHASE: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^a-z])(?:ph|pha|phs|phase)(?:[^a-z]|$)|phase"));
static MAG: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^a-z])(?:mag|mags|magn|magnitude)(?:[^a-z]|$)|magnitude"));
static OTHER: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^a-z])(?:mask|chi|chimap|qsm|seg|dseg|aseg|t1|t1w|swi|field|fieldmap|r2s|r2star|t2s|t2star|b0|brain|real|imag)(?:[^a-z0-9]|$)"));
static ECHO: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^a-z])(?:e|echo|ec)[-_ ]?(\d{1,2})(?:[^0-9.]|$)"));
static PART_ECHO: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^a-z])(?:mag|magnitude|ph|pha|phase)[-_]?(\d{1,2})(?:[^0-9.]|$)"));
static TE: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^a-z])te[-_=]?(\d+(?:[.p]\d+)?)(ms)?"));
static HEADER_TE: LazyLock<Regex> = LazyLock::new(|| re(r"TE=(\d+(?:\.\d+)?)"));
static SUB: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^a-z])(?:sub|subj|subject)[-_]?(\d+)"));
static SES: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^a-z])(?:ses|session)[-_]?(\d+)"));
static RUN: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^a-z])run[-_]?(\d+)"));

fn is_nifti(path: &Path) -> bool {
    let name = path.to_string_lossy().to_ascii_lowercase();
    name.ends_with(".nii") || name.ends_with(".nii.gz")
}

fn stem(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.strip_suffix(".gz").unwrap_or(&name).strip_suffix(".nii").unwrap_or(&name).to_string()
}

/// The NIfTI images among `inputs`: files as given, folders searched (not their `derivatives`).
pub fn collect_inputs(inputs: &[PathBuf]) -> crate::Result<Vec<PathBuf>> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> crate::Result<()> {
        let mut entries: Vec<PathBuf> = fs::read_dir(dir)?.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() && p.file_name().is_some_and(|n| n != "derivatives") {
                walk(&p, out)?;
            } else if p.is_file() && is_nifti(&p) {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    for input in inputs {
        if input.is_dir() {
            walk(input, &mut out)?;
        } else if input.is_file() {
            out.push(input.clone());
        } else {
            return Err(QsmxtError::Config(format!("{} does not exist.", input.display())));
        }
    }
    out.dedup();
    if out.is_empty() {
        return Err(QsmxtError::Config("No NIfTI images (.nii or .nii.gz) were found.".into()));
    }
    Ok(out)
}

/// What one file says about itself before its values are read.
struct Facts {
    sidecar: Option<serde_json::Value>,
    dims: Vec<usize>,
    descrip: String,
}

fn read_facts(path: &Path) -> Facts {
    let sidecar = fs::read_to_string(nii_to_json_path(path)).ok().and_then(|t| serde_json::from_str(&t).ok());
    let (dims, descrip) = match nifti::NiftiHeader::from_file(path) {
        Ok(h) => {
            let n = (h.dim[0] as usize).clamp(1, 7);
            (h.dim[1..=n].iter().map(|&d| d as usize).collect(), String::from_utf8_lossy(&h.descrip).trim_end_matches('\0').to_string())
        }
        Err(_) => (Vec::new(), String::new()),
    };
    Facts { sidecar, dims, descrip }
}

fn sidecar_role(sidecar: &serde_json::Value) -> Option<Role> {
    let types: Vec<String> = sidecar.get("ImageType")?.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_uppercase)).collect();
    if types.iter().any(|t| t == "P" || t.contains("PHASE")) {
        Some(Role::Phase)
    } else if types.iter().any(|t| t == "M" || t.contains("MAGNITUDE")) {
        Some(Role::Magnitude)
    } else {
        None
    }
}

fn name_role(name: &str) -> Option<Role> {
    match (PHASE.is_match(name), MAG.is_match(name)) {
        (true, false) => Some(Role::Phase),
        (false, true) => Some(Role::Magnitude),
        _ if OTHER.is_match(name) => Some(Role::Other),
        _ => None,
    }
}

fn capture<T: std::str::FromStr>(re: &Regex, name: &str) -> Option<T> {
    re.captures(name)?.get(1)?.as_str().parse().ok()
}

/// The file's (or volume's) role, entities and echo time from everything but its values.
fn describe(path: &Path, volume: Option<usize>, facts: &Facts) -> MappedFile {
    let name = stem(path).to_ascii_lowercase();
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bids = qsmxt_engine::bids::entities::parse_entities(&file_name);
    let mut f = MappedFile::new(path.to_path_buf(), volume, Role::Other);
    fn set(f: &mut MappedFile, key: &str, from: &str, c: Confidence) {
        f.sources.insert(key.to_string(), Source::new(from, c));
    }
    let bids_part = bids.as_ref().and_then(|e| match e.part {
        Some(qsmxt_engine::bids::entities::Part::Magnitude) => Some(Role::Magnitude),
        Some(qsmxt_engine::bids::entities::Part::Phase) => Some(Role::Phase),
        _ => None,
    });
    if let Some(r) = facts.sidecar.as_ref().and_then(sidecar_role) {
        f.role = r;
        set(&mut f, "role", "sidecar", High);
    } else if let Some(r) = bids_part {
        f.role = r;
        set(&mut f, "role", "bids-name", High);
    } else if let Some(r) = name_role(&name) {
        f.role = r;
        set(&mut f, "role", "name", Medium);
    }
    // Entities: a BIDS name, then sub-/ses- folders, then words in the name.
    let folders: Vec<String> = path.parent().map(|p| p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    let folder = |key: &str| folders.iter().rev().find_map(|c| c.strip_prefix(&format!("{key}-")).map(str::to_string));
    if let Some(e) = &bids {
        f.sub = e.subject.clone();
        f.ses = e.session.clone();
        f.acq = e.acquisition.clone();
        f.run = e.run.clone();
        for key in ["sub", "ses", "acq", "run"] {
            set(&mut f, key, "bids-name", High);
        }
    } else {
        f.acq = Some("nifti".into());
        if let Some(s) = folder("sub") {
            f.sub = s;
            set(&mut f, "sub", "folder", High);
        } else if let Some(s) = capture::<u32>(&SUB, &name) {
            f.sub = format!("{s:02}");
            set(&mut f, "sub", "name", Medium);
        } else {
            set(&mut f, "sub", "default", Low);
        }
        if let Some(s) = folder("ses") {
            f.ses = Some(s);
            set(&mut f, "ses", "folder", High);
        } else if let Some(s) = capture::<u32>(&SES, &name) {
            f.ses = Some(s.to_string());
            set(&mut f, "ses", "name", Medium);
        }
        if let Some(r) = capture::<u32>(&RUN, &name) {
            f.run = Some(r.to_string());
            set(&mut f, "run", "name", Medium);
        }
    }
    let sidecar_num = |key: &str| facts.sidecar.as_ref().and_then(|s| s.get(key)).and_then(|v| match (v.as_array(), volume) {
        (Some(a), Some(i)) => a.get(i).and_then(|x| x.as_f64()),
        (Some(_), None) => None,
        (None, _) => v.as_f64(),
    });
    // Echo number.
    let te_in_name = TE.captures(&name).map(|c| (c[1].replace('p', "."), c.get(2).is_some()));
    if let Some(e) = bids.as_ref().and_then(|e| e.echo) {
        f.echo = Some(e);
        set(&mut f, "echo", "bids-name", High);
    } else if let Some(e) = volume {
        f.echo = Some(e as u32 + 1);
        set(&mut f, "echo", "order", Medium);
    } else if let Some(e) = sidecar_num("EchoNumber") {
        f.echo = Some(e as u32);
        set(&mut f, "echo", "sidecar", High);
    } else if let Some(e) = capture::<u32>(&ECHO, &name).or_else(|| capture(&PART_ECHO, &name)) {
        f.echo = Some(e);
        set(&mut f, "echo", "name", Medium);
    } else if let Some((n, false)) = te_in_name.as_ref().filter(|(n, _)| !n.contains('.')) {
        f.echo = n.parse().ok();
        set(&mut f, "echo", "name", Low);
    }
    // Echo time.
    if let Some(te) = sidecar_num("EchoTime") {
        f.echo_time_ms = Some(te * 1000.0);
        set(&mut f, "echo_time_ms", "sidecar", High);
    } else if let Some(te) = capture::<f64>(&HEADER_TE, &facts.descrip).filter(|_| volume.is_none()) {
        f.echo_time_ms = Some(te);
        set(&mut f, "echo_time_ms", "header", Medium);
    } else if let Some((n, _)) = te_in_name.filter(|(n, ms)| *ms || n.contains('.')) {
        f.echo_time_ms = n.parse().ok();
        set(&mut f, "echo_time_ms", "name", Low);
    }
    f.field_strength_t = sidecar_num("MagneticFieldStrength");
    f.b0_dir = facts.sidecar.as_ref().and_then(|s| s.get("B0_dir")?.as_array()?.iter().map(|v| v.as_f64()).collect::<Option<Vec<f64>>>()?.try_into().ok());
    f.sidecar = facts.sidecar.as_ref().map(|_| nii_to_json_path(path));
    f.dims = Some(facts.dims.iter().take(3).copied().collect()).filter(|d: &Vec<usize>| !d.is_empty());
    f.protocol = facts.sidecar.as_ref()
        .and_then(|s| ["ProtocolName", "SeriesDescription"].iter().find_map(|k| s.get(*k).and_then(|v| v.as_str())))
        .map(str::to_string).filter(|p| !p.is_empty());
    f
}

/// The finite minimum and maximum of an image's values, and whether every value is an integer.
fn value_range(path: &Path) -> Option<([f64; 2], bool)> {
    let bytes = fs::read(path).ok()?;
    let (data, ..) = qsm_core::io::load_nifti_4d(&bytes).ok()?;
    let mut range = [f64::INFINITY, f64::NEG_INFINITY];
    let mut integers = true;
    for v in data.into_iter().filter(|v| v.is_finite()) {
        range = [range[0].min(v), range[1].max(v)];
        integers &= v.fract() == 0.0;
    }
    (range[0] <= range[1]).then_some((range, integers))
}

const PI: f64 = std::f64::consts::PI;
const TOL: f64 = 0.05;

fn phase_units([min, max]: [f64; 2]) -> PhaseUnits {
    if min >= -PI - TOL && max <= PI + TOL {
        PhaseUnits::Radians
    } else if min >= -TOL && max <= 2.0 * PI + TOL {
        PhaseUnits::RadiansPositive
    } else {
        PhaseUnits::Scaled
    }
}

/// What the values say: negative values are never magnitude, and floats spanning 0..2π are phase.
fn role_from_values([min, max]: [f64; 2], integers: bool) -> Role {
    let spans_turn = !integers && min < 0.5 && max > 2.0 * PI - 0.5 && max <= 2.0 * PI + TOL;
    if min < -0.5 || spans_turn { Role::Phase } else { Role::Magnitude }
}

fn natural_key(s: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut digits = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            if !digits.is_empty() {
                out.push((std::mem::take(&mut text), digits.parse().unwrap_or(0)));
                digits.clear();
            }
            text.push(c);
        }
    }
    out.push((text, digits.parse().unwrap_or(0)));
    out
}

/// The first guess at a mapping for the NIfTI images in `inputs` (files, or folders to search).
pub fn propose(inputs: &[PathBuf]) -> crate::Result<Proposal> {
    let paths = collect_inputs(inputs)?;
    let mut ambiguous = Vec::new();
    let mut files = Vec::new();
    for path in &paths {
        let facts = read_facts(path);
        let volumes = facts.dims.get(3).copied().filter(|&n| n > 1);
        let mut entries: Vec<MappedFile> = match volumes {
            Some(n) => (0..n).map(|v| describe(path, Some(v), &facts)).collect(),
            None => vec![describe(path, None, &facts)],
        };
        let confident = entries[0].sources.get("role").is_some_and(|s| s.confidence == High);
        if !confident || entries[0].role == Role::Phase {
            if let Some((range, integers)) = value_range(path) {
                let by_values = role_from_values(range, integers);
                for f in &mut entries {
                    f.value_range = Some(range);
                    if !f.sources.contains_key("role") {
                        f.role = by_values;
                        f.sources.insert("role".into(), Source::new("values", Low));
                    }
                    if f.role == Role::Phase {
                        f.phase_units = Some(phase_units(range));
                    }
                }
                if entries[0].role == Role::Magnitude && by_values == Role::Phase && entries[0].sources["role"].from == "name" {
                    ambiguous.push(Issue { what: "role".into(), message: format!("{} is named like a magnitude image but has negative values, as phase does.", entries[0].path.display()), files: vec![] });
                }
            }
        }
        files.extend(entries);
    }
    let mut mapping = Mapping { field_strength_t: None, b0_dir: None, files, sources: BTreeMap::new() };
    subjects_from_folders(&mut mapping);
    subjects_from_prefixes(&mut mapping);
    echoes_from_order(&mut mapping, &mut ambiguous);
    echo_times_from_partner(&mut mapping);
    shared_acquisition(&mut mapping, &mut ambiguous);
    for (i, f) in mapping.files.iter().enumerate() {
        if f.sources.get("role").is_some_and(|s| s.confidence == Low) {
            ambiguous.push(Issue { what: "role".into(), message: format!("{} was taken as {} from its values alone; check it.", label(f), if f.role == Role::Phase { "phase" } else { "magnitude" }), files: vec![i] });
        }
    }
    for issue in &mut ambiguous {
        if issue.files.is_empty() {
            issue.files = mapping.files.iter().enumerate().filter(|(_, f)| issue.message.contains(&*f.path.to_string_lossy())).map(|(i, _)| i).collect();
        }
    }
    mapping.refresh();
    Ok(Proposal { mapping, ambiguous })
}

fn label(f: &MappedFile) -> String {
    let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match f.volume {
        Some(v) => format!("{name} (volume {})", v + 1),
        None => name,
    }
}

/// Images that only a folder tells apart: when several folders each hold phase images and
/// nothing else names the subject, each folder is a subject.
fn subjects_from_folders(m: &mut Mapping) {
    let defaulted = |f: &MappedFile| f.sources.get("sub").is_some_and(|s| s.from == "default");
    let mut folders: Vec<PathBuf> = m.files.iter().filter(|f| f.role == Role::Phase && defaulted(f)).filter_map(|f| f.path.parent().map(Path::to_path_buf)).collect();
    folders.sort();
    folders.dedup();
    if folders.len() < 2 {
        return;
    }
    for f in m.files.iter_mut().filter(|f| defaulted(f)) {
        let Some(dir) = f.path.parent().and_then(|p| p.file_name()) else { continue };
        let label: String = dir.to_string_lossy().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        if !label.is_empty() {
            f.sub = label;
            f.sources.insert("sub".into(), Source::new("folder", Medium));
        }
    }
}

/// Images that only their names tell apart: when nothing gives any image its subject, and the
/// first word of the names (before `_` or `-`) splits the images into two or more groups that each
/// have phase, each word is a subject (`p01_mag.nii`, `p01_phase.nii`, `p02_mag.nii`, …). A word
/// that says what an image is (`mag`, `phase`, `e1`) is not a subject.
fn subjects_from_prefixes(m: &mut Mapping) {
    let defaulted = |f: &MappedFile| f.sources.get("sub").is_some_and(|s| s.from == "default");
    if m.files.iter().any(|f| f.role != Role::Other && !defaulted(f)) {
        return;
    }
    let prefix = |f: &MappedFile| -> Option<String> {
        let name = stem(&f.path);
        let word = name.split(['_', '-', '.', ' ']).next().unwrap_or("");
        let label: String = word.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let lower = label.to_ascii_lowercase();
        let says_what = name_role(&lower).is_some() || OTHER.is_match(&lower) || ECHO.is_match(&lower) || TE.is_match(&lower)
            || PART_ECHO.is_match(&lower);
        (!label.is_empty() && !says_what).then_some(label)
    };
    let mut groups: BTreeMap<String, bool> = BTreeMap::new();
    for f in m.files.iter().filter(|f| f.role != Role::Other) {
        let Some(p) = prefix(f) else { return };
        *groups.entry(p).or_default() |= f.role == Role::Phase;
    }
    if groups.len() < 2 || groups.values().any(|has_phase| !has_phase) {
        return;
    }
    for f in m.files.iter_mut().filter(|f| defaulted(f)) {
        if let Some(p) = prefix(f) {
            f.sub = p;
            f.sources.insert("sub".into(), Source::new("name", Medium));
        }
    }
}

/// Echo numbers for images whose names and sidecars give none: by echo time where every image of
/// that part has one, otherwise by name.
fn echoes_from_order(m: &mut Mapping, ambiguous: &mut Vec<Issue>) {
    let mut groups: BTreeMap<(String, Role), Vec<usize>> = BTreeMap::new();
    for (i, f) in m.files.iter().enumerate().filter(|(_, f)| f.role != Role::Other && f.echo.is_none()) {
        groups.entry((f.scan_key(), f.role)).or_default().push(i);
    }
    for ((key, role), mut idx) in groups {
        let numbered = m.files.iter().filter(|f| f.scan_key() == key && f.role == role && f.echo.is_some()).count();
        if numbered > 0 {
            continue;
        }
        let by_te = idx.iter().all(|&i| m.files[i].echo_time_ms.is_some());
        if by_te {
            idx.sort_by(|&a, &b| m.files[a].echo_time_ms.partial_cmp(&m.files[b].echo_time_ms).unwrap_or(std::cmp::Ordering::Equal));
        } else {
            idx.sort_by_key(|&i| natural_key(&m.files[i].path.to_string_lossy()));
        }
        for (n, &i) in idx.iter().enumerate() {
            m.files[i].echo = Some(n as u32 + 1);
            m.files[i].sources.insert("echo".into(), Source::new("order", if by_te { Medium } else { Low }));
        }
        if !by_te && idx.len() > 1 {
            ambiguous.push(Issue { what: "echo".into(), message: format!("The echo numbers of {} {} images of {key} follow their names' order; check them.", idx.len(), role.part().unwrap_or("")), files: idx });
        }
    }
}

/// A phase image without an echo time takes its magnitude's (same scan and echo), and back.
fn echo_times_from_partner(m: &mut Mapping) {
    let known: HashMap<(String, u32), f64> = m.files.iter()
        .filter_map(|f| Some(((f.scan_key(), f.echo?), f.echo_time_ms?)))
        .collect();
    for f in m.files.iter_mut().filter(|f| f.role != Role::Other && f.echo_time_ms.is_none()) {
        if let Some(te) = f.echo.and_then(|e| known.get(&(f.scan_key(), e))) {
            f.echo_time_ms = Some(*te);
            f.sources.insert("echo_time_ms".into(), Source::new("partner", Medium));
        }
    }
}

/// The field strength and B0 direction the files' sidecars agree on, at the mapping's level.
fn shared_acquisition(m: &mut Mapping, ambiguous: &mut Vec<Issue>) {
    let mut fields: Vec<f64> = m.files.iter().filter_map(|f| f.field_strength_t).collect();
    fields.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    fields.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    match fields.as_slice() {
        [b] => {
            m.field_strength_t = Some(*b);
            m.sources.insert("field_strength_t".into(), Source::new("sidecar", High));
            for f in &mut m.files {
                f.field_strength_t = None;
            }
        }
        [] => {}
        many => ambiguous.push(Issue { what: "field_strength".into(), message: format!("The sidecars give different field strengths ({} T); each file keeps its own.", many.iter().map(|b| fmt_ms(*b)).collect::<Vec<_>>().join(", ")), files: vec![] }),
    }
    let dirs: Vec<[f64; 3]> = m.files.iter().filter_map(|f| f.b0_dir).collect();
    if !dirs.is_empty() && dirs.iter().all(|d| d == &dirs[0]) {
        m.b0_dir = Some(dirs[0]);
        m.sources.insert("b0_dir".into(), Source::new("sidecar", High));
        for f in &mut m.files {
            f.b0_dir = None;
        }
    } else if dirs.is_empty() {
        m.sources.insert("b0_dir".into(), Source::new("default", Medium));
    }
}

#[cfg(test)]
#[path = "propose_tests.rs"]
mod tests;
