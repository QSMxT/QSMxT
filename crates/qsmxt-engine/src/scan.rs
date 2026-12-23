//! What a scan is, from its NIfTI headers and BIDS sidecars, and the grid it is reconstructed on.
//!
//! The front end reads the files (`qsmxt` from a BIDS directory, qsmbly from what the user
//! loaded) and hands the values over; everything decided from them is decided here.

use serde::{Deserialize, Serialize};

use crate::config::PipelineConfig;
use crate::error::EngineError;
use crate::record::{Choice, Decision, Topic};

/// The facts about one scan that decide what it can produce and how it is reconstructed: the
/// acquisition from its headers and sidecars, and which bring-your-own derivatives the config
/// names were found for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScanFacts {
    /// The matrix size of the first echo, as acquired.
    pub dims: (usize, usize, usize),
    /// The voxel size in mm, when the front end read it from the header, as
    /// [`crate::inputs::ScanInputs::facts`] does from the first image (the pipeline rules that
    /// depend on it stay silent until it is known: [`crate::recommendations`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voxel_size: Option<(f64, f64, f64)>,
    /// The first phase image's affine, when the front end read its header: with it, the B0
    /// direction a run reconstructs with is known before the run ([`planned_b0_direction`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affine: Option<[f64; 16]>,
    pub n_echoes: usize,
    /// Echo times in seconds, in the order the echoes are processed: increasing, for a scan
    /// `qsmxt` read from BIDS.
    pub echo_times: Vec<f64>,
    /// The files' echo numbers, in the order the echoes are processed, when that is not the
    /// numbers' own order: `qsmxt` sorts a run's echoes by echo time (QSMxT#631), and outputs and
    /// messages give each echo its file's number ([`ScanFacts::echo_number`]). Empty when the
    /// echoes are processed in the order of their numbers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub echo_numbers: Vec<u32>,
    /// Magnitude images, or real/imaginary input (which gives them).
    pub has_magnitude: bool,
    /// Why the scan's magnitude images are not used, when it has some on another grid than the
    /// phase's ([`crate::magnitude_grid::MagnitudeGrid::Different`]): the run then goes ahead on
    /// the phase alone, as a scan without magnitude (`has_magnitude` false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magnitude_unused: Option<String>,
    /// Uncombined receive-coil channels; 1 for combined data.
    pub n_coils: usize,
    /// Given as real and imaginary parts rather than magnitude and phase.
    pub real_imaginary: bool,
    /// Tesla: the field strength phase is converted to ppm with, `ImagingFrequency / γ̄` when the
    /// scan gives a centre frequency, else the nominal one ([`working_field_strength`]).
    pub field_strength: f64,
    /// The nominal field strength (`MagneticFieldStrength`), when it differs from
    /// [`field_strength`](Self::field_strength) because the scan gives `ImagingFrequency`; what
    /// output sidecars and the methods text report as the scanner's field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nominal_field_strength: Option<f64>,
    /// `ImagingFrequency` (MHz), when the scan gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imaging_frequency: Option<f64>,
    /// B0 direction in voxel coordinates, when a sidecar declares `B0_dir`.
    pub b0_dir: Option<(f64, f64, f64)>,
    /// Echo times of a matched multi-echo spin-echo (MESE) acquisition, if there is one.
    pub mese_echo_times: Option<Vec<f64>>,
    /// A brain mask from `--use-custom-masks`' tool was found for this scan.
    pub custom_mask: bool,
    /// A segmentation from `--use-custom-dseg`'s tool was found for this scan.
    pub custom_dseg: bool,
    /// A susceptibility map from `--use-custom-qsm`'s tool was found.
    pub custom_qsm: bool,
    /// An R2 map from `--use-custom-r2`'s tool was found.
    pub custom_r2: bool,
    /// An R2' map from `--use-custom-r2prime`'s tool was found.
    pub custom_r2prime: bool,
    /// The sidecar's `Manufacturer`, when it has one: for the pipeline rules that depend on the
    /// vendor ([`crate::recommendations`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    /// The readout polarity of a multi-echo acquisition, when the sidecar gives it
    /// (`ReadoutPolarity`, which `qsmxt dicom-convert` writes from the DICOM header where it
    /// can: [`ReadoutPolarity`]). A bipolar readout needs bipolar correction
    /// ([`crate::normalise`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readout_polarity: Option<ReadoutPolarity>,
    /// Whether the phase (every coil's, for uncombined coils) is already in radians, so that phase
    /// scaling would leave it as it is ([`crate::stages::phase::RadiansCheck`]), when the front end
    /// knows. `None` (the usual case) leaves it to the load step, which reads the phase: the plan
    /// then has phase scaling, and the run skips it for phase in radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_in_radians: Option<bool>,
    /// The items this run takes from other results sets ([`crate::compose`]): the load step
    /// writes them, and the steps that would make them are left out of the plan. Empty for a run
    /// that builds on nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty", with = "crate::store::item_keys")]
    pub sourced: Vec<crate::store::Item>,
}

/// Whether the echoes of a multi-echo gradient echo were read out with the same gradient polarity
/// (monopolar, "flyback") or alternating polarity (bipolar). A bipolar readout gives odd and even
/// echoes opposite phase errors, which the field map takes for field unless they are corrected
/// (bipolar correction; MEDI's bipolar echo fit).
///
/// BIDS has no field for it. `qsmxt dicom-convert` writes the sidecar field `ReadoutPolarity`
/// (`"monopolar"` or `"bipolar"`) where the DICOM header says it: Siemens' protocol
/// (`ucReadOutMode` in the ASCCONV block, `0x1` monopolar, `0x2` bipolar). GE and Philips headers
/// say it in no field QSMxT can read reliably, so it is left out there; a user can add it to the
/// sidecar by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadoutPolarity {
    Monopolar,
    Bipolar,
}

impl ReadoutPolarity {
    /// The polarity a sidecar's `ReadoutPolarity` names: `"bipolar"` or `"monopolar"` (also
    /// `"unipolar"`, `"flyback"`), in any case; anything else is not known.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "bipolar" | "alternating" => Some(ReadoutPolarity::Bipolar),
            "monopolar" | "unipolar" | "flyback" => Some(ReadoutPolarity::Monopolar),
            _ => None,
        }
    }

    /// The polarity Siemens' `ucReadOutMode` gives, from the text of a protocol's ASCCONV block
    /// (`ucReadOutMode = 0x2`): `0x1` monopolar, `0x2` bipolar, as dcm2niix reads the same key.
    /// `None` without the key or with another value.
    pub fn from_ascconv(text: &str) -> Option<Self> {
        let begin = text.find("### ASCCONV BEGIN")?;
        let body = &text[begin..];
        let body = &body[..body.find("### ASCCONV END").unwrap_or(body.len())];
        body.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == "ucReadOutMode").then_some(())?;
            let v = value.trim().trim_matches('"');
            let n = match v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => v.parse().ok()?,
            };
            match n {
                1 => Some(ReadoutPolarity::Monopolar),
                2 => Some(ReadoutPolarity::Bipolar),
                _ => None,
            }
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            ReadoutPolarity::Monopolar => "monopolar",
            ReadoutPolarity::Bipolar => "bipolar",
        }
    }
}

impl ScanFacts {
    /// The facts of a combined-coil magnitude/phase scan, from its first echo's matrix size and
    /// every echo's sidecar, in echo order: what a front end that holds the files itself (qsmbly)
    /// has. Echo times are each sidecar's; the field strength and `B0_dir` are read as `qsmxt`
    /// reads a BIDS run's (the last echo that has one wins; a `B0_dir` without three components
    /// is ignored, with a warning), and the manufacturer is the first sidecar's. No
    /// bring-your-own derivatives: a front end that has them sets those fields itself.
    pub fn from_sidecars(
        dims: (usize, usize, usize), sidecars: &[QsmSidecar], has_magnitude: bool,
    ) -> Result<Self, EngineError> {
        let Some(last) = sidecars.last() else {
            return Err(EngineError::InvalidInput("a scan needs at least one echo".into()));
        };
        let mut b0_dir = None;
        for (n, sc) in sidecars.iter().enumerate() {
            match sc.b0_dir.as_deref() {
                Some(&[x, y, z]) => b0_dir = Some((x, y, z)),
                Some(dir) => log::warn!(
                    "B0 direction has {} components (expected 3), defaulting to (0,0,1): echo {}",
                    dir.len(), n + 1),
                None => {}
            }
        }
        Ok(ScanFacts {
            dims,
            voxel_size: None,
            affine: None,
            n_echoes: sidecars.len(),
            echo_times: sidecars.iter().map(|sc| sc.echo_time).collect(),
            echo_numbers: Vec::new(),
            has_magnitude,
            magnitude_unused: None,
            n_coils: 1,
            real_imaginary: false,
            field_strength: last.working_field_strength(),
            nominal_field_strength: last.imaging_frequency.map(|_| last.magnetic_field_strength),
            imaging_frequency: last.imaging_frequency,
            b0_dir,
            mese_echo_times: None,
            custom_mask: false,
            custom_dseg: false,
            custom_qsm: false,
            custom_r2: false,
            custom_r2prime: false, sourced: Vec::new(),
            manufacturer: sidecars[0].manufacturer.clone(),
            readout_polarity: sidecars.iter().find_map(|sc| sc.readout_polarity),
            phase_in_radians: None,
        })
    }
}

impl ScanFacts {
    /// The number outputs and messages give the `e`th echo processed (1-based): its file's echo
    /// number when the echoes were reordered ([`ScanFacts::echo_numbers`]), else `e`.
    pub fn echo_number(&self, e: usize) -> usize {
        e.checked_sub(1).and_then(|i| self.echo_numbers.get(i)).map_or(e, |&n| n as usize)
    }

    /// Whether the echoes are processed in another order than their numbers'.
    pub fn echoes_reordered(&self) -> bool {
        !self.echo_numbers.is_empty()
    }

    /// The acquisitions the echoes came from, each as the 0-based places of its echoes in the
    /// order they are processed: in the order of the echoes' numbers, each run of increasing echo
    /// times is one acquisition (two interleaved acquisitions are numbered one after the other,
    /// QSMxT#631). One acquisition of every echo when the echoes are in the order of their
    /// numbers.
    pub fn acquisitions(&self) -> Vec<Vec<usize>> {
        if !self.echoes_reordered() {
            return vec![(0..self.n_echoes).collect()];
        }
        let mut by_number: Vec<usize> = (0..self.echo_numbers.len()).collect();
        by_number.sort_by_key(|&i| self.echo_numbers[i]);
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for i in by_number {
            match groups.last_mut() {
                Some(g) if g.last().is_some_and(|&j| self.echo_times[j] < self.echo_times[i]) => g.push(i),
                _ => groups.push(vec![i]),
            }
        }
        for g in groups.iter_mut() {
            g.sort_unstable();
        }
        groups.sort_by_key(|g| g[0]);
        groups
    }

    /// B0's direction in voxel coordinates on the acquired grid: the sidecar's `B0_dir`, else the
    /// affine's ([`ScanFacts::affine`]); `None` when neither is known.
    pub fn acquired_b0_direction(&self) -> Option<(f64, f64, f64)> {
        self.b0_dir.or_else(|| self.affine.map(|a| qsm_core::geometry::b0_direction_from_affine(&a)))
    }
}

/// What the orientation gate cannot read from the config alone.
///
/// Only whether a measured R2 exists, which is what decides whether `--r2prime-strategy auto`
/// falls back to R2PRIMEnet. Both sources are judged optimistically — a declared
/// `--custom-r2-tool` whose derivative turns out to be missing, or a MESE that turns out to be
/// unreadable, both leave `auto` predicting R2′ after all. `qsmxt`'s R2′ stage warns when that
/// happens on a grid that was left oblique.
pub fn orientation_facts(facts: &ScanFacts, config: &PipelineConfig) -> crate::bridge::RunOrientationFacts {
    crate::bridge::RunOrientationFacts {
        has_measured_r2: facts.mese_echo_times.is_some() || config.separation.custom_r2_tool.is_some(),
        b0_dir: facts.acquired_b0_direction(),
    }
}

/// Relevant fields from a BIDS JSON sidecar. Serialises back to the sidecar's own field names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QsmSidecar {
    #[serde(rename = "EchoTime")]
    pub echo_time: f64,

    #[serde(rename = "MagneticFieldStrength")]
    pub magnetic_field_strength: f64,

    #[serde(rename = "B0_dir", default, skip_serializing_if = "Option::is_none")]
    pub b0_dir: Option<Vec<f64>>,

    /// `SliceThickness` (mm): the excited thickness, which for a 2D acquisition can be less than
    /// the slice pitch.
    #[serde(rename = "SliceThickness", default, skip_serializing_if = "Option::is_none")]
    pub slice_thickness: Option<f64>,
    /// `MRAcquisitionType`: "2D" or "3D".
    #[serde(rename = "MRAcquisitionType", default, skip_serializing_if = "Option::is_none")]
    pub mr_acquisition_type: Option<String>,
    /// `SliceEncodingDirection`: "i", "j" or "k", optionally with "-".
    #[serde(rename = "SliceEncodingDirection", default, skip_serializing_if = "Option::is_none")]
    pub slice_encoding_direction: Option<String>,
    /// `Manufacturer`, which decides the phase sign convention of real/imaginary input.
    #[serde(rename = "Manufacturer", default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    /// `ImagingFrequency` (MHz): the scanner's centre frequency. When given, phase is converted to
    /// ppm with it ([`QsmSidecar::working_field_strength`]).
    #[serde(rename = "ImagingFrequency", default, skip_serializing_if = "Option::is_none")]
    pub imaging_frequency: Option<f64>,
    /// `ReadoutPolarity` (not a BIDS field; [`ReadoutPolarity`]).
    #[serde(rename = "ReadoutPolarity", default, skip_serializing_if = "Option::is_none")]
    pub readout_polarity: Option<ReadoutPolarity>,
}

/// The field strength phase is converted to ppm with: `ImagingFrequency / γ̄` when the sidecar
/// gives a centre frequency, else the nominal `MagneticFieldStrength`. The toolboxes that convert
/// with the scanner's frequency (MEDI, the χ-separation toolbox) read it from the header; on a
/// Siemens "3 T" (2.89 T) the two differ by about 3.5 % (decided 2026-11-10, every run).
pub fn working_field_strength(nominal: f64, imaging_frequency: Option<f64>) -> f64 {
    match imaging_frequency {
        Some(f) if f.is_finite() && f > 0.0 => f / qsm_core::constants::GAMMA_BAR_MHZ_PER_T,
        _ => nominal,
    }
}

/// The field strength a run converts phase to ppm with: the scan's working field strength
/// ([`working_field_strength`]), or its nominal one with
/// `field_mapping.field_strength_source = nominal`.
pub fn run_field_strength(facts: &ScanFacts, config: &PipelineConfig) -> f64 {
    match config.field_mapping.field_strength_source {
        crate::enums::FieldStrengthSource::CentreFrequency => facts.field_strength,
        crate::enums::FieldStrengthSource::Nominal => facts.nominal_field_strength.unwrap_or(facts.field_strength),
    }
}

impl QsmSidecar {
    /// A sidecar giving only the echo time and field strength.
    pub fn bare(echo_time: f64, magnetic_field_strength: f64) -> Self {
        QsmSidecar {
            echo_time, magnetic_field_strength, b0_dir: None, slice_thickness: None,
            mr_acquisition_type: None, slice_encoding_direction: None, manufacturer: None,
            imaging_frequency: None, readout_polarity: None,
        }
    }

    /// The field strength this sidecar's phase is converted to ppm with ([`working_field_strength`]).
    pub fn working_field_strength(&self) -> f64 {
        working_field_strength(self.magnetic_field_strength, self.imaging_frequency)
    }

    /// The QSM-relevant fields of a parsed sidecar. `Err` names the required field that is
    /// missing (or not a number): `EchoTime` or `MagneticFieldStrength`.
    pub fn from_json(value: &serde_json::Value) -> Result<Self, &'static str> {
        let echo_time = value.get("EchoTime").and_then(|v| v.as_f64()).ok_or("EchoTime")?;
        let magnetic_field_strength = value
            .get("MagneticFieldStrength")
            .and_then(|v| v.as_f64())
            .ok_or("MagneticFieldStrength")?;

        let b0_dir = value.get("B0_dir").and_then(|v| {
            v.as_array().map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_f64())
                    .collect::<Vec<f64>>()
            })
        });

        let string = |k: &str| value.get(k).and_then(|v| v.as_str()).map(str::to_string);
        Ok(QsmSidecar {
            echo_time,
            magnetic_field_strength,
            b0_dir,
            slice_thickness: value.get("SliceThickness").and_then(|v| v.as_f64()),
            mr_acquisition_type: string("MRAcquisitionType"),
            slice_encoding_direction: string("SliceEncodingDirection"),
            manufacturer: string("Manufacturer"),
            imaging_frequency: value.get("ImagingFrequency").and_then(|v| v.as_f64()),
            readout_polarity: string("ReadoutPolarity").as_deref().and_then(ReadoutPolarity::from_name),
        })
    }
}

/// The facts of a typical scan, for a plan made before any data is read (the TUI's Methods tab
/// with no run chosen, `qsmxt pipelines show`): a 5-echo, 3 T whole-brain scan with magnitude.
/// What only the data says (whether the phase is in radians, whether the grid is resampled) is
/// left unknown, so the graph draws those steps as conditional.
pub fn typical_scan() -> ScanFacts {
    ScanFacts {
        dims: (256, 256, 176),
        voxel_size: None,
        affine: None,
        n_echoes: 5,
        echo_times: vec![0.004, 0.008, 0.012, 0.016, 0.020],
        echo_numbers: Vec::new(),
        has_magnitude: true,
        magnitude_unused: None,
        n_coils: 1,
        real_imaginary: false,
        field_strength: 3.0,
        nominal_field_strength: None,
        imaging_frequency: None,
        b0_dir: None,
        mese_echo_times: None,
        custom_mask: false,
        custom_dseg: false,
        custom_qsm: false,
        custom_r2: false,
        custom_r2prime: false, sourced: Vec::new(),
        manufacturer: None,
        readout_polarity: None,
        phase_in_radians: None,
    }
}

/// Metadata about the run, extracted during the load step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunMetadata {
    pub dims: (usize, usize, usize),
    pub voxel_size: (f64, f64, f64),
    pub affine: [f64; 16],
    pub n_echoes: usize,
    pub echo_times: Vec<f64>,
    pub b0_direction: (f64, f64, f64),
    pub field_strength: f64,
    pub has_magnitude: bool,
    /// Set when the run is being resampled to a cardinal-aligned grid: the dims and affine of the
    /// files as they sit on disk. `dims`/`voxel_size`/`affine` above are then the *working* grid
    /// every stage after `resample_axial` sees, and `b0_direction` is `(0,0,1)`.
    #[serde(default)]
    pub source_geometry: Option<((usize, usize, usize), [f64; 16])>,
    /// `(thickness mm, voxel axis)` of the acquisition's slices on the working grid, when the
    /// sidecar records them and the grid was not resampled; qsm-core's stages check it for a
    /// gap. `None` = not known (or `--ignore-slice-gap`).
    #[serde(default)]
    pub slice_geometry: Option<(f64, usize)>,
    /// The first phase image's header orientation, while the run works on that image's grid (not
    /// resampled): the image geometry N4 is given is the one ITK reads from it ([`itk_geometry`]).
    #[serde(default)]
    pub orientation: Option<HeaderOrientation>,
    /// The phase as given is already in radians (the load step's decision,
    /// [`ScanFacts::phase_in_radians`]): phase scaling is skipped, and the steps after it read the
    /// phase as given. Always false for real and imaginary parts.
    #[serde(default)]
    pub phase_in_radians: bool,
    /// The acquisitions the echoes came from ([`ScanFacts::acquisitions`]), when there are
    /// several: field mapping removes each one's phase offset from its own echoes. Empty for one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub echo_groups: Vec<Vec<usize>>,
}

/// How far B0 may sit from the slice normal before an axial-only algorithm is given resampled
/// data. Acquisitions carry sub-degree tilts from rounding in the affine; resampling for those
/// costs an interpolation and buys nothing.
pub const AXIAL_ONLY_TOLERANCE_DEG: f64 = 1.0;

/// Whether B0 sits far enough from the slice normal of the grid `affine` describes that an
/// axial-only algorithm is given resampled data ([`AXIAL_ONLY_TOLERANCE_DEG`]).
pub fn tilted_for_axial_only(affine: &[f64; 16]) -> bool {
    qsm_core::geometry::b0_angle_from_affine(affine) > AXIAL_ONLY_TOLERANCE_DEG
}

/// Whether [`resolve_geometry`] can resample a run of `config` on the scan `facts` describes to an
/// axial grid, whatever its header says: an algorithm that only understands axial data is
/// configured, or `pipeline.axial_resampling` is on and no sidecar gives B0's direction. When it
/// cannot, the run is never resampled, and the plan has no resampling step and its graph no return
/// to the acquired grid.
pub fn can_resample(facts: &ScanFacts, config: &PipelineConfig) -> bool {
    !crate::bridge::axial_only_algorithms(config, orientation_facts(facts, config)).is_empty()
        || (config.pipeline.axial_resampling && facts.b0_dir.is_none())
}

/// Work out the grid and B0 direction the pipeline will actually reconstruct on, from the first
/// phase image's header (`dims`, `voxel_size`, `affine`).
///
/// The dipole kernel is built in voxel space, so an oblique acquisition has to be handled one of
/// two ways, and doing neither is what leaves susceptibility contrast on the floor:
///
/// 1. **Resample to a cardinal-aligned grid** (`--obliquity-threshold`, as QSMxT 8.x did), after
///    which B0 is `(0,0,1)` by construction. Costs one interpolation of every echo.
/// 2. **Keep the grid and rotate the kernel**, using the true B0 direction from the affine.
///
/// A sidecar `B0_dir` always wins, since it describes the acquisition better than the affine can.
pub fn resolve_geometry(
    dims: (usize, usize, usize),
    voxel_size: (f64, f64, f64),
    affine: [f64; 16],
    facts: &ScanFacts,
    config: &PipelineConfig,
) -> RunMetadata {
    let obliquity = qsm_core::geometry::obliquity_from_affine(&affine);
    let tilt = qsm_core::geometry::b0_angle_from_affine(&affine);
    let threshold = config.pipeline.obliquity_threshold;
    let axes = qsm_core::geometry::obliquity_axes_from_affine(&affine);

    let mut meta = RunMetadata {
        dims,
        voxel_size,
        affine,
        n_echoes: facts.n_echoes,
        echo_times: facts.echo_times.clone(),
        b0_direction: (0.0, 0.0, 1.0),
        field_strength: run_field_strength(facts, config),
        has_magnitude: facts.has_magnitude,
        source_geometry: None, slice_geometry: None, orientation: None,
        phase_in_radians: false,
        echo_groups: Some(facts.acquisitions()).filter(|g| g.len() > 1).unwrap_or_default(),
    };

    if obliquity > 0.01 {
        log::info!(
            "Obliquity {:.1}° (per-axis {:.1}/{:.1}/{:.1}°); B0 is {:.1}° from the slice normal",
            obliquity, axes[0], axes[1], axes[2], tilt
        );
    }

    match grid_choice(&affine, facts, config) {
        GridChoice::Sidecar(dir) => {
            meta.b0_direction = dir;
            log::info!("B0 direction {:?} (from the JSON sidecar)", dir);
        }
        GridChoice::Axial { forced_by } => {
            if let Some(axial_only) = &forced_by {
                log::info!(
                    "Resampling to axial because {} {} B0 along the slice normal on this scan; B0 is \
                     {:.1}° from the slice normal here",
                    axial_only.join(", "),
                    if axial_only.len() == 1 { "needs" } else { "need" },
                    tilt
                );
            }
            // A matched MESE used to veto this, on both branches: the GRE would move to a cardinal
            // grid and the MESE, read straight from BIDS, would be left behind. It no longer does,
            // because the MESE is no longer assumed to share the GRE's grid — `qsmxt` resamples it
            // onto whatever grid is chosen here. That also makes a MESE acquired on its own grid
            // usable, which is the ordinary case and used to be discarded.
            let grid = qsm_core::geometry::axial_grid_for(dims.0, dims.1, dims.2, &affine);
            let why = if forced_by.is_some() {
                "required by the chosen algorithm".to_string()
            } else {
                format!("obliquity {obliquity:.1}° > threshold {threshold:.1}°")
            };
            log::info!(
                "Resampling to axial: {}x{}x{} -> {}x{}x{} ({}); B0 becomes (0, 0, 1)",
                dims.0, dims.1, dims.2,
                grid.dims.0, grid.dims.1, grid.dims.2, why
            );
            if facts.mese_echo_times.is_some() {
                log::info!("The matched MESE acquisition will be resampled onto the same grid");
            }
            meta.source_geometry = Some((dims, affine));
            meta.dims = grid.dims;
            meta.voxel_size = grid.voxel_size;
            meta.affine = grid.affine;
            meta.b0_direction = (0.0, 0.0, 1.0);
        }
        GridChoice::Acquired(dir) => {
            // No resampling: build the kernel on the acquired grid, with B0 where it actually points.
            meta.b0_direction = dir;
            if tilt > 0.5 {
                log::info!(
                    "B0 direction ({:.3}, {:.3}, {:.3}) from the affine; pass --axial-resampling to \
                     resample to axial instead",
                    meta.b0_direction.0, meta.b0_direction.1, meta.b0_direction.2
                );
            }
        }
    }
    meta
}

/// The grid a run reconstructs on and its B0 direction, as [`resolve_geometry`] decides them.
enum GridChoice {
    /// The acquired grid, with the sidecar's `B0_dir`.
    Sidecar((f64, f64, f64)),
    /// Resampled to an axial grid, where B0 is `(0, 0, 1)`: forced by the algorithms named (which
    /// take no B0 direction), or by `pipeline.axial_resampling` (`None`).
    Axial { forced_by: Option<Vec<String>> },
    /// The acquired grid, with B0 from the affine.
    Acquired((f64, f64, f64)),
}

fn grid_choice(affine: &[f64; 16], facts: &ScanFacts, config: &PipelineConfig) -> GridChoice {
    // An algorithm that needs axial data on this scan settles the question before anything else
    // does: one that takes no B0 direction, or LPCNN and iQSM+ when B0 is not closest to the slice
    // axis (the sidecar's B0_dir, else this affine's). The only way to reconstruct correctly is to
    // move the data. Below the obliquity threshold the tilt is small enough not to bother.
    let b0_dir = facts.b0_dir.or_else(|| Some(qsm_core::geometry::b0_direction_from_affine(affine)));
    let orientation = crate::bridge::RunOrientationFacts { b0_dir, ..orientation_facts(facts, config) };
    let axial_only = crate::bridge::axial_only_algorithms(config, orientation);
    if !axial_only.is_empty() && tilted_for_axial_only(affine) {
        return GridChoice::Axial { forced_by: Some(axial_only) };
    }
    // A sidecar B0_dir is authoritative for anything that can use a direction at all.
    if let Some(dir) = facts.b0_dir {
        return GridChoice::Sidecar(dir);
    }
    let obliquity = qsm_core::geometry::obliquity_from_affine(affine);
    if config.pipeline.axial_resampling && obliquity > config.pipeline.obliquity_threshold {
        return GridChoice::Axial { forced_by: None };
    }
    GridChoice::Acquired(qsm_core::geometry::b0_direction_from_affine(affine))
}

/// The B0 direction, in voxel coordinates, that a run of `config` on this scan reconstructs with
/// ([`resolve_geometry`]'s), when it is known before the run: from the affine when the front end
/// read it ([`ScanFacts::affine`]); without it, the sidecar's `B0_dir` when no algorithm that
/// needs axial data runs. `None` otherwise.
pub fn planned_b0_direction(facts: &ScanFacts, config: &PipelineConfig) -> Option<(f64, f64, f64)> {
    match facts.affine {
        Some(affine) => Some(match grid_choice(&affine, facts, config) {
            GridChoice::Sidecar(dir) | GridChoice::Acquired(dir) => dir,
            GridChoice::Axial { .. } => (0.0, 0.0, 1.0),
        }),
        None => facts.b0_dir.filter(|_| {
            crate::bridge::axial_only_algorithms(config, orientation_facts(facts, config)).is_empty()
        }),
    }
}

/// qsm-core's scan metadata for a stage working on the run's (working) grid, with the slice
/// geometry for qsm-core's slice-gap check and the working grid's affine — after axial
/// resampling that is the resampled grid's, which is the grid the stages run on.
pub fn scan_metadata(meta: &RunMetadata) -> qsm_core::pipeline::ScanMetadata {
    let mut m = crate::bridge::to_scan_metadata(
        meta.dims, meta.voxel_size, &meta.echo_times, meta.field_strength, meta.b0_direction,
        Some(meta.affine),
    );
    m.slice_geometry = meta.slice_geometry.map(|(thickness, axis)| qsm_core::grid::SliceGeometry { thickness, axis });
    m
}

/// [`scan_metadata`] for a stage working on the box `cb` of the run's grid (same voxel size; the
/// affine moved to the box's first voxel).
pub fn scan_metadata_in(meta: &RunMetadata, cb: &qsm_core::crop::CropBox) -> qsm_core::pipeline::ScanMetadata {
    let mut m = scan_metadata(meta);
    m.dims = cb.dims;
    m.affine = Some(cropped_affine(&meta.affine, cb.origin));
    m
}

/// The orientation fields of a NIfTI-1 header as the file stores them: `pixdim[0..=3]` (qfac and
/// the voxel size), the qform (its code, quaternion and offset) and the sform (its code and rows).
/// Carried from the first phase image to the inhomogeneity correction, so N4 gets exactly the
/// image geometry ITK reads from that file ([`itk_geometry`]): the affine the run reads (sform,
/// else qform, [`qsm_core::io::load_nifti`]) is not always the form ITK chooses, and an affine
/// rebuilt from a quaternion is not bit for bit ITK's single-precision matrix.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeaderOrientation {
    /// `pixdim[0]` (qfac), then `pixdim[1..=3]`.
    pub pixdim: [f32; 4],
    pub qform_code: i16,
    /// `quatern_b`, `quatern_c`, `quatern_d`, `qoffset_x`, `qoffset_y`, `qoffset_z`.
    pub quatern: [f32; 6],
    pub sform_code: i16,
    /// `srow_x`, `srow_y`, `srow_z`.
    pub srow: [[f32; 4]; 3],
}

impl HeaderOrientation {
    /// The orientation fields of `h`.
    pub fn of(h: &nifti::NiftiHeader) -> Self {
        Self {
            pixdim: [h.pixdim[0], h.pixdim[1], h.pixdim[2], h.pixdim[3]],
            qform_code: h.qform_code,
            quatern: [h.quatern_b, h.quatern_c, h.quatern_d, h.quatern_x, h.quatern_y, h.quatern_z],
            sform_code: h.sform_code,
            srow: [h.srow_x, h.srow_y, h.srow_z],
        }
    }

    /// The orientation fields of a NIfTI-1 file's header (`.nii` or `.nii.gz` bytes).
    ///
    /// # Errors
    /// If the bytes do not start with a NIfTI-1 header.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let header = if bytes.starts_with(&[0x1f, 0x8b]) {
            nifti::NiftiHeader::from_reader(flate2::read::GzDecoder::new(bytes))
        } else {
            nifti::NiftiHeader::from_reader(bytes)
        };
        header.map(|h| Self::of(&h)).map_err(|e| format!("the NIfTI header could not be read: {e}"))
    }

    /// A 3-D header of `dims` with these orientation fields.
    fn header(&self, dims: (usize, usize, usize)) -> nifti::NiftiHeader {
        nifti::NiftiHeader {
            dim: [3, dims.0 as u16, dims.1 as u16, dims.2 as u16, 1, 1, 1, 1],
            pixdim: [self.pixdim[0], self.pixdim[1], self.pixdim[2], self.pixdim[3], 1.0, 1.0, 1.0, 1.0],
            qform_code: self.qform_code,
            quatern_b: self.quatern[0],
            quatern_c: self.quatern[1],
            quatern_d: self.quatern[2],
            quatern_x: self.quatern[3],
            quatern_y: self.quatern[4],
            quatern_z: self.quatern[5],
            sform_code: self.sform_code,
            srow_x: self.srow[0],
            srow_y: self.srow[1],
            srow_z: self.srow[2],
            ..Default::default()
        }
    }
}

/// The image geometry ITK (as ANTs runs N4) reads for the run's grid: qsm-core's
/// [`ItkGeometry::from_nifti_header`](qsm_core::utils::ItkGeometry::from_nifti_header) of the
/// first phase image's own header ([`RunMetadata::orientation`]) when the run works on that
/// image's grid, which is what `N4BiasFieldCorrection` reads from the file. Otherwise (the run is
/// resampled onto an axial grid, or the front end did not read the header's orientation) that of
/// the NIfTI-1 header carrying the working grid's `affine` as its sform (`sform_code` 1) and
/// `voxel_size` as its `pixdim`: the grid the magnitude is corrected on.
///
/// # Errors
/// If ITK would refuse the orientation (no qform and a sform that is not orthonormal).
pub fn itk_geometry(meta: &RunMetadata) -> Result<qsm_core::utils::ItkGeometry, qsm_core::error::InputError> {
    match &meta.orientation {
        Some(o) => qsm_core::utils::ItkGeometry::from_nifti_header(&o.header(meta.dims)),
        None => itk_geometry_of_grid(meta.dims, meta.voxel_size, &meta.affine),
    }
}

/// The image geometry ITK reads from the NIfTI-1 header that carries `affine` as its sform
/// (`sform_code` 1) and `voxel_size` as its `pixdim`.
fn itk_geometry_of_grid(
    dims: (usize, usize, usize), voxel_size: (f64, f64, f64), affine: &[f64; 16],
) -> Result<qsm_core::utils::ItkGeometry, qsm_core::error::InputError> {
    let row = |r: usize| [affine[4 * r] as f32, affine[4 * r + 1] as f32, affine[4 * r + 2] as f32, affine[4 * r + 3] as f32];
    let h = nifti::NiftiHeader {
        dim: [3, dims.0 as u16, dims.1 as u16, dims.2 as u16, 1, 1, 1, 1],
        pixdim: [1.0, voxel_size.0 as f32, voxel_size.1 as f32, voxel_size.2 as f32, 1.0, 1.0, 1.0, 1.0],
        qform_code: 0,
        sform_code: 1,
        srow_x: row(0),
        srow_y: row(1),
        srow_z: row(2),
        ..Default::default()
    };
    qsm_core::utils::ItkGeometry::from_nifti_header(&h)
}

/// The affine of a sub-grid whose voxel (0,0,0) is voxel `origin` of the grid `affine` describes.
fn cropped_affine(affine: &[f64; 16], origin: (isize, isize, isize)) -> [f64; 16] {
    let o = [origin.0 as f64, origin.1 as f64, origin.2 as f64];
    let mut a = *affine;
    for r in 0..3 {
        a[4 * r + 3] += (0..3).map(|c| affine[4 * r + c] * o[c]).sum::<f64>();
    }
    a
}

/// The acquisition's slices, as `(thickness mm, voxel axis)`, when the sidecar says enough to
/// check them for a gap: `SliceThickness`, and either `MRAcquisitionType` "2D" or a thickness
/// that differs from the pitch (a 3D acquisition records its partition thickness, the pitch, so
/// there is nothing to check). The axis is `SliceEncodingDirection`'s, else the coarsest one.
pub fn slice_geometry_from_sidecar(sc: &QsmSidecar, voxel_size: (f64, f64, f64)) -> Option<(f64, usize)> {
    let thickness = sc.slice_thickness?;
    let vs = [voxel_size.0, voxel_size.1, voxel_size.2];
    let axis = match sc.slice_encoding_direction.as_deref().map(|d| d.trim_end_matches('-')) {
        Some("i") => 0,
        Some("j") => 1,
        Some("k") => 2,
        _ => (0..3).rev().max_by(|&a, &b| vs[a].total_cmp(&vs[b])).unwrap_or(2),
    };
    let is_2d = sc.mr_acquisition_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("2D"));
    let differs = (thickness - vs[axis]).abs() > 0.01 * vs[axis];
    (is_2d || differs).then_some((thickness, axis))
}

/// `(thickness mm, voxel axis)` of an acquisition's slices ([`RunMetadata::slice_geometry`]).
pub type SliceGeometry = (f64, usize);

/// Refuse a gapped acquisition before any work, unless `--ignore-slice-gap` (or nothing that
/// needs a contiguous grid was asked for). Checked on the acquired grid (`dims`, `voxel_size`),
/// so it holds whether or not the run is then resampled. Returns the geometry to hand qsm-core
/// (on the working grid `meta`), and the decision to reconstruct across a gap, when there is one.
pub fn check_slice_gap(
    sc: &QsmSidecar, dims: (usize, usize, usize), voxel_size: (f64, f64, f64), meta: &RunMetadata,
    config: &PipelineConfig,
) -> Result<(Option<SliceGeometry>, Option<Decision>), EngineError> {
    let Some((thickness, axis)) = slice_geometry_from_sidecar(sc, voxel_size) else { return Ok((None, None)) };
    let (nx, ny, nz) = dims;
    let (vx, vy, vz) = voxel_size;
    let grid = qsm_core::Grid::new(nx, ny, nz, vx, vy, vz);
    if let Err(gap) = grid.require_contiguous_slices(thickness, axis) {
        if config.pipeline.ignore_slice_gap {
            log::warn!("{gap}; reconstructing anyway (--ignore-slice-gap): treat the result as unreliable");
            return Ok((None, Some(Decision::new(Topic::SliceGap, Choice::Ignored,
                "The slices are separated by a gap, and were reconstructed as if contiguous.").with_detail(gap.to_string()))));
        }
        if config.pipeline.do_qsm {
            return Err(EngineError::Config(format!(
                "{gap} (from the sidecar's SliceThickness). QSM needs contiguous slices; pass \
                 --ignore-slice-gap to reconstruct anyway")));
        }
        log::warn!("{gap}; no QSM was asked for, so continuing");
        return Ok((None, None));
    }
    // Contiguous: hand the geometry on, unless resampling moved the slices off the grid's axes.
    Ok((if meta.source_geometry.is_none() { Some((thickness, axis)) } else { None }, None))
}


/// What [`resolve_geometry`] decided about the grid of a run on `meta`, where there was a choice:
/// resampled to axial or kept as acquired when `--axial-resampling` is on or an algorithm the run
/// uses needs axial data, and nothing otherwise.
pub fn grid_decision(meta: &RunMetadata, facts: &ScanFacts, config: &PipelineConfig) -> Option<Decision> {
    let acquired_affine = meta.source_geometry.map_or(meta.affine, |(_, a)| a);
    let axial_only = crate::bridge::axial_only_algorithms(config, orientation_facts(facts, config));
    if !config.pipeline.axial_resampling && axial_only.is_empty() {
        return None;
    }
    let obliquity = qsm_core::geometry::obliquity_from_affine(&acquired_affine);
    let tilt = qsm_core::geometry::b0_angle_from_affine(&acquired_affine);
    let detail = format!("{obliquity:.1}° oblique, B0 {tilt:.1}° from the slice normal");
    Some(if meta.source_geometry.is_none() {
        Decision::new(Topic::Grid, Choice::Acquired, "Processed on the acquired grid.").with_detail(detail)
    } else if !axial_only.is_empty() && tilted_for_axial_only(&acquired_affine) {
        Decision::new(Topic::Grid, Choice::ResampledForAlgorithm,
            "Resampled onto an axial grid, as an algorithm the run uses needs B0 along the slice normal on this scan.")
            .with_detail(format!("{detail}; {}", axial_only.join(", ")))
    } else {
        Decision::new(Topic::Grid, Choice::Resampled, "Resampled onto an axial grid, the acquisition being oblique.")
            .with_detail(detail)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The readout polarity, from a sidecar's `ReadoutPolarity` and from Siemens' ASCCONV
    /// `ucReadOutMode`, as `qsmxt dicom-convert` reads it.
    #[test]
    fn the_readout_polarity_is_read_from_sidecars_and_siemens_protocols() {
        assert_eq!(ReadoutPolarity::from_name(" Bipolar "), Some(ReadoutPolarity::Bipolar));
        assert_eq!(ReadoutPolarity::from_name("monopolar"), Some(ReadoutPolarity::Monopolar));
        assert_eq!(ReadoutPolarity::from_name("dual"), None);
        let ascconv = |v: &str| format!(
            "junk\n### ASCCONV BEGIN ###\nlContrasts                               = 5\nucReadOutMode                            = {v}\n### ASCCONV END ###\nucReadOutMode = 0x2");
        assert_eq!(ReadoutPolarity::from_ascconv(&ascconv("0x2")), Some(ReadoutPolarity::Bipolar));
        assert_eq!(ReadoutPolarity::from_ascconv(&ascconv("0x1")), Some(ReadoutPolarity::Monopolar));
        assert_eq!(ReadoutPolarity::from_ascconv(&ascconv("0x4")), None);
        // Only inside the block, and only the exact key.
        assert_eq!(ReadoutPolarity::from_ascconv("### ASCCONV BEGIN ###\nsKSpace.ucReadOutModeX = 0x2\n### ASCCONV END ###\nucReadOutMode = 0x2"), None);
        assert_eq!(ReadoutPolarity::from_ascconv("ucReadOutMode = 0x2"), None);
        let json = serde_json::json!({"EchoTime": 0.01, "MagneticFieldStrength": 3, "ReadoutPolarity": "bipolar"});
        let sc = QsmSidecar::from_json(&json).unwrap();
        assert_eq!(sc.readout_polarity, Some(ReadoutPolarity::Bipolar));
        let facts = ScanFacts::from_sidecars((4, 4, 4), &[sc.clone(), sc], true).unwrap();
        assert_eq!(facts.readout_polarity, Some(ReadoutPolarity::Bipolar));
    }

    /// A plan for a bipolar scan turns bipolar correction on, says so, and records it for the
    /// methods Note; the run takes the plan's configuration.
    #[test]
    fn a_bipolar_scan_is_planned_with_bipolar_correction() {
        let facts = ScanFacts { readout_polarity: Some(ReadoutPolarity::Bipolar), ..crate::plan::tests::facts() };
        assert!(facts.n_echoes >= 3, "{facts:?}");
        let config = PipelineConfig::default();
        let plan = crate::plan::plan(&config, &facts);
        assert!(plan.config.field_mapping.bipolar_correction);
        let a = plan.adjustments.iter().find(|a| a.rule == "qsmxt.bipolar-readout").expect("adjusted");
        assert!(a.message.starts_with("Bipolar correction turned on: the scan's bipolar readout needs it"), "{}", a.message);
        assert!(plan.config.required_changes.contains(&a.message));
        assert!(config.normalised_as_planned(&plan).field_mapping.bipolar_correction);
        let mono = ScanFacts { readout_polarity: Some(ReadoutPolarity::Monopolar), ..facts };
        assert!(!crate::plan::plan(&config, &mono).config.field_mapping.bipolar_correction);
    }

    /// The B0 direction known before a run is the one the run reconstructs with: the affine's on
    /// the acquired grid, the sidecar's when it gives one, (0, 0, 1) when the run resamples to
    /// axial; without the affine, the sidecar's, unless the run may resample.
    #[test]
    fn the_planned_b0_direction_is_the_runs() {
        let (c, s) = (10f64.to_radians().cos(), 10f64.to_radians().sin());
        let tilted = [1.0, 0.0, 0.0, 0.0, 0.0, c, -s, 0.0, 0.0, s, c, 0.0, 0.0, 0.0, 0.0, 1.0];
        let facts = ScanFacts { affine: Some(tilted), ..crate::plan::tests::facts() };
        let config = PipelineConfig::default();
        let run = |f: &ScanFacts, c: &PipelineConfig| resolve_geometry(f.dims, (1.0, 1.0, 1.0), tilted, f, c).b0_direction;
        let planned = planned_b0_direction(&facts, &config).unwrap();
        assert_eq!(planned, run(&facts, &config));
        assert!(qsm_core::bgremove::b0_is_oblique(planned), "{planned:?}");
        assert_eq!(facts.acquired_b0_direction(), Some(planned));
        let mut resampling = config.clone();
        resampling.pipeline.axial_resampling = true;
        assert_eq!(planned_b0_direction(&facts, &resampling), Some((0.0, 0.0, 1.0)));
        assert_eq!(run(&facts, &resampling), (0.0, 0.0, 1.0));
        let sidecar = ScanFacts { b0_dir: Some((0.0, 0.0, 1.0)), ..facts.clone() };
        assert_eq!(planned_b0_direction(&sidecar, &resampling), Some((0.0, 0.0, 1.0)));
        assert_eq!(planned_b0_direction(&ScanFacts { affine: None, ..sidecar }, &config), Some((0.0, 0.0, 1.0)));
        assert_eq!(planned_b0_direction(&ScanFacts { affine: None, ..facts }, &config), None);
    }

    /// A configuration that cannot resample is never resampled, however oblique the scan; one
    /// that can is, on an oblique scan, unless a sidecar gives B0's direction and nothing needs
    /// axial data.
    #[test]
    fn a_run_is_resampled_only_where_the_configuration_can_resample() {
        let (c, s) = (40f64.to_radians().cos(), 40f64.to_radians().sin());
        let oblique = [1.0, 0.0, 0.0, 0.0, 0.0, c, -s, 0.0, 0.0, s, c, 0.0, 0.0, 0.0, 0.0, 1.0];
        let facts = crate::plan::tests::facts();
        let resampled = |config: &PipelineConfig, facts: &ScanFacts| {
            resolve_geometry(facts.dims, (1.0, 1.0, 1.0), oblique, facts, config).source_geometry.is_some()
        };
        let mut config = PipelineConfig::default();
        assert!(!can_resample(&facts, &config) && !resampled(&config, &facts), "the defaults keep the grid");
        config.pipeline.axial_resampling = true;
        assert!(can_resample(&facts, &config) && resampled(&config, &facts));
        let with_b0 = ScanFacts { b0_dir: Some((0.0, -s, c)), ..facts.clone() };
        assert!(!can_resample(&with_b0, &config) && !resampled(&config, &with_b0), "the sidecar's B0 is used");
        config.pipeline.axial_resampling = false;
        config.inversion.algorithm = crate::enums::QsmAlgorithm::Xqsm;
        config.inversion.dl_b0_aligned = crate::config::DlB0Aligned::Off;
        assert!(can_resample(&with_b0, &config) && resampled(&config, &with_b0), "xQSM off needs axial data");
    }

    /// An oblique scan with IR2QSM keeps its grid with `inversion.dl_b0_aligned` `rotate` (QSM.rs
    /// runs the network on a B0-aligned grid), and is resampled to axial with `off`; the plan
    /// and the run agree.
    #[test]
    fn ir2qsm_keeps_an_oblique_grid_unless_the_b0_aligned_grid_is_off() {
        let (c, s) = (20f64.to_radians().cos(), 20f64.to_radians().sin());
        let oblique = [1.0, 0.0, 0.0, 0.0, 0.0, c, -s, 0.0, 0.0, s, c, 0.0, 0.0, 0.0, 0.0, 1.0];
        let facts = ScanFacts { affine: Some(oblique), ..crate::plan::tests::facts() };
        let mut config = PipelineConfig::default();
        config.inversion.algorithm = crate::enums::QsmAlgorithm::Ir2qsm;
        let run = |config: &PipelineConfig| resolve_geometry(facts.dims, (1.0, 1.0, 1.0), oblique, &facts, config);
        let planned = |config: &PipelineConfig| crate::plan::plan(config, &facts).has(crate::plan::Stage::ResampleAxial);
        let meta = run(&config);
        assert!(meta.source_geometry.is_none() && !planned(&config) && !can_resample(&facts, &config), "rotate");
        assert!(qsm_core::bgremove::b0_is_oblique(meta.b0_direction), "the network is given the tilted B0");
        config.inversion.dl_b0_aligned = crate::config::DlB0Aligned::Off;
        let meta = run(&config);
        assert!(meta.source_geometry.is_some() && planned(&config), "off");
        assert_eq!(meta.b0_direction, (0.0, 0.0, 1.0));
    }

    /// N4 gets the geometry ITK reads from the scan's header: for an oblique, neurologically
    /// stored grid, the same as qsm-core reads back from the NIfTI file of that grid.
    #[test]
    fn n4_geometry_is_what_itk_reads_from_the_header() {
        let (c, s) = (0.3f64.cos(), 0.3f64.sin());
        let affine = [
            1.2 * c, 0.0, -2.0 * s, -90.5,
            0.0, 1.1, 0.0, -110.25,
            1.2 * s, 0.0, 2.0 * c, -60.0,
            0.0, 0.0, 0.0, 1.0,
        ];
        let (dims, vs) = ((6, 5, 4), (1.2, 1.1, 2.0));
        let file = qsm_core::io::save_nifti(&[0.0; 120], dims, vs, &affine).unwrap();
        let read = qsm_core::io::load_itk_geometry(&file).unwrap();
        let ours = itk_geometry_of_grid(dims, vs, &affine).unwrap();
        for i in 0..3 {
            assert!((ours.origin[i] - read.origin[i]).abs() < 1e-4, "{ours:?} vs {read:?}");
            assert!((ours.spacing[i] - read.spacing[i]).abs() < 1e-6, "{ours:?} vs {read:?}");
            for j in 0..3 {
                assert!((ours.direction[i][j] - read.direction[i][j]).abs() < 1e-5, "{ours:?} vs {read:?}");
            }
        }
        // LPS: the RAS x and y of the origin are negated.
        assert_eq!((ours.origin[0], ours.origin[1]), (90.5, 110.25));
        assert_ne!(ours, qsm_core::utils::ItkGeometry::axis_aligned([1.2, 1.1, 2.0]));
    }

    /// An oblique file whose qform and sform disagree (the sform an axis-aligned `ALIGNED_ANAT`
    /// one): ITK reads the qform, and so does the run's N4, from the header orientation the run
    /// carries, bit for bit. The affine the run reads (the sform) would give another geometry.
    #[test]
    fn n4_geometry_is_what_itk_reads_from_the_file_when_qform_and_sform_disagree() {
        let (c, s) = (0.3f64.cos(), 0.3f64.sin());
        let oblique = [
            1.2 * c, 0.0, -2.0 * s, -90.5,
            0.0, 1.1, 0.0, -110.25,
            1.2 * s, 0.0, 2.0 * c, -60.0,
            0.0, 0.0, 0.0, 1.0,
        ];
        let (dims, vs) = ((6, 5, 4), (1.2, 1.1, 2.0));
        let mut file = qsm_core::io::save_nifti(&[0.0; 120], dims, vs, &oblique).unwrap();
        // sform_code (offset 254) ALIGNED_ANAT, srow_x/y/z (280, 296, 312) axis-aligned.
        file[254..256].copy_from_slice(&2i16.to_le_bytes());
        let aligned: [f32; 12] = [1.2, 0.0, 0.0, -80.0, 0.0, 1.1, 0.0, -100.0, 0.0, 0.0, 2.0, -50.0];
        for (k, v) in aligned.iter().enumerate() {
            file[280 + 4 * k..284 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        let itk = qsm_core::io::load_itk_geometry(&file).unwrap();
        let read = qsm_core::io::load_nifti(&file).unwrap();
        assert_eq!(read.affine[3], -80.0, "the run reads the sform");
        let mut meta = RunMetadata {
            dims, voxel_size: read.voxel_size, affine: read.affine, n_echoes: 1, echo_times: vec![0.01],
            b0_direction: (0.0, 0.0, 1.0), field_strength: 3.0, has_magnitude: true,
            source_geometry: None, slice_geometry: None, orientation: None,
            phase_in_radians: false, echo_groups: Vec::new(),
        };

        meta.orientation = Some(HeaderOrientation::read(&file).unwrap());
        assert_eq!(itk_geometry(&meta).unwrap(), itk);
        meta.orientation = None;
        assert_ne!(itk_geometry(&meta).unwrap(), itk, "the sform is not what ITK reads here");

        // Gzipped, and through the JSON a front end keeps a grid in, the fields are the same.
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &file).unwrap();
        let orientation = HeaderOrientation::read(&gz.finish().unwrap()).unwrap();
        assert_eq!(Some(orientation), HeaderOrientation::read(&file).ok());
        let grid = crate::store::Geometry { dims, voxel_size: read.voxel_size, affine: read.affine, orientation: Some(orientation) };
        let json = serde_json::to_string(&grid).unwrap();
        assert_eq!(serde_json::from_str::<crate::store::Geometry>(&json).unwrap(), grid);
        assert!(HeaderOrientation::read(b"not a NIfTI file").is_err());
    }

    /// The run metadata a cached load step hands back is bit for bit what was saved (serde_json's
    /// `float_roundtrip`, #372): an oblique grid's affine one ulp off would put the rest of the run
    /// on a slightly different grid from a fresh one.
    #[test]
    fn run_metadata_survives_json_bit_for_bit() {
        let mut meta = crate::stages::magnitude::tests::meta_4x4x4();
        // Without `float_roundtrip`, about one in six of these parses back one ulp off.
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            x ^= x << 13; x ^= x >> 7; x ^= x << 17;
            f64::from_bits((x >> 12) | 0x3FF0_0000_0000_0000) * 0.123
        };
        let bits = |m: &RunMetadata| (
            m.affine.map(f64::to_bits),
            m.echo_times.iter().map(|t| t.to_bits()).collect::<Vec<_>>(),
            [m.voxel_size.0, m.voxel_size.1, m.voxel_size.2].map(f64::to_bits));
        for _ in 0..64 {
            meta.affine = std::array::from_fn(|_| next());
            meta.echo_times = (0..4).map(|_| next()).collect();
            meta.voxel_size = (next(), next(), next());
            let back: RunMetadata = serde_json::from_str(&serde_json::to_string(&meta).unwrap()).unwrap();
            assert_eq!(bits(&back), bits(&meta));
        }
    }

    fn sidecar(thickness: Option<f64>, acq: Option<&str>, dir: Option<&str>) -> QsmSidecar {
        QsmSidecar {
            echo_time: 0.004, magnetic_field_strength: 3.0, b0_dir: None,
            slice_thickness: thickness, mr_acquisition_type: acq.map(str::to_string),
            slice_encoding_direction: dir.map(str::to_string), manufacturer: None, imaging_frequency: None,
            readout_polarity: None,
        }
    }

    #[test]
    fn slice_geometry_is_read_only_where_a_gap_can_be_checked() {
        let vs = (0.8, 0.8, 3.0);
        assert_eq!(slice_geometry_from_sidecar(&sidecar(Some(2.0), Some("2D"), None), vs), Some((2.0, 2)));
        assert_eq!(slice_geometry_from_sidecar(&sidecar(Some(0.8), Some("2D"), Some("j-")), vs), Some((0.8, 1)));
        // 3D: the partition thickness is the pitch; nothing to check.
        assert_eq!(slice_geometry_from_sidecar(&sidecar(Some(3.0), Some("3D"), None), vs), None);
        // No SliceThickness: nothing can be said.
        assert_eq!(slice_geometry_from_sidecar(&sidecar(None, Some("2D"), None), vs), None);
        // A thickness that is not the pitch is checked even without MRAcquisitionType.
        assert_eq!(slice_geometry_from_sidecar(&sidecar(Some(2.0), None, None), vs), Some((2.0, 2)));
    }

    #[test]
    fn facts_are_read_from_the_echoes_sidecars() {
        let echo = |te: f64, dir: Option<Vec<f64>>| QsmSidecar { echo_time: te, b0_dir: dir, ..sidecar(None, None, None) };
        let facts = ScanFacts::from_sidecars(
            (4, 5, 6), &[echo(0.004, Some(vec![0.0, 0.1, 0.99])), echo(0.008, Some(vec![1.0]))], true).unwrap();
        assert_eq!((facts.dims, facts.n_echoes, facts.has_magnitude), ((4, 5, 6), 2, true));
        assert_eq!(facts.echo_times, [0.004, 0.008]);
        assert_eq!(facts.field_strength, 3.0);
        // A B0_dir without three components is ignored; the last usable one stands.
        assert_eq!(facts.b0_dir, Some((0.0, 0.1, 0.99)));
        assert_eq!((facts.n_coils, facts.real_imaginary, facts.custom_mask), (1, false, false));
        assert!(ScanFacts::from_sidecars((4, 5, 6), &[], true).is_err());
    }

    #[test]
    fn a_sidecar_is_read_from_its_json() {
        let v = serde_json::json!({
            "EchoTime": 0.01, "MagneticFieldStrength": 7.0, "B0_dir": [0.0, 0.0, 1.0],
            "MRAcquisitionType": "2D", "Manufacturer": "GE",
        });
        let sc = QsmSidecar::from_json(&v).unwrap();
        assert_eq!((sc.echo_time, sc.magnetic_field_strength), (0.01, 7.0));
        assert_eq!(sc.b0_dir, Some(vec![0.0, 0.0, 1.0]));
        assert_eq!(sc.mr_acquisition_type.as_deref(), Some("2D"));
        assert_eq!(sc.manufacturer.as_deref(), Some("GE"));
        assert!(sc.slice_thickness.is_none());
        assert_eq!(QsmSidecar::from_json(&serde_json::json!({"MagneticFieldStrength": 3})).unwrap_err(), "EchoTime");
        assert_eq!(QsmSidecar::from_json(&serde_json::json!({"EchoTime": 0.02})).unwrap_err(),
                   "MagneticFieldStrength");
    }
}
