//! `dataset.inspect`: `qsmxt validate --json`'s report, typed, paths as data paths. Each run
//! carries what a table of runs shows (echoes, TEs, field, B0, matrix, voxel size, protocol,
//! scanner, its images), so a page reads no sidecar or header itself.

use serde::{Deserialize, Serialize};

/// Whether a run can make one output, and how, or why not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct Capability {
    pub ok: bool,
    #[serde(default)]
    pub how: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct Capabilities {
    pub qsm: Capability,
    pub r2star: Capability,
    /// Only for a run with a MESE acquisition.
    #[serde(default)]
    pub r2_mese: Option<Capability>,
    pub swi: Capability,
    pub chisep_r2star_qsm: Capability,
    pub chisep_decompose: Capability,
    pub chisep_r2prime: Capability,
    pub segmentation: Capability,
}

/// Inputs found under `derivatives/`, by tool (folder) name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct BringYourOwn {
    pub masks: Vec<String>,
    pub qsm: Vec<String>,
    pub r2: Vec<String>,
    pub r2prime: Vec<String>,
    pub segmentation: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct MeseReport {
    pub echoes: u32,
    pub echo_times_s: Vec<f64>,
}

/// A pipeline, and whether it runs on this scan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct PipelineReport {
    pub id: String,
    pub name: String,
    pub ok: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// A run's images, by echo (data paths). For uncombined receive coils, `phase` and `magnitude`
/// are the first coil's, and `coils` has every coil's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunImages {
    pub phase: Vec<String>,
    /// Empty without magnitude.
    pub magnitude: Vec<String>,
    /// Each uncombined receive coil's images (`coil-NN` files); empty for combined coils.
    #[serde(default)]
    pub coils: Vec<CoilImages>,
}

/// One uncombined receive coil's images, by echo (data paths).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CoilImages {
    /// Its number (the `coil-` entity).
    pub coil: u32,
    pub phase: Vec<String>,
    /// Empty without magnitude.
    pub magnitude: Vec<String>,
}

/// One run: its acquisition, what it can make, and the inputs found for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct RunReport {
    pub key: String,
    pub subject: String,
    pub session: Option<String>,
    pub acquisition: Option<String>,
    pub run: Option<String>,
    pub echoes: u32,
    pub echo_times_s: Vec<f64>,
    pub dims: [u32; 3],
    pub voxel_size_mm: Option<[f64; 3]>,
    pub field_strength_t: f64,
    pub b0_direction: [f64; 3],
    /// `sidecar` or `affine`.
    pub b0_direction_from: String,
    #[serde(default)]
    pub obliquity_deg: Option<f64>,
    #[serde(default)]
    pub b0_tilt_deg: Option<f64>,
    /// The sidecar's `ProtocolName`, else its `SeriesDescription`.
    #[serde(default)]
    pub protocol: Option<String>,
    /// The sidecar's `Manufacturer` and `ManufacturersModelName`.
    #[serde(default)]
    pub scanner: Option<String>,
    #[serde(default)]
    pub images: RunImages,
    pub phase: bool,
    pub magnitude: bool,
    pub mese: Option<MeseReport>,
    pub capabilities: Capabilities,
    pub bring_your_own: BringYourOwn,
    pub pipelines: Vec<PipelineReport>,
    pub problems: Vec<String>,
}

/// The dataset, each run's report, and whether QSM can run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct DatasetReport {
    /// The dataset (a data path).
    pub bids_dir: String,
    /// At least one run QSMxT can reconstruct.
    pub qsm_ready: bool,
    pub subjects: Vec<String>,
    pub sessions: Vec<String>,
    pub runs: Vec<RunReport>,
    /// What stops or limits processing, in words, per run (each prefixed with its run's key).
    pub problems: Vec<String>,
}
