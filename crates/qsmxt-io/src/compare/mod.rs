//! `qsmxt compare`: a dataset's variants ([`crate::variants`]) side by side. The tables stack
//! what each variant already wrote, with a leading `variant` column and the values its sweep axes
//! took, so they pivot in a line of pandas or R; the report shows them. Nothing here ranks the
//! variants or measures them against a reference: with no ground truth, QSMxT shows results.
//!
//! Written to `qsmxt-variants/compare/`, or to a sweep's own folder (`sweeps/<name>/`):
//!
//! | File | Content |
//! |---|---|
//! | `desc-variants_stats.tsv` | every variant's `desc-segmentation_stats.tsv`, stacked |
//! | `desc-variants_reference.tsv` | every variant's `desc-reference_summary.tsv`, stacked |
//! | `desc-variants_summary.tsv` | one row per variant: its record, axis values and step time |
//! | `report.html` | the variants, a dot plot of mean χ per structure, and a mid-slice grid |

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::error::QsmxtError;
use crate::variants::{self, Record};

mod report;

/// Which variants to compare.
#[derive(Debug, Clone, PartialEq)]
pub enum Selection {
    /// Every variant of the dataset.
    All,
    /// These, by name or slug.
    Variants(Vec<String>),
    /// The variants sweep `name` made.
    Sweep(String),
}

/// What [`compare`] wrote.
#[derive(Debug)]
pub struct Compared {
    pub dir: PathBuf,
    pub files: Vec<PathBuf>,
    pub variants: Vec<String>,
}

fn err(msg: String) -> QsmxtError {
    QsmxtError::Config(msg)
}

/// The variants `selection` names under `base`, in slug order.
pub fn select(base: &Path, selection: &Selection) -> crate::Result<Vec<Record>> {
    let all = variants::list(base);
    let chosen: Vec<Record> = match selection {
        Selection::All => all,
        Selection::Sweep(name) => all.into_iter().filter(|r| r.sweep.as_deref() == Some(name.as_str())).collect(),
        Selection::Variants(names) => {
            let mut out = Vec::new();
            for n in names {
                let slug = qsmxt_engine::saved_pipeline::slug(n).map_err(err)?;
                let r = all.iter().find(|r| r.slug == slug)
                    .ok_or_else(|| err(format!("No variant '{n}' in {}", variants::container(base).display())))?;
                out.push(r.clone());
            }
            out
        }
    };
    if chosen.is_empty() {
        return Err(err(format!("No variants to compare in {}", variants::container(base).display())));
    }
    Ok(chosen)
}

/// Where the comparison of `selection` goes: the sweep's folder, or the container's `compare/`.
pub fn out_dir(base: &Path, selection: &Selection) -> PathBuf {
    match selection {
        Selection::Sweep(name) => variants::sweep_dir(base, name),
        _ => variants::container(base).join("compare"),
    }
}

/// The axis keys any of `records` has, sorted: the extra columns of the stacked tables.
fn axes(records: &[Record]) -> Vec<String> {
    records.iter().flat_map(|r| r.axis_values.keys().cloned()).collect::<BTreeSet<_>>().into_iter().collect()
}

fn cell(v: Option<&serde_json::Value>) -> String {
    match v {
        Some(serde_json::Value::String(s)) => s.replace(['\t', '\n'], " "),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// Every variant's table `name` (a TSV in its folder), stacked under one header: `variant`, then
/// `axis-<key>` for each axis, then the table's own columns. Variants without the table are left
/// out; `None` when none has it.
pub fn stack(base: &Path, records: &[Record], name: &str) -> Option<String> {
    let axes = axes(records);
    let mut header: Option<String> = None;
    let mut body = String::new();
    for r in records {
        let Ok(text) = fs_err::read_to_string(variants::container(base).join(&r.slug).join(name)) else { continue };
        let mut lines = text.lines();
        let Some(h) = lines.next() else { continue };
        header.get_or_insert_with(|| h.to_string());
        let prefix: Vec<String> = std::iter::once(r.slug.clone()).chain(axes.iter().map(|a| cell(r.axis_values.get(a)))).collect();
        for line in lines.filter(|l| !l.is_empty()) {
            body.push_str(&format!("{}\t{line}\n", prefix.join("\t")));
        }
    }
    let header = header?;
    let cols: Vec<String> = std::iter::once("variant".to_string()).chain(axes.iter().map(|a| format!("axis-{a}"))).collect();
    Some(format!("{}\t{header}\n{body}", cols.join("\t")))
}

/// The total seconds a variant's steps took, from their provenance (`duration_secs`).
fn step_seconds(dir: &Path) -> f64 {
    let pattern = format!("{}/workflow/**/provenance.json", dir.display());
    glob::glob(&pattern).map(|g| g.flatten().filter_map(|p| {
        let v: serde_json::Value = serde_json::from_str(&fs_err::read_to_string(p).ok()?).ok()?;
        v.get("duration_secs").and_then(|d| d.as_f64())
    }).sum()).unwrap_or(0.0)
}

/// One row per variant: its record, its axis values and the seconds its steps took.
pub fn summary(base: &Path, records: &[Record]) -> String {
    let axes = axes(records);
    let mut out = String::from("variant\tname\tconfig_hash\tsweep\tstatus\truns_ok\truns_failed\tstep_seconds");
    for a in &axes {
        out.push_str(&format!("\taxis-{a}"));
    }
    out.push('\n');
    for r in records {
        let clean = |s: &str| s.replace(['\t', '\n'], " ");
        out.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.1}", r.slug, clean(&r.name), r.config_hash,
            r.sweep.as_deref().map(clean).unwrap_or_default(), clean(&r.status), r.runs_ok, r.runs_failed,
            step_seconds(&variants::container(base).join(&r.slug))));
        for a in &axes {
            out.push_str(&format!("\t{}", cell(r.axis_values.get(a))));
        }
        out.push('\n');
    }
    out
}

/// Compare the variants `selection` names under `base`: the stacked tables, the summary and the
/// report, written to [`out_dir`].
pub fn compare(base: &Path, selection: &Selection) -> crate::Result<Compared> {
    let records = select(base, selection)?;
    let dir = out_dir(base, selection);
    fs_err::create_dir_all(&dir)?;
    let mut files = Vec::new();
    let stats = stack(base, &records, "desc-segmentation_stats.tsv");
    for (name, text) in [
        ("desc-variants_stats.tsv", stats.clone()),
        ("desc-variants_reference.tsv", stack(base, &records, "desc-reference_summary.tsv")),
        ("desc-variants_summary.tsv", Some(summary(base, &records))),
    ] {
        if let Some(text) = text {
            let path = dir.join(name);
            fs_err::write(&path, text)?;
            files.push(path);
        }
    }
    let path = dir.join("report.html");
    fs_err::write(&path, report::html(base, &dir, &records, stats.as_deref()))?;
    files.push(path);
    Ok(Compared { dir, files, variants: records.iter().map(|r| r.slug.clone()).collect() })
}

#[cfg(test)]
mod tests;
