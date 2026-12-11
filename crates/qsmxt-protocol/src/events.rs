//! `qsmxt run`'s events (PROTOCOL.md §4.2): what a run is doing, as it happens.
//!
//! Paths are strings: absolute in a `--events` file (for scripts), data paths in what a page
//! receives (the server, or a process told its root with `QSMXT_DATA_ROOT`, converts them with
//! [`RunEventEnvelope::map_paths`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ApiError;

/// One event with what every event carries: the invocation's id, when, and its results folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunEventEnvelope {
    /// The invocation (`qsmxt run`, a sweep, a Slurm worker): `--run-id`, else `<epoch>-<pid>`.
    pub run_id: String,
    /// Seconds since the invocation started.
    pub time: f64,
    /// The invocation's results folder (a sweep's: the variants' container), once known.
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(flatten)]
    pub event: RunEvent,
}

/// A step's short names, for a pill and a narrow strip ("Inversion", "Inv").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct StepShort {
    pub name: String,
    pub abbrev: String,
}

/// A step a run will take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlannedStep {
    pub step: String,
    pub label: String,
    #[serde(default)]
    pub short: StepShort,
    /// A step the scan's header decides: when it runs.
    #[serde(default)]
    pub only_when: Option<String>,
}

/// What an output holds, for choosing how to show it (`qsmxt_engine::items::ItemKind`, and
/// `other` for a file QSMxT has no item for).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum OutputKind {
    Chi,
    Field,
    Magnitude,
    Phase,
    Relaxometry,
    Mask,
    Segmentation,
    Swi,
    Table,
    Report,
    Other,
}

/// One output file of a run's step: what it is, in QSMxT's words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OutputInfo {
    pub path: String,
    /// The step that wrote it (null: one of the run's inputs).
    pub step: Option<String>,
    pub kind: OutputKind,
    /// "Susceptibility", "Local field (reliable pass)".
    pub label: String,
    /// `ppm`, `Hz`, `s`, `s-1`, `rad`, …
    pub units: Option<String>,
    /// Among the run's published outputs, rather than an intermediate.
    pub published: bool,
    /// The echo it belongs to (1-based), for a per-echo file.
    #[serde(default)]
    pub echo: Option<u32>,
    /// The receive coil it belongs to, for an uncombined coil's file (its `coil-` entity, or a
    /// per-coil intermediate's `desc-coilN`).
    #[serde(default)]
    pub coil: Option<u32>,
}

/// A run's named variant: its slug (its folder's name) and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct VariantRef {
    pub slug: String,
    pub name: String,
}

/// A run in a dry run's plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlannedRun {
    pub key: String,
    pub memory_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunPlan {
    pub bids_dir: String,
    pub output_dir: Option<String>,
    pub derivatives_dir: String,
    pub runs: Vec<PlannedRun>,
    pub memory_limit_bytes: Option<u64>,
    pub config_toml: String,
    pub num_echoes: Option<u32>,
    pub force: bool,
    pub debug: bool,
    pub clean_intermediates: bool,
    pub source_dicom: Option<String>,
    pub dicom_outputs: Option<Vec<String>>,
    pub accepts: bool,
    pub variant: Option<VariantRef>,
}

/// A sweep's variant, as `run_started` lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SweepVariant {
    pub slug: String,
    pub name: String,
    pub output_dir: String,
    pub plans: BTreeMap<String, Vec<PlannedStep>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SweepStarted {
    pub name: String,
    pub variants: Vec<SweepVariant>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunStarted {
    pub bids_dir: String,
    pub output_dir: String,
    pub runs: Vec<String>,
    pub subjects: Vec<String>,
    /// Each run's estimated peak memory, by run.
    pub memory_bytes: BTreeMap<String, u64>,
    /// Each run's steps to come, by run (empty for a sweep: its variants' `plans`).
    #[serde(default)]
    pub plans: BTreeMap<String, Vec<PlannedStep>>,
    pub variant: Option<VariantRef>,
    #[serde(default)]
    pub sweep: Option<SweepStarted>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct StepStarted {
    pub run: String,
    pub step: String,
    pub label: String,
    #[serde(default)]
    pub short: StepShort,
    pub algorithm: Option<String>,
    /// The status line ("Rescaling phase to radians").
    pub what: String,
    pub output_dir: String,
}

/// A step done in an earlier invocation with the same settings: its outputs, and how long it
/// took then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct StepCached {
    pub run: String,
    pub step: String,
    pub label: String,
    #[serde(default)]
    pub short: StepShort,
    pub output_dir: String,
    #[serde(default)]
    pub outputs: Vec<OutputInfo>,
    #[serde(default)]
    pub seconds_when_computed: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct StepFinished {
    pub run: String,
    pub step: String,
    pub label: String,
    #[serde(default)]
    pub short: StepShort,
    pub seconds: Option<f64>,
    pub output_dir: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OutputEvent {
    pub run: String,
    pub output_dir: String,
    #[serde(flatten)]
    pub output: OutputInfo,
}

/// A warning or error from the run's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct LogEvent {
    pub message: String,
    pub target: String,
}

/// One run of several has ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunDone {
    pub run: String,
    pub ok: bool,
    pub seconds: f64,
    pub error: Option<String>,
    pub output_dir: String,
}

/// The invocation has ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunFinished {
    pub ok: bool,
    pub seconds: Option<f64>,
    pub runs: Vec<String>,
    pub output_dir: String,
    /// The dataset's methods text (`methods.md`), when written.
    pub methods: Option<String>,
    pub error: Option<String>,
    /// A refusal the page can act on (a variant holding other settings), by code.
    #[serde(default)]
    pub error_code: Option<ApiError>,
    pub variant: Option<VariantRef>,
    /// A sweep's name.
    #[serde(default)]
    pub sweep: Option<String>,
}

/// What a run tells, tagged by `event`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum RunEvent {
    RunPlan(RunPlan),
    RunStarted(RunStarted),
    StepStarted(StepStarted),
    StepCached(StepCached),
    StepFinished(StepFinished),
    Output(OutputEvent),
    Warning(LogEvent),
    Error(LogEvent),
    RunDone(RunDone),
    RunFinished(RunFinished),
}

impl RunEvent {
    /// The results folder this event is about, for a per-run or per-folder event.
    pub fn output_dir(&self) -> Option<&str> {
        match self {
            RunEvent::RunStarted(e) => Some(&e.output_dir),
            RunEvent::StepStarted(e) => Some(&e.output_dir),
            RunEvent::StepCached(e) => Some(&e.output_dir),
            RunEvent::StepFinished(e) => Some(&e.output_dir),
            RunEvent::Output(e) => Some(&e.output_dir),
            RunEvent::RunDone(e) => Some(&e.output_dir),
            RunEvent::RunFinished(e) => Some(&e.output_dir),
            RunEvent::RunPlan(_) | RunEvent::Warning(_) | RunEvent::Error(_) => None,
        }
    }

    /// Every path in the event passed through `f` (a path `f` cannot convert is left to it).
    pub fn map_paths(&mut self, f: &dyn Fn(&str) -> String) {
        let one = |s: &mut String| *s = f(s);
        let opt = |s: &mut Option<String>| {
            if let Some(s) = s.as_mut() {
                *s = f(s);
            }
        };
        match self {
            RunEvent::RunPlan(e) => {
                one(&mut e.bids_dir);
                opt(&mut e.output_dir);
                one(&mut e.derivatives_dir);
                opt(&mut e.source_dicom);
            }
            RunEvent::RunStarted(e) => {
                one(&mut e.bids_dir);
                one(&mut e.output_dir);
                if let Some(s) = e.sweep.as_mut() {
                    s.variants.iter_mut().for_each(|v| one(&mut v.output_dir));
                }
            }
            RunEvent::StepStarted(e) => one(&mut e.output_dir),
            RunEvent::StepCached(e) => {
                one(&mut e.output_dir);
                e.outputs.iter_mut().for_each(|o| one(&mut o.path));
            }
            RunEvent::StepFinished(e) => one(&mut e.output_dir),
            RunEvent::Output(e) => {
                one(&mut e.output_dir);
                one(&mut e.output.path);
            }
            RunEvent::RunDone(e) => one(&mut e.output_dir),
            RunEvent::RunFinished(e) => {
                one(&mut e.output_dir);
                opt(&mut e.methods);
            }
            RunEvent::Warning(_) | RunEvent::Error(_) => {}
        }
    }
}

impl RunEventEnvelope {
    /// Every path in it (its folder too) passed through `f`.
    pub fn map_paths(&mut self, f: &dyn Fn(&str) -> String) {
        if let Some(folder) = self.folder.as_mut() {
            *folder = f(folder);
        }
        self.event.map_paths(f);
    }
}
