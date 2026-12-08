//! What the query methods answer about a dataset's results, variants and pipelines
//! (PROTOCOL.md §7).

use serde::{Deserialize, Serialize};

use crate::events::{OutputInfo, StepShort};
use crate::status::{FolderStatus, GroupInfo, RunKind, RunState};
use crate::{DataPath, SettingDiff};

/// What kind of reconstruction a results folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ReconKind {
    /// The plain `derivatives/qsmxt` (a run without `--variant`), which has no name of its own.
    Unnamed,
    /// A variant of QSMxT's own defaults.
    BuiltIn,
    /// A variant of a toolbox pipeline (`medi-toolbox`, `sti-suite-star`, …).
    Toolbox,
    /// A variant of a saved pipeline, or of settings given by hand.
    Saved,
    /// A sweep's variant.
    Sweep,
}

/// A sweep variant's value of one axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AxisValue {
    pub key: String,
    pub value: serde_json::Value,
}

/// A methods text and whether it is final (provisional: written at the run's start, updated as
/// runs finish).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct MethodsRef {
    pub path: DataPath,
    pub provisional: bool,
}

/// One results folder of a dataset: the plain results, or a variant's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Reconstruction {
    pub folder: DataPath,
    /// The variant's slug; null for the plain results.
    pub slug: Option<String>,
    /// What to call it: the variant's name, its pipeline's display name when it is named after
    /// one. The plain results: "QSMxT defaults" when their `pipeline_config.toml` holds QSMxT's
    /// defaults, "QSMxT (custom settings)" when a setting differs, "QSMxT results" before they
    /// have one.
    pub name: String,
    pub kind: ReconKind,
    /// The toolbox pipeline its settings follow (`reference_pipeline`), if any.
    pub base_pipeline: Option<String>,
    /// The saved pipeline it was run from, when that is not its name.
    pub from_pipeline: Option<String>,
    pub sweep: Option<String>,
    pub axes: Vec<AxisValue>,
    pub status: FolderStatus,
    /// Its runs' computing time, summed (cached steps not counted).
    pub seconds: f64,
    /// When it first started and last finished (Unix seconds), from its provenance.
    pub started: Option<f64>,
    pub finished: Option<f64>,
    /// Its `pipeline_config.toml`.
    pub config: Option<DataPath>,
    pub methods: Option<MethodsRef>,
    /// When the variant was made (RFC 3339).
    pub created: Option<String>,
    /// The results sets it builds on, each as it stands now (empty for a set that builds on none).
    #[serde(default)]
    pub sources: Vec<crate::compose::SourceInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ResultsList {
    pub dataset: DataPath,
    /// The plain results first, then the variants by slug.
    pub reconstructions: Vec<Reconstruction>,
}

/// A run key's BIDS entities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Entities {
    pub subject: String,
    pub session: Option<String>,
    pub acquisition: Option<String>,
    pub reconstruction: Option<String>,
    pub inversion: Option<String>,
    pub run: Option<String>,
    pub suffix: String,
}

/// A step of a run, as its results record it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Done,
    /// Reused from an earlier run with the same settings.
    Cached,
    /// Planned, and not needed for this scan.
    Skipped,
    Failed,
    Running,
    Pending,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct StepDetail {
    pub step: String,
    pub label: String,
    pub short: StepShort,
    pub state: StepState,
    /// How long it took in this run (0 when cached).
    pub seconds: Option<f64>,
    /// A cached step: how long it took when it was computed.
    pub seconds_when_computed: Option<f64>,
}

/// One sample of a run's resources.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ResourceSample {
    pub t: f64,
    pub rss_bytes: Option<f64>,
    pub cpu_cores: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ResourceStep {
    pub name: String,
    pub start: f64,
    pub end: f64,
}

/// A run's resource timeline (`resources.json` resolved: a run that shared its process gets its
/// window of the process's samples), times in seconds from the run's start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Resources {
    pub interval_s: f64,
    pub samples: Vec<ResourceSample>,
    pub steps: Vec<ResourceStep>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunDetail {
    pub key: String,
    /// A run, or a multi-orientation group (which `group` describes; its steps are the group's own).
    pub kind: RunKind,
    pub group: Option<GroupInfo>,
    pub entities: Entities,
    pub state: RunState,
    pub error: Option<String>,
    /// Its workflow folder (where its state, record and resources are).
    pub workflow_dir: Option<DataPath>,
    pub steps: Vec<StepDetail>,
    /// Its outputs on disk, in step order (paths as data paths).
    pub outputs: Vec<OutputInfo>,
    pub resources: Option<Resources>,
    /// The most memory it was measured to take.
    pub peak_bytes: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ResultsDetail {
    pub reconstruction: Reconstruction,
    pub runs: Vec<RunDetail>,
}

/// A variant, for `variants.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct VariantInfo {
    pub slug: String,
    pub name: String,
    pub folder: DataPath,
    pub base_pipeline: Option<String>,
    pub from_pipeline: Option<String>,
    pub sweep: Option<String>,
    pub axes: Vec<AxisValue>,
    pub created: String,
    pub status: FolderStatus,
}

/// What `results.remove` removed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunsRemoved {
    /// The runs, by key.
    pub runs: Vec<String>,
    /// The files and folders removed.
    pub removed: Vec<DataPath>,
    /// How many step-store folders went with them.
    pub steps_freed: u32,
}

/// What `variants.rename` did (or, dry, would do).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Renamed {
    pub old_slug: String,
    pub old_name: String,
    pub slug: String,
    pub name: String,
    /// The folder moved (its slug changed).
    pub moved: bool,
    pub dry: bool,
    /// Files that name it, updated.
    pub updated: Vec<DataPath>,
    /// Comparisons that still name it by its old slug (`qsmxt compare` again to remake them).
    pub stale_comparisons: Vec<DataPath>,
}

/// Whether a variant can take a run's results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum VariantCheckState {
    /// No such variant yet.
    New,
    /// It holds results made with these settings: they are kept and reused.
    Same,
    /// It holds results made with other settings: replace them, or keep both.
    Differs,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct VariantCheck {
    pub slug: String,
    pub name: String,
    pub state: VariantCheckState,
    pub differences: Vec<SettingDiff>,
    /// The name "Keep both" uses: the first free "<name> (n)".
    pub next_free: crate::error::VariantName,
}

/// What kind of pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PipelineKind {
    /// QSMxT's own defaults.
    BuiltIn,
    /// A toolbox's reference pipeline.
    Toolbox,
    /// Saved by a user.
    Saved,
}

/// Where a saved pipeline is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PipelinePlace {
    /// The user's library.
    Library,
    /// The dataset's `code/qsmxt/pipelines/`.
    Dataset,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PipelineSummary {
    /// What `--pipeline` takes: a built-in id or a saved pipeline's slug.
    pub id: String,
    /// Its display name ("STI Suite · STAR-QSM").
    pub name: String,
    pub kind: PipelineKind,
    pub place: Option<PipelinePlace>,
    pub description: String,
    /// A saved pipeline's file, when it is under the root.
    pub path: Option<DataPath>,
}

/// Where a pipeline's graph and methods were planned: a run of the dataset, or a typical scan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum PlannedOn {
    Run { run: String },
    TypicalScan,
}

/// `qsmxt pipelines show --json`, typed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PipelineDetail {
    pub name: String,
    pub id: String,
    pub kind: PipelineKind,
    pub description: String,
    pub toolbox: Option<String>,
    pub source: Option<String>,
    pub note: Option<String>,
    /// A saved pipeline's file.
    pub path: Option<String>,
    pub settings_differing_from_defaults: Vec<SettingDiff>,
    pub planned_on: PlannedOn,
    /// The methods text.
    pub methods: String,
    pub graph_svg: String,
    /// The pipeline graph (`qsmxt_engine::pipeline_graph`), as `qsmxt pipelines show --graph json`.
    pub graph: serde_json::Value,
}

/// A conversion's source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ConvertFrom {
    Nifti,
    Dicom,
}

/// A conversion's dry run: `nifti-convert --dry-run --json` (the mapping, its issues) or
/// `dicom-convert --dry-run --json` (series, subjects, plans), paths as data paths.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ConvertPlan {
    pub from: ConvertFrom,
    pub target: DataPath,
    pub plan: serde_json::Value,
}
