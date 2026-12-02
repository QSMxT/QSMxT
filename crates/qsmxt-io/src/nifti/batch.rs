//! Editing a mapping of many subjects at once: echo times by acquisition rather than by scan,
//! field strength and B0 direction as one value with how many subjects share it, subject labels
//! for all subjects in one step, and the problems of many scans said once.

use std::collections::{BTreeMap, BTreeSet};

use super::mapping::{fmt_ms, Confidence, Issue, Mapping, MappedFile, Role, Source};

/// Scans that share an acquisition (protocol, echo count, image size) and echo times: one row of
/// echo times for all of them.
#[derive(Debug, Clone, PartialEq)]
pub struct EchoGroup {
    /// What the scans are: `gre · 5 echoes · 192×256×176`.
    pub label: String,
    /// Their scan keys ([`MappedFile::scan_key`]).
    pub keys: Vec<String>,
    pub subjects: usize,
    pub echo_times_ms: Vec<Option<f64>>,
    /// Where the echo times came from (`sidecar`, `user`, …), when every scan's came from one place.
    pub from: Option<String>,
    /// Why this group is apart from another of the same acquisition.
    pub why: Option<String>,
}

fn included(m: &Mapping) -> impl Iterator<Item = &MappedFile> {
    m.files.iter().filter(|f| f.role != Role::Other)
}

/// The echo-time groups of a mapping, in order of their first scan.
pub fn echo_groups(m: &Mapping) -> Vec<EchoGroup> {
    // Per scan: its acquisition, echo times, subject and where its times came from.
    struct Scan {
        acquisition: (Option<String>, usize, Option<Vec<usize>>),
        tes: Vec<Option<f64>>,
        sub: String,
        from: BTreeSet<String>,
    }
    let mut scans: BTreeMap<String, Scan> = BTreeMap::new();
    for a in m.acquisitions() {
        let files: Vec<&MappedFile> = included(m).filter(|f| f.scan_key() == a.key).collect();
        let first = files[0];
        let from = files.iter().filter_map(|f| f.sources.get("echo_time_ms").map(|s| s.from.clone())).collect();
        scans.insert(a.key.clone(), Scan {
            acquisition: (first.protocol.clone(), a.echoes.len(), first.dims.clone()),
            tes: a.echo_times_ms.clone(), sub: first.sub.clone(), from,
        });
    }
    let mut groups: Vec<(Scan, EchoGroup)> = Vec::new();
    for (key, scan) in scans {
        if let Some((_, g)) = groups.iter_mut().find(|(s, _)| s.acquisition == scan.acquisition && s.tes == scan.tes) {
            g.keys.push(key);
            continue;
        }
        let (protocol, echoes, dims) = &scan.acquisition;
        let size = dims.as_ref().map(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("×"));
        let label = [protocol.clone(), Some(format!("{echoes} echo{}", if *echoes == 1 { "" } else { "es" })), size]
            .into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let group = EchoGroup { label, keys: vec![key], subjects: 0, echo_times_ms: scan.tes.clone(), from: None, why: None };
        groups.push((scan, group));
    }
    let n = groups.len();
    for i in 0..n {
        let same_acquisition = (0..n).filter(|&j| j != i && groups[j].0.acquisition == groups[i].0.acquisition).count();
        if same_acquisition > 0 {
            groups[i].1.why = Some(if groups[i].0.tes.iter().any(Option::is_none) {
                "echo times not known for these".into()
            } else {
                "echo times differ from the other scans like it".into()
            });
        }
    }
    groups.into_iter().map(|(_, mut g)| {
        let files: Vec<&MappedFile> = included(m).filter(|f| g.keys.contains(&f.scan_key())).collect();
        g.subjects = files.iter().map(|f| f.sub.as_str()).collect::<BTreeSet<_>>().len();
        let froms: BTreeSet<&str> = files.iter().filter_map(|f| f.sources.get("echo_time_ms").map(|s| s.from.as_str())).collect();
        g.from = (froms.len() == 1).then(|| froms.into_iter().next().unwrap_or_default().to_string());
        g
    }).collect()
}

/// Sets the echo times of every scan in `keys` (one time per echo, in ms).
pub fn set_group_echo_times(m: &mut Mapping, keys: &[String], tes_ms: &[f64]) -> Result<(), String> {
    for key in keys {
        m.set_echo_times(Some(key), tes_ms)?;
    }
    Ok(())
}

/// A value shared by some subjects (`None`: not known), and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Shared<T> {
    pub value: Option<T>,
    pub subjects: usize,
    pub from: Option<String>,
}

fn shared<T: PartialEq + Clone>(m: &Mapping, value: impl Fn(&MappedFile) -> Option<T>, own: impl Fn(&MappedFile) -> bool, key: &str) -> Vec<Shared<T>> {
    let mut out: Vec<(Option<T>, BTreeSet<String>, bool)> = Vec::new();
    for f in included(m) {
        let v = value(f);
        match out.iter_mut().find(|(x, _, _)| *x == v) {
            Some((_, subs, mine)) => {
                subs.insert(f.sub.clone());
                *mine |= own(f);
            }
            None => out.push((v, BTreeSet::from([f.sub.clone()]), own(f))),
        }
    }
    let shared_from = m.sources.get(key).map(|s| s.from.clone());
    out.into_iter().map(|(value, subs, mine)| Shared {
        from: if mine { Some("sidecar".into()) } else { shared_from.clone() }, value, subjects: subs.len(),
    }).collect()
}

/// The field strengths of the mapping's images, each with how many subjects have it.
pub fn field_strengths(m: &Mapping) -> Vec<Shared<f64>> {
    shared(m, |f| f.field_strength_t.or(m.field_strength_t), |f| f.field_strength_t.is_some(), "field_strength_t")
}

/// The B0 directions of the mapping's images (`None`: from the image's orientation), each with
/// how many subjects have it.
pub fn b0_directions(m: &Mapping) -> Vec<Shared<[f64; 3]>> {
    shared(m, |f| f.b0_dir.or(m.b0_dir), |f| f.b0_dir.is_some(), "b0_dir")
}

/// One field strength for every image (`None`: unknown), as the user gives it.
pub fn set_field_strength(m: &mut Mapping, value: Option<f64>) {
    m.field_strength_t = value;
    for f in &mut m.files {
        f.field_strength_t = None;
    }
    m.sources.insert("field_strength_t".into(), Source::new("user", Confidence::High));
}

/// One B0 direction for every image (`None`: from each image's orientation), as the user gives it.
pub fn set_b0_direction(m: &mut Mapping, value: Option<[f64; 3]>) {
    m.b0_dir = value;
    for f in &mut m.files {
        f.b0_dir = None;
    }
    m.sources.insert("b0_dir".into(), Source::new("user", Confidence::High));
}

/// A label BIDS can hold: letters and digits only.
fn bids_label(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// Gives every image the subject `label(file)`, refusing (changing nothing) when a label is
/// empty or when they would all be one subject while there were several.
fn relabel(m: &mut Mapping, how: &str, label: impl Fn(&MappedFile) -> String) -> Result<(), String> {
    let before = included(m).map(|f| f.sub.clone()).collect::<BTreeSet<_>>().len();
    let labels: Vec<String> = m.files.iter().map(&label).collect();
    if m.files.iter().zip(&labels).any(|(f, l)| f.role != Role::Other && l.is_empty()) {
        return Err(format!("{how}: some images get no label"));
    }
    let after = m.files.iter().zip(&labels).filter(|(f, _)| f.role != Role::Other).map(|(_, l)| l).collect::<BTreeSet<_>>().len();
    if after < before.max(2) && before > 1 {
        return Err(format!("{how}: that gives {after} subject{} for {before}", if after == 1 { "" } else { "s" }));
    }
    for (f, l) in m.files.iter_mut().zip(labels) {
        if !l.is_empty() {
            f.sub = l;
            f.sources.insert("sub".into(), Source::new("user", Confidence::High));
        }
    }
    Ok(())
}

/// Subjects numbered 01, 02, … (as wide as their count needs), in the order of their images'
/// paths.
pub fn renumber_subjects(m: &mut Mapping) -> Result<(), String> {
    let mut order: Vec<(String, String)> = included(m).map(|f| (f.path.to_string_lossy().into_owned(), f.sub.clone())).collect();
    order.sort();
    let mut subjects: Vec<String> = Vec::new();
    for (_, s) in order {
        if !subjects.contains(&s) {
            subjects.push(s);
        }
    }
    let width = subjects.len().to_string().len().max(2);
    let number: BTreeMap<String, String> = subjects.iter().enumerate().map(|(i, s)| (s.clone(), format!("{:0width$}", i + 1))).collect();
    relabel(m, "renumbering", |f| number.get(&f.sub).cloned().unwrap_or_else(|| f.sub.clone()))
}

/// Each image's subject from its folder's name (`sub-` dropped).
pub fn subjects_from_folders(m: &mut Mapping) -> Result<(), String> {
    relabel(m, "labels from folders", |f| {
        let dir = f.path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        bids_label(dir.strip_prefix("sub-").unwrap_or(&dir))
    })
}

/// Each image's subject from the first word of its file name (before `_` or `-`).
pub fn subjects_from_prefixes(m: &mut Mapping) -> Result<(), String> {
    relabel(m, "labels from file names", |f| {
        let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        bids_label(name.split(['_', '-', '.']).next().unwrap_or(""))
    })
}

/// The start every subject label shares (`subj` of `subj01`, `subj02`) taken off.
pub fn strip_subject_prefix(m: &mut Mapping) -> Result<(), String> {
    let labels: BTreeSet<String> = included(m).map(|f| f.sub.clone()).collect();
    let first = labels.iter().next().cloned().unwrap_or_default();
    let common = first.char_indices().map(|(i, c)| i + c.len_utf8()).take_while(|&end| labels.iter().all(|l| l.starts_with(&first[..end]))).last().unwrap_or(0);
    // Never the whole of a label.
    let common = labels.iter().map(String::len).min().map_or(0, |shortest| common.min(shortest.saturating_sub(1)));
    if common == 0 {
        return Err("the subject labels share no start to take off".into());
    }
    relabel(m, "stripping the common start", |f| f.sub.get(common..).unwrap_or(&f.sub).to_string())
}

/// Problems said once with how many there are: `20 scans: … has magnitude images but no phase`.
pub fn grouped_issues(issues: &[Issue]) -> Vec<String> {
    let mut groups: Vec<(String, usize)> = Vec::new();
    for issue in issues {
        // A scan's problem starts with its key (`sub-01_acq-nifti: …` or `sub-01_acq-nifti has …`).
        let general = issue.message.strip_prefix("sub-")
            .and_then(|rest| rest.find([':', ' ']).map(|at| format!("…{}", &rest[at..])))
            .unwrap_or_else(|| issue.message.clone());
        match groups.iter_mut().find(|(g, _)| *g == general) {
            Some((_, n)) => *n += 1,
            None => groups.push((general, 1)),
        }
    }
    let mut out = Vec::new();
    for (general, n) in groups {
        if n == 1 {
            // A single one keeps its own words.
            out.push(issues.iter().find(|i| {
                let m = &i.message;
                m == &general || m.strip_prefix("sub-").and_then(|r| r.find([':', ' ']).map(|at| format!("…{}", &r[at..]))).as_deref() == Some(&general)
            }).map_or(general, |i| i.message.clone()));
        } else {
            out.push(format!("{n} scans: {}", general.trim_start_matches('…').trim_start_matches(':').trim()));
        }
    }
    out
}

/// A field strength or echo time as people write it.
pub fn fmt(v: f64) -> String {
    fmt_ms(v)
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;
