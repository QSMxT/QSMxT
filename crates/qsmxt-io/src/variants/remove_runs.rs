//! `qsmxt variants rm-run` and the page's `results.remove`: remove some runs from a results folder
//! (a variant's, or the plain `derivatives/qsmxt`), leaving its other runs as they are.
//!
//! A run's results are its published files (`anat/`, `fmap/`, its exported DICOM series), its
//! workflow folder (its steps' outputs, state file and run record), and its entries in the
//! folder's status files (`.qsmxt/runs/`). A variant's `variant.json` counts it no more, and the
//! container's index is rebuilt. The shared step store is never removed outright: the folders in it
//! that no state file refers to any more go ([`super::gc`]).

use std::path::{Path, PathBuf};

use qsmxt_engine::bids::entities::{parse_entities, AcquisitionKey};
use qsmxt_protocol::status::RunState;

use super::{err, read, write, write_index, CONTAINER};
use crate::bids::derivatives::DerivativeOutputs;
use crate::pipeline::graph::PipelineState;

/// What [`remove_runs`] removed, or with `dry`, would remove.
#[derive(Debug, Clone, Default)]
pub struct RunsRemoved {
    /// The runs, by key.
    pub runs: Vec<String>,
    /// The files and folders removed (absolute).
    pub removed: Vec<PathBuf>,
    /// The step-store folders that went with them.
    pub steps_freed: Vec<PathBuf>,
    pub dry: bool,
}

/// Whether a run is writing `folder`: a variant's lock is held ([`super::in_use`]), or an
/// invocation alive by its status file has one of `runs` (all, when empty) unfinished.
pub fn running(folder: &Path, runs: &[String]) -> bool {
    if super::in_use(folder) {
        return true;
    }
    let here = crate::status::host();
    crate::status::read_files(folder).iter().any(|(_, f)| {
        crate::status::alive(f, &here)
            && f.runs.iter().any(|(k, e)| !e.state.finished() && (runs.is_empty() || runs.contains(k)))
    })
}

/// A run key's acquisition (`sub-1_acq-x_MEGRE`).
fn key_of(run: &str) -> Option<AcquisitionKey> {
    parse_entities(&format!("{run}.nii")).map(|e| e.acquisition_key())
}

/// Remove `runs` (run keys) from the results folder `folder`. Refused while a run is writing it
/// ([`running`]) and for a run the folder does not hold. With `dry`, changes nothing.
pub fn remove_runs(folder: &Path, runs: &[String], dry: bool) -> crate::Result<RunsRemoved> {
    let folder = &std::path::absolute(folder)?;
    if running(folder, runs) {
        return Err(err(format!("{} is being run: remove its runs once the run has finished", folder.display())));
    }
    let states: Vec<(PathBuf, PipelineState)> = super::state_files(folder).into_iter()
        .filter_map(|p| Some((p.clone(), serde_json::from_str(&fs_err::read_to_string(&p).ok()?).ok()?))).collect();
    let statuses = crate::status::read_files(folder);
    let mut out = RunsRemoved { runs: runs.to_vec(), dry, ..Default::default() };
    for run in runs {
        let state = states.iter().find(|(_, s)| &s.run_key == run);
        let in_status = statuses.iter().any(|(_, f)| f.runs.contains_key(run));
        let key = key_of(run).filter(|_| state.is_some() || in_status)
            .ok_or_else(|| err(format!("No run '{run}' in {}", folder.display())))?;
        out.removed.extend(run_files(folder, &key, state, &states));
    }
    out.removed.sort();
    out.removed.dedup();
    if dry {
        return Ok(out);
    }
    for p in &out.removed {
        let link = std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
        if p.is_dir() && !link { fs_err::remove_dir_all(p)? } else if std::fs::symlink_metadata(p).is_ok() { fs_err::remove_file(p)? }
    }
    forget_in_status(folder, runs)?;
    let container = folder.parent().filter(|c| c.file_name().is_some_and(|n| n == CONTAINER));
    if let (Some(base), Some(mut record)) = (container.and_then(Path::parent).and_then(Path::parent), read(folder)) {
        uncount(&mut record, runs, &statuses, &states);
        write(folder, &record)?;
        write_index(base)?;
        out.steps_freed = super::gc(base, false)?;
    }
    Ok(out)
}

/// The files of run `key` in `folder`: its published files, its exported DICOM series, the
/// outputs its state recorded inside the folder (never the step store's), and its workflow folder,
/// without the folders of other runs inside it (a run without `acq-`/`rec-`/`run-` has
/// `workflow/sub-1/` itself, which holds theirs).
fn run_files(folder: &Path, key: &AcquisitionKey, state: Option<&(PathBuf, PipelineState)>, all: &[(PathBuf, PipelineState)]) -> Vec<PathBuf> {
    let outputs = DerivativeOutputs::new(folder);
    // A run that combined its coils published the combined echoes.
    let multi_coil = state.is_some_and(|(_, s)| s.completed_steps.contains_key("combine_coils"));
    let mut files = Vec::new();
    for dir in outputs.published_dirs(key) {
        let Ok(entries) = fs_err::read_dir(&dir) else { continue };
        files.extend(entries.filter_map(|e| e.ok()).map(|e| e.path())
            .filter(|p| p.is_file() && outputs.is_run_output(key, multi_coil, p)));
    }
    if let Ok(entries) = fs_err::read_dir(outputs.extra_files_dir(key)) {
        let prefix = format!("{}_", key.basename());
        files.extend(entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            name.strip_prefix(&prefix).is_some_and(|rest| rest.ends_with("_dicoms") && !rest.contains('-'))
        }));
    }
    let Some((state_path, state)) = state else { return files };
    let workflow = folder.join("workflow");
    for p in state.completed_steps.values().flat_map(|r| r.outputs.iter()) {
        if p.starts_with(folder) && !p.starts_with(&workflow) && p.exists() {
            files.push(p.clone());
        }
    }
    let Some(run_dir) = state_path.parent() else { return files };
    let others: Vec<&Path> = all.iter().filter_map(|(p, _)| p.parent()).filter(|d| *d != run_dir && d.starts_with(run_dir)).collect();
    if others.is_empty() {
        files.push(run_dir.to_path_buf());
    } else if let Ok(entries) = fs_err::read_dir(run_dir) {
        files.extend(entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| !others.iter().any(|o| o.starts_with(p))));
    }
    files
}

/// The folder's status files with `runs` left out; a file that names no other run goes.
fn forget_in_status(folder: &Path, runs: &[String]) -> crate::Result<()> {
    for (path, mut f) in crate::status::read_files(folder) {
        if !runs.iter().any(|r| f.runs.contains_key(r)) {
            continue;
        }
        f.runs.retain(|k, _| !runs.contains(k));
        if f.runs.is_empty() {
            fs_err::remove_file(&path)?;
        } else {
            let text = serde_json::to_string_pretty(&f).map_err(|e| err(e.to_string()))?;
            crate::write_atomic(&path, text)?;
        }
    }
    Ok(())
}

/// A variant's record without `runs` in its counts: each by how it ended (its newest status file,
/// else its state file).
fn uncount(record: &mut super::Record, runs: &[String], statuses: &[(PathBuf, qsmxt_protocol::status::RunStatusFile)],
           states: &[(PathBuf, PipelineState)]) {
    for run in runs {
        let newest = statuses.iter().filter_map(|(_, f)| f.runs.get(run).map(|e| (f.started, e.state)))
            .max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, s)| s);
        let ok = match newest {
            Some(s) => s == RunState::Done,
            None => states.iter().any(|(_, s)| &s.run_key == run && s.status == crate::pipeline::graph::RunStatus::Complete),
        };
        if ok {
            record.runs_ok = record.runs_ok.saturating_sub(1);
        } else if newest.is_some_and(|s| s == RunState::Failed) {
            record.runs_failed = record.runs_failed.saturating_sub(1);
        }
    }
    if record.status.starts_with("failed") {
        record.status = if record.runs_failed == 0 { "done".into() } else { format!("failed: {} run(s)", record.runs_failed) };
    }
}
