//! Every echo's phase in radians, on the working grid, in up to five steps in data order, each
//! planned only where the scan needs it:
//!
//! 1. **Complex to magnitude/phase** (`complex_to_mag_phase`, for a scan given as real and
//!    imaginary parts): every echo's magnitude and phase (radians) from them, on the acquired
//!    grid. The phase it makes is in radians, so phase scaling never follows it.
//! 2. **Phase scaling** (`scale_phase`, when the phase is not already in radians): the phase
//!    rescaled to radians with one conversion for every echo (and every coil, for uncombined
//!    coils), on the acquired grid. Whether it is in radians is decided by the load step from the
//!    phase itself ([`RadiansCheck`]); a plan made before that has the step, which the run then
//!    skips for a scan in radians, as it skips the resampling of a run it does not resample.
//! 3. **Coil combination** (`combine_coils`, for uncombined receive coils): MCPC-3D-S on every
//!    coil's phase in radians and magnitude, on the acquired grid. It needs the phase in radians,
//!    so it comes after phase scaling.
//! 4. **The k-space Tukey window** (`tukey_window`, only when `pipeline.tukey_window` is on): on
//!    the acquired grid, where k-space is the scanner's, on the complex image the echo's phase in
//!    radians and its magnitude make. It changes the magnitude too.
//! 5. **Resampling to an axial grid** (`resample_axial`, planned when the configuration can
//!    resample: [`crate::scan::can_resample`]): magnitude and phase together through the complex
//!    domain. It does anything only when the run's grid is resampled; otherwise it is skipped,
//!    as the return to the acquired grid is.
//!
//! The last of them that runs writes the working-grid echoes every later step reads
//! ([`crate::store::Item::Phase`], [`crate::store::Item::Magnitude`]); the ones before it write
//! the echoes on the acquired grid for the next ([`Chain`]). Where none of them makes an echo's
//! phase or magnitude, the later steps read the one given ([`Chain::phase`],
//! [`Chain::magnitude`]): no step lists the scan's own magnitude among its outputs.
//!
//! The operations and their order are those of the single step that did the first three before,
//! followed by the window and the resampling.

use crate::config::PipelineConfig;
use crate::error::EngineError;
use crate::scan::RunMetadata;
use crate::store::Item;

mod step;

/// Where each of the phase steps reads and writes an echo, from which of them run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chain {
    /// The scan is given as real and imaginary parts: they are converted to magnitude and phase
    /// first.
    pub real_imaginary: bool,
    /// Phase scaling runs: the phase (every coil's, for uncombined coils) is not in radians.
    pub scaled: bool,
    /// The scan's uncombined coils are combined. The combined echoes are published, as they are
    /// on the working grid.
    pub coils: bool,
    /// The scan has magnitude (always, when the conversion or the coil combination makes it).
    pub has_magnitude: bool,
    /// The Tukey window runs.
    pub windowed: bool,
    /// The run is resampled to an axial grid (or, for a graph drawn without its grid, may be).
    pub resampled: bool,
}

impl Chain {
    /// The first step that makes the echoes (the conversion, phase scaling or the coil
    /// combination) is the last of the steps that runs: it writes the working echoes.
    pub fn first_is_last(&self) -> bool {
        !self.windowed && !self.resampled
    }

    /// The conversion or the coil combination makes the echoes' magnitude.
    pub fn makes_magnitude(&self) -> bool {
        self.real_imaginary || self.coils
    }

    /// A step makes every echo's phase before the Tukey window: the conversion, phase scaling of a
    /// scan's echoes, or the coil combination.
    fn makes_phase(&self) -> bool {
        self.real_imaginary || self.coils || self.scaled
    }

    /// Echo `e`'s phase in radians as the first step to make it writes it (the working echo when
    /// nothing comes after it), or as given when no step makes it.
    pub fn first_phase(&self, e: usize) -> Item {
        if !self.makes_phase() {
            Item::AcquiredPhase(e)
        } else if self.first_is_last() {
            Item::Phase(e)
        } else if self.real_imaginary {
            Item::ConvertedPhase(e)
        } else if self.coils {
            Item::CoilCombinedPhase(e)
        } else {
            Item::ScaledPhase(e)
        }
    }

    /// Echo `e`'s magnitude as the conversion or the coil combination writes it, or as given; none
    /// for a scan without magnitude.
    pub fn first_magnitude(&self, e: usize) -> Option<Item> {
        if !self.makes_magnitude() {
            return self.has_magnitude.then_some(Item::AcquiredMagnitude(e));
        }
        Some(if self.first_is_last() {
            Item::Magnitude(e)
        } else if self.real_imaginary {
            Item::ConvertedMagnitude(e)
        } else {
            Item::CoilCombinedMagnitude(e)
        })
    }

    /// Coil `c`'s echo `e` phase as the coil combination reads it: rescaled, or as given when it
    /// is in radians.
    pub fn coil_phase(&self, c: usize, e: usize) -> Item {
        if self.scaled { Item::ScaledCoilPhase(c, e) } else { Item::CoilPhase(c, e) }
    }

    /// Echo `e`'s phase and magnitude as the Tukey window writes them.
    pub fn windowed(&self, e: usize) -> (Item, Item) {
        if self.resampled { (Item::WindowedPhase(e), Item::WindowedMagnitude(e)) } else { (Item::Phase(e), Item::Magnitude(e)) }
    }

    /// Echo `e`'s phase and magnitude (if any) as the resampling reads them.
    pub fn to_resample(&self, e: usize) -> (Item, Option<Item>) {
        if self.windowed {
            let (p, m) = self.windowed(e);
            (p, Some(m))
        } else {
            (self.first_phase(e), self.first_magnitude(e))
        }
    }

    /// Echo `e`'s phase in radians on the working grid, as every later step reads it: the last
    /// phase step's, or the phase as given when no step changes it (a scan in radians, on its own
    /// grid, without the Tukey window).
    pub fn phase(&self, e: usize) -> Item {
        if self.makes_phase() || self.windowed || self.resampled { Item::Phase(e) } else { Item::AcquiredPhase(e) }
    }

    /// Echo `e`'s magnitude on the working grid, as every later step reads it: the last phase
    /// step's, or the magnitude as given when no step changes it; none for a scan without
    /// magnitude.
    pub fn magnitude(&self, e: usize) -> Option<Item> {
        if !self.has_magnitude {
            None
        } else if self.makes_magnitude() || self.windowed || self.resampled {
            Some(Item::Magnitude(e))
        } else {
            Some(Item::AcquiredMagnitude(e))
        }
    }
}

/// Whether phase scaling would leave the phase as it is: every value finite, and within
/// `[-π, π]` give or take QSM.rs's [`qsm_core::pipeline::PHASE_RADIANS_TOL`] (or of no range at
/// all), which is when `qsm_core::pipeline::scale_phases_to_pi` leaves every value exactly as it
/// is. Fed one volume at a time; it knows the answer is no as soon as one value says so.
#[derive(Debug, Clone, Copy)]
pub struct RadiansCheck {
    min: f64,
    max: f64,
    finite: bool,
}

impl Default for RadiansCheck {
    fn default() -> Self {
        RadiansCheck { min: f64::INFINITY, max: f64::NEG_INFINITY, finite: true }
    }
}

impl RadiansCheck {
    /// Take one more volume of the phase. `false` once the phase is known not to be in radians:
    /// the rest need not be read.
    pub fn add(&mut self, phase: &[f64]) -> bool {
        for &v in phase {
            if !v.is_finite() {
                self.finite = false;
                return false;
            }
            self.min = self.min.min(v);
            self.max = self.max.max(v);
        }
        // A range only grows: once it has one and leaves [-π, π], the phase is rescaled.
        !(self.has_range() && !self.within())
    }

    fn has_range(&self) -> bool {
        self.max - self.min >= 1e-10
    }

    fn within(&self) -> bool {
        let lim = std::f64::consts::PI + qsm_core::pipeline::PHASE_RADIANS_TOL;
        self.min >= -lim && self.max <= lim
    }

    /// Whether the phase taken so far is in radians: phase scaling would change none of it.
    pub fn in_radians(&self) -> bool {
        self.finite && (!self.has_range() || self.within())
    }
}

/// The `scale_phase` step's parameters for a scan's echoes. A run with nothing after phase
/// scaling keys it as the single step that also windowed and resampled did, for a run that did
/// neither; one with a step after it says it writes the echoes on the acquired grid for that step.
pub fn params(meta: &RunMetadata, chain: &Chain) -> serde_json::Value {
    if chain.first_is_last() {
        serde_json::json!({ "resampled_to_axial": false, "dims": [meta.dims.0, meta.dims.1, meta.dims.2] })
    } else {
        let d = acquired_grid(meta).dims;
        serde_json::json!({ "dims": [d.0, d.1, d.2], "writes": "acquired_grid" })
    }
}

/// A phase-scaling step's parameters with the scaling, left out at its default (the observed
/// range) so the keys of runs from before it existed still match.
pub fn with_scaling(mut params: serde_json::Value, config: &PipelineConfig) -> serde_json::Value {
    if config.field_mapping.phase_scaling != crate::enums::PhaseScaling::default() {
        params["phase_scaling"] = serde_json::json!(config.field_mapping.phase_scaling.as_str());
    }
    params
}

/// The `scale_phase` step's parameters for uncombined coils: every coil's echoes rescaled, on the
/// acquired grid, for the coil combination.
pub fn coil_scale_params(meta: &RunMetadata, coil_numbers: &[u32]) -> serde_json::Value {
    let d = acquired_grid(meta).dims;
    serde_json::json!({ "dims": [d.0, d.1, d.2], "coil_numbers": coil_numbers, "writes": "coils" })
}

/// The `complex_to_mag_phase` step's parameters: keyed as [`params`] keys phase scaling's, with
/// the input and its sign convention (which follows from the sidecar), and the precision the
/// magnitudes are kept in.
pub fn complex_params(meta: &RunMetadata, negate_phase: bool, chain: &Chain) -> serde_json::Value {
    let mut params = params(meta, chain);
    params["input"] = serde_json::json!("real_imaginary");
    params["negate_phase"] = serde_json::json!(negate_phase);
    params["magnitude"] = serde_json::json!(MAGNITUDE_KEPT);
    params
}

/// How the steps that compute the magnitude echoes (from coils or real and imaginary parts, the
/// Tukey window, the resampling) keep them: in double precision ([`Item::kept_in_double`]). In
/// their parameters, so echoes an older release kept in float32 are computed again rather than
/// read back rounded.
pub const MAGNITUDE_KEPT: &str = "double";

/// The `tukey_window` step's parameters: the taper ratio, the acquired grid it windows, and
/// whether it writes the echoes for the resampling or as the working echoes.
pub fn tukey_params(meta: &RunMetadata, config: &PipelineConfig, chain: &Chain) -> serde_json::Value {
    let d = acquired_grid(meta).dims;
    serde_json::json!({
        "tukey_window": config.pipeline.tukey_window,
        "dims": [d.0, d.1, d.2],
        "then_resampled": chain.resampled,
        "magnitude": MAGNITUDE_KEPT,
    })
}

/// The `resample_axial` step's parameters: the grid it resamples to, and whether it reads the
/// windowed echoes.
pub fn resample_params(meta: &RunMetadata, chain: &Chain) -> serde_json::Value {
    let d = acquired_grid(meta).dims;
    let mut p = serde_json::json!({
        "from_dims": [d.0, d.1, d.2],
        "dims": [meta.dims.0, meta.dims.1, meta.dims.2],
        "windowed": chain.windowed,
    });
    if chain.has_magnitude {
        p["magnitude"] = serde_json::json!(MAGNITUDE_KEPT);
    }
    p
}

/// The k-space Tukey window (`--tukey-window`, qsm-core `utils::tukey_window`) on one echo on
/// the acquired grid, in place: `phase` in radians. Nothing when the taper ratio is 0.
pub fn tukey_window(magnitude: &mut [f64], phase: &mut [f64], meta: &RunMetadata, config: &PipelineConfig) {
    let factor = config.pipeline.tukey_window;
    if factor > 0.0 {
        qsm_core::utils::tukey_window::tukey_window_mag_phase(magnitude, phase, acquired_grid(meta).dims, factor);
    }
}

/// The log line for a run that applies the Tukey window, if it does.
pub fn tukey_window_line(config: &PipelineConfig) -> Option<String> {
    (config.pipeline.tukey_window > 0.0).then(|| format!(
        "k-space Tukey window (taper ratio {}) applied to every echo's complex image", config.pipeline.tukey_window))
}

/// One echo on the working grid.
pub struct WorkingEcho {
    /// Phase in radians.
    pub phase: Vec<f64>,
    /// The magnitude that came with it: resampled with the phase when the run is resampled to an
    /// axial grid (uniform when none was given), otherwise as given.
    pub magnitude: Option<Vec<f64>>,
}

/// Bring one echo onto the working grid, in radians.
///
/// `phase` is the echo as stored (any range; rescaled to [−π, π]), or already in radians when
/// `in_radians` (phase scaling's output). When the run is resampled to an axial grid
/// ([`RunMetadata::source_geometry`]), magnitude and phase are resampled together through the
/// complex domain, because interpolating wrapped phase on its own turns every wrap into a band of
/// wrong values. Without a magnitude every voxel is weighted equally, so the phase still resamples
/// correctly.
pub fn working_echo(
    mut phase: Vec<f64>, magnitude: Option<Vec<f64>>, in_radians: bool, meta: &RunMetadata,
) -> WorkingEcho {
    if !in_radians {
        qsm_core::pipeline::scale_phase_to_pi(&mut phase);
    }
    let Some(((nx, ny, nz), src_affine)) = meta.source_geometry else {
        return WorkingEcho { phase, magnitude };
    };
    let magnitude = magnitude.unwrap_or_else(|| vec![1.0; phase.len()]);
    let out = qsm_core::geometry::resample_complex_to_axial(
        &magnitude, &phase, nx, ny, nz, &src_affine,
        &qsm_core::geometry::AxialResampleParams::default(),
    );
    WorkingEcho { phase: out.phase, magnitude: Some(out.magnitude) }
}

/// Whether real/imaginary input from this manufacturer has its phase negated on conversion.
///
/// GE's real/imaginary pair gives phase of the opposite sign to the Siemens/Philips convention
/// the pipeline assumes: on one subject scanned on all three, high-pass field maps from GE
/// anti-correlate with the other two, which correlate with each other. Matched as dcm2niix and
/// the DICOM tag spell it ("GE", "GE MEDICAL SYSTEMS", "General Electric").
pub fn negates_real_imaginary_phase(manufacturer: Option<&str>) -> bool {
    let Some(m) = manufacturer else { return false };
    let m = m.trim().to_uppercase();
    m == "GE" || m.starts_with("GE ") || m.contains("GENERAL ELECTRIC")
}

/// The grid the echoes were acquired on: the run's, or the one it was resampled from.
pub fn acquired_grid(meta: &RunMetadata) -> qsm_core::Grid {
    let (dims, voxel) = match meta.source_geometry {
        Some((d, a)) => (d, qsm_core::geometry::voxel_sizes_from_affine(&a)),
        None => (meta.dims, meta.voxel_size),
    };
    qsm_core::Grid::new(dims.0, dims.1, dims.2, voxel.0, voxel.1, voxel.2)
}

/// Real/imaginary echoes as magnitude and phase (radians) on the acquired grid, by
/// `qsm_core::complex::complex_to_mag_phase` (which also detects and undoes slice chopping, and
/// negates the phase when `negate_phase`), with what the log says about it.
pub fn real_imaginary(
    real: &[Vec<f64>], imaginary: &[Vec<f64>], meta: &RunMetadata, negate_phase: bool,
) -> (qsm_core::complex::MagPhaseEchoes, Vec<(log::Level, String)>) {
    let real_refs: Vec<&[f64]> = real.iter().map(|v| v.as_slice()).collect();
    let imag_refs: Vec<&[f64]> = imaginary.iter().map(|v| v.as_slice()).collect();
    let params = qsm_core::complex::ComplexToMagPhaseParams {
        chop: qsm_core::complex::ChopCorrection::Auto,
        negate_phase,
    };
    let out = qsm_core::complex::complex_to_mag_phase(&real_refs, &imag_refs, &acquired_grid(meta), &params);
    let mut log = Vec::new();
    if negate_phase {
        log.push((log::Level::Info, "Real/imaginary input: GE phase sign convention, phase negated".to_string()));
    }
    let c = &out.chopping;
    let axes: Vec<&str> = ["x", "y", "z"].into_iter().zip(c.corrected).filter(|(_, on)| *on).map(|(a, _)| a).collect();
    log.push((log::Level::Info, format!(
        "Real/imaginary input: neighbour phase coherence x {:+.3}, y {:+.3}, z {:+.3}; {}",
        c.coherence[0], c.coherence[1], c.coherence[2],
        if axes.is_empty() { "no slice chopping".to_string() } else { format!("slice chopping corrected along {}", axes.join(", ")) })));
    let ambiguous = c.ambiguous_axes();
    if !ambiguous.is_empty() {
        let names: Vec<&str> = ambiguous.iter().map(|&a| ["x", "y", "z"][a]).collect();
        log.push((log::Level::Warn, format!(
            "Real/imaginary input: slice-chopping detection is uncertain along {} (coherence near zero); \
             check the phase for a π jump between neighbouring slices", names.join(", "))));
    }
    (out, log)
}

/// What a real/imaginary conversion found, recorded beside the step's parameters.
pub fn slice_chopping_json(c: &qsm_core::complex::SliceChopping) -> serde_json::Value {
    serde_json::json!({
        "method": "complex_to_mag_phase",
        "detected": c.detected,
        "coherence": { "x": c.coherence[0], "y": c.coherence[1], "z": c.coherence[2] },
        "corrected": { "x": c.corrected[0], "y": c.corrected[1], "z": c.corrected[2] },
    })
}

/// The coil combination's parameters, keyed as [`params`] keys a scan's phase scaling.
pub fn coil_params(config: &PipelineConfig, meta: &RunMetadata, coil_numbers: &[u32], chain: &Chain) -> serde_json::Value {
    if config.field_mapping.coil_combination == crate::enums::CoilCombination::Ukb {
        let mut p = serde_json::json!({
            "coil_combination": "ukb",
            "n_coils": coil_numbers.len(),
            "n_echoes": meta.n_echoes,
            "coil_numbers": coil_numbers,
            "echo_times": meta.echo_times,
            "supplied_threshold": config.masking.supplied_threshold.as_str(),
            "magnitude": MAGNITUDE_KEPT,
        });
        if !chain.first_is_last() {
            p["writes"] = serde_json::json!("acquired_grid");
        }
        return p;
    }
    let mut p = serde_json::json!({
        "coil_combination": "mcpc3ds",
        "n_coils": coil_numbers.len(),
        "n_echoes": meta.n_echoes,
        "coil_numbers": coil_numbers,
        "hip_echoes": [1, 2],
        "sigma": config.field_mapping.coil_combination_sigma,
        "hip_unwrapping": format!("{}", config.field_mapping.unwrapping_algorithm),
        "echo_times": meta.echo_times,
        "resampled_to_axial": false,
        "magnitude": MAGNITUDE_KEPT,
    });
    if !chain.first_is_last() {
        if let Some(o) = p.as_object_mut() {
            o.remove("resampled_to_axial");
        }
        p["writes"] = serde_json::json!("acquired_grid");
    }
    // PRELUDE's settings reach the HIP unwrap (`hip_unwrap_method`), so they key the step; only
    // when PRELUDE runs, so other runs keep their keys.
    if let qsm_core::unwrap::UnwrapMethod::Prelude(pp) = hip_unwrap_method(config) {
        p["prelude"] = serde_json::json!({
            "labelling": pp.labelling.id(),
            "num_phase_partitions": pp.num_phase_partitions,
        });
    }
    p
}

/// How MCPC-3D-S unwraps the HIP when combining coils: with the run's unwrapper, and with
/// PRELUDE's configured settings when that is PRELUDE.
pub fn hip_unwrap_method(config: &PipelineConfig) -> qsm_core::unwrap::UnwrapMethod {
    match config.field_mapping.unwrapping_algorithm {
        crate::enums::UnwrappingAlgorithm::Romeo => qsm_core::unwrap::UnwrapMethod::Romeo,
        crate::enums::UnwrappingAlgorithm::Laplacian => qsm_core::unwrap::UnwrapMethod::Laplacian,
        crate::enums::UnwrappingAlgorithm::Prelude => {
            qsm_core::unwrap::UnwrapMethod::Prelude((&config.field_mapping.prelude).into())
        }
        crate::enums::UnwrappingAlgorithm::MediRegionGrowing => qsm_core::unwrap::UnwrapMethod::MediRegionGrowing,
    }
}

/// Uncombined coils' echoes combined by MCPC-3D-S on the acquired grid: `phases[coil][echo]` in
/// radians and `magnitudes` likewise. Each coil's phase offset is estimated from the difference of
/// the first two echoes, unwrapped with the run's unwrapper and its settings
/// ([`hip_unwrap_method`]).
pub fn combine_coils(
    phases: &[Vec<Vec<f64>>], magnitudes: &[Vec<Vec<f64>>], meta: &RunMetadata, config: &PipelineConfig,
) -> Result<qsm_core::fieldmap::CoilCombinationResult, EngineError> {
    let unwrap = hip_unwrap_method(config);
    Ok(qsm_core::fieldmap::mcpc3ds_combine(
        phases, magnitudes, &meta.echo_times, config.field_mapping.coil_combination_sigma, [0, 1], unwrap,
        &acquired_grid(meta),
    )?)
}

/// Uncombined coils' echoes combined by UK Biobank's coil combination on the acquired grid
/// (qsm-core `ukb_coil_combine`): the HIP unwrapped by PRELUDE in `mask`, the supplied brain mask.
pub fn combine_coils_ukb(
    phases: &[Vec<Vec<f64>>], magnitudes: &[Vec<Vec<f64>>], mask: &[u8], meta: &RunMetadata,
) -> Result<qsm_core::fieldmap::CoilCombinationResult, EngineError> {
    Ok(qsm_core::fieldmap::ukb_coil_combine(phases, magnitudes, &meta.echo_times, mask, &acquired_grid(meta))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(dims: (usize, usize, usize)) -> RunMetadata {
        let mut affine = [0.0; 16];
        for i in 0..4 { affine[5 * i] = 1.0; }
        RunMetadata {
            dims, voxel_size: (1.0, 1.0, 1.0), affine, n_echoes: 1, echo_times: vec![0.01],
            b0_direction: (0.0, 0.0, 1.0), field_strength: 3.0, has_magnitude: true,
            source_geometry: None, slice_geometry: None, orientation: None,
            phase_in_radians: false, echo_groups: Vec::new(),
        }
    }

    /// Phase scaling alone, on a scan given as magnitude and phase.
    const ALONE: Chain = Chain {
        real_imaginary: false, scaled: true, coils: false, has_magnitude: true, windowed: false, resampled: false,
    };

    #[test]
    fn scanner_units_are_rescaled_and_the_magnitude_passes_through() {
        let m = meta((3, 1, 1));
        let out = working_echo(vec![0.0, 2048.0, 4096.0], Some(vec![1.0, 2.0, 3.0]), false, &m);
        assert!((out.phase[0] + std::f64::consts::PI).abs() < 1e-12);
        assert!((out.phase[2] - std::f64::consts::PI).abs() < 1e-12);
        assert_eq!(out.magnitude, Some(vec![1.0, 2.0, 3.0]));

        let radians = vec![0.5, -0.5, 1.0];
        assert_eq!(working_echo(radians.clone(), None, true, &m).phase, radians, "already radians");
    }

    #[test]
    fn ge_real_imaginary_phase_is_negated() {
        for m in ["GE", "GE MEDICAL SYSTEMS", "General Electric Healthcare", " ge "] {
            assert!(negates_real_imaginary_phase(Some(m)), "{m}");
        }
        for m in ["Siemens", "Philips", "GEMINI", "SIEMENS HEALTHINEERS"] {
            assert!(!negates_real_imaginary_phase(Some(m)), "{m}");
        }
        assert!(!negates_real_imaginary_phase(None));
    }

    /// UK Biobank's coil combination keys its step by its name and the supplied mask's threshold,
    /// not by MCPC-3D-S's sigma or unwrapper; fixed 12-bit phase scaling keys the scaling step,
    /// and the defaults leave both keys as they were.
    #[test]
    fn ukb_coil_combination_and_fixed_scaling_key_their_steps() {
        use crate::enums::{CoilCombination, PhaseScaling};
        let m = meta((4, 4, 4));
        let mut cfg = PipelineConfig::default();
        let mcpc = coil_params(&cfg, &m, &[1, 2], &ALONE);
        assert_eq!(mcpc["coil_combination"], "mcpc3ds");
        assert_eq!(with_scaling(params(&m, &ALONE), &cfg), params(&m, &ALONE));
        cfg.field_mapping.coil_combination = CoilCombination::Ukb;
        cfg.field_mapping.phase_scaling = PhaseScaling::Fixed12Bit;
        let ukb = coil_params(&cfg, &m, &[1, 2], &ALONE);
        assert_eq!((ukb["coil_combination"].as_str(), ukb["supplied_threshold"].as_str()), (Some("ukb"), Some("above-0.5")));
        assert!(ukb.get("sigma").is_none() && ukb.get("hip_unwrapping").is_none(), "{ukb}");
        assert_eq!(with_scaling(params(&m, &ALONE), &cfg)["phase_scaling"], "fixed-12-bit");
    }

    /// UK Biobank's coil combination runs qsm-core's `ukb_coil_combine` in the mask given.
    #[test]
    fn ukb_coil_combination_runs_in_the_supplied_mask() {
        let mut m = meta((4, 4, 2));
        m.n_echoes = 2;
        m.echo_times = vec![0.005, 0.010];
        let n = 32;
        let phases: Vec<Vec<Vec<f64>>> = (0..2).map(|c| (1..=2).map(|e| vec![0.1 * (e + c) as f64; n]).collect()).collect();
        let mags: Vec<Vec<Vec<f64>>> = (0..2).map(|_| (0..2).map(|_| vec![1.0; n]).collect()).collect();
        let mask = vec![1u8; n];
        let got = combine_coils_ukb(&phases, &mags, &mask, &m).unwrap();
        let want = qsm_core::fieldmap::ukb_coil_combine(&phases, &mags, &m.echo_times, &mask, &acquired_grid(&m)).unwrap();
        assert_eq!(got.phases, want.phases);
        assert!(combine_coils_ukb(&phases, &mags, &vec![0u8; n], &m).is_err(), "an empty mask is refused");
    }

    /// PRELUDE's labelling and partitions reach MCPC-3D-S's HIP unwrap and key the step; other
    /// unwrappers' keys carry no PRELUDE settings.
    #[test]
    fn coil_combination_runs_prelude_with_the_configured_settings() {
        use crate::enums::{PreludeLabelling, UnwrappingAlgorithm};
        let (nx, ny, nz) = (12, 6, 4);
        let mut m = meta((nx, ny, nz));
        m.n_echoes = 2;
        m.echo_times = vec![0.005, 0.010];
        let n = nx * ny * nz;
        // Two coils, a field steep enough that the HIP wraps, and per-coil offsets.
        type Coils = Vec<Vec<Vec<f64>>>;
        let (phases, mags): (Coils, Coils) = (0..2)
            .map(|c| {
                let p = m.echo_times.iter().map(|&te| (0..n).map(|i| {
                    let t = 500.0 * ((i % nx) as f64 - 5.5) * te + 0.7 * c as f64;
                    t.sin().atan2(t.cos())
                }).collect()).collect();
                let a = (0..2).map(|_| (0..n).map(|i| 1.0 + ((i + c) % 3) as f64).collect()).collect();
                (p, a)
            })
            .unzip();
        let mut cfg = PipelineConfig::default();
        cfg.field_mapping.unwrapping_algorithm = UnwrappingAlgorithm::Prelude;
        assert_eq!(hip_unwrap_method(&cfg), qsm_core::unwrap::UnwrapMethod::Prelude(Default::default()));
        let default_run = combine_coils(&phases, &mags, &m, &cfg).unwrap();
        let default_key = coil_params(&cfg, &m, &[1, 2], &ALONE);
        assert_eq!(default_key["prelude"]["num_phase_partitions"], 8);

        cfg.field_mapping.prelude.num_phase_partitions = 1;
        cfg.field_mapping.prelude.labelling = PreludeLabelling::Volume;
        let want = qsm_core::unwrap::PreludeParams {
            num_phase_partitions: 1,
            labelling: qsm_core::unwrap::PreludeLabelling::Volume,
            ..Default::default()
        };
        assert_eq!(hip_unwrap_method(&cfg), qsm_core::unwrap::UnwrapMethod::Prelude(want));
        let set_run = combine_coils(&phases, &mags, &m, &cfg).unwrap();
        assert_ne!(set_run.phases, default_run.phases, "the settings did not reach the HIP unwrap");
        let key = coil_params(&cfg, &m, &[1, 2], &ALONE);
        assert_eq!(key["prelude"], serde_json::json!({"labelling": "volume", "num_phase_partitions": 1}));
        assert_ne!(key, default_key);

        cfg.field_mapping.unwrapping_algorithm = UnwrappingAlgorithm::Romeo;
        assert!(coil_params(&cfg, &m, &[1, 2], &ALONE).get("prelude").is_none());
    }

    /// The Tukey window windows the echo on the acquired grid as qsm-core does, and its step is
    /// keyed by the taper ratio; phase scaling is keyed as it was for a run with nothing after it,
    /// and otherwise says it writes the acquired grid.
    #[test]
    fn the_tukey_window_reaches_qsm_core_and_the_steps_are_keyed_by_what_follows() {
        let m = meta((6, 5, 4));
        let mut c = PipelineConfig::default();
        assert_eq!(params(&m, &ALONE), serde_json::json!({"resampled_to_axial": false, "dims": [6, 5, 4]}));
        assert_eq!(coil_params(&c, &m, &[1, 2], &ALONE)["resampled_to_axial"], false);
        let windowed = Chain { windowed: true, ..ALONE };
        assert_eq!(params(&m, &windowed), serde_json::json!({"dims": [6, 5, 4], "writes": "acquired_grid"}));
        assert!(coil_params(&c, &m, &[1, 2], &windowed).get("resampled_to_axial").is_none());
        let (mut mag, mut phase) = (vec![1.0; 120], (0..120).map(|i| (i % 7) as f64 * 0.3 - 1.0).collect::<Vec<f64>>());
        let (m0, p0) = (mag.clone(), phase.clone());
        tukey_window(&mut mag, &mut phase, &m, &c);
        assert_eq!((&mag, &phase), (&m0, &p0), "0 applies none");
        assert!(tukey_window_line(&c).is_none());

        c.pipeline.tukey_window = 0.4;
        assert_eq!(tukey_params(&m, &c, &windowed)["tukey_window"], 0.4);
        assert_ne!(tukey_params(&m, &c, &windowed), tukey_params(&m, &c, &Chain { resampled: true, ..windowed }));
        tukey_window(&mut mag, &mut phase, &m, &c);
        let (mut want_m, mut want_p) = (m0, p0);
        qsm_core::utils::tukey_window::tukey_window_mag_phase(&mut want_m, &mut want_p, (6, 5, 4), 0.4);
        assert_eq!((mag, phase), (want_m, want_p));
        assert!(tukey_window_line(&c).unwrap().contains("0.4"));
    }

    /// Where each step reads and writes an echo: the last step that runs writes the working
    /// echoes, the ones before it the acquired grid's, and the given magnitude is read where it
    /// is, by every step after them too: no step writes it.
    #[test]
    fn the_last_step_writes_the_working_echoes() {
        use Item::*;
        assert_eq!((ALONE.first_phase(2), ALONE.first_magnitude(2)), (Phase(2), Some(AcquiredMagnitude(2))));
        assert_eq!((ALONE.phase(2), ALONE.magnitude(2)), (Phase(2), Some(AcquiredMagnitude(2))));
        let both = Chain { windowed: true, resampled: true, ..ALONE };
        assert_eq!((both.first_phase(2), both.first_magnitude(2)), (ScaledPhase(2), Some(AcquiredMagnitude(2))));
        assert_eq!(both.windowed(2), (WindowedPhase(2), WindowedMagnitude(2)));
        assert_eq!(both.to_resample(2), (WindowedPhase(2), Some(WindowedMagnitude(2))));
        assert_eq!((both.phase(2), both.magnitude(2)), (Phase(2), Some(Magnitude(2))));
        let resampled = Chain { resampled: true, ..ALONE };
        assert_eq!(resampled.to_resample(2), (ScaledPhase(2), Some(AcquiredMagnitude(2))));
        let no_mag = Chain { has_magnitude: false, ..resampled };
        assert_eq!(no_mag.to_resample(2), (ScaledPhase(2), None));
        assert_eq!(no_mag.magnitude(2), None);
        let converted = Chain { real_imaginary: true, scaled: false, ..resampled };
        assert_eq!(converted.to_resample(2), (ConvertedPhase(2), Some(ConvertedMagnitude(2))));
        assert_eq!((Chain { resampled: false, ..converted }).first_magnitude(2), Some(Magnitude(2)));
        let windowed = Chain { windowed: true, ..ALONE };
        assert_eq!((windowed.first_magnitude(1), windowed.windowed(1)), (Some(AcquiredMagnitude(1)), (Phase(1), Magnitude(1))));
        // Phase in radians: nothing to do without a window or resampling, and the echoes as given
        // are the working ones.
        let radians = Chain { scaled: false, ..ALONE };
        assert_eq!((radians.phase(3), radians.magnitude(3)), (AcquiredPhase(3), Some(AcquiredMagnitude(3))));
        assert_eq!(Chain { windowed: true, ..radians }.first_phase(3), AcquiredPhase(3));
        // Uncombined coils: every coil's phase rescaled for the combination, which makes the echoes.
        let coils = Chain { coils: true, ..ALONE };
        assert_eq!((coils.coil_phase(2, 3), coils.first_phase(3), coils.first_magnitude(3)),
                   (ScaledCoilPhase(2, 3), Phase(3), Some(Magnitude(3))));
        assert_eq!(Chain { scaled: false, ..coils }.coil_phase(2, 3), CoilPhase(2, 3));
        assert_eq!(Chain { windowed: true, ..coils }.first_phase(3), CoilCombinedPhase(3));
        assert_eq!(Chain { windowed: true, ..coils }.first_magnitude(3), Some(CoilCombinedMagnitude(3)));
    }

    #[test]
    fn the_cache_key_names_real_imaginary_input() {
        let m = meta((2, 2, 2));
        assert!(params(&m, &ALONE).get("input").is_none());
        let p = complex_params(&m, true, &ALONE);
        assert_eq!(p["input"], "real_imaginary");
        assert_eq!(p["negate_phase"], true);
    }

    /// Phase is taken as radians exactly where phase scaling would leave it as it is.
    #[test]
    fn phase_is_in_radians_where_phase_scaling_changes_nothing() {
        let pi = std::f64::consts::PI;
        let cases: Vec<Vec<Vec<f64>>> = vec![
            vec![vec![-3.1, 0.0, 3.1], vec![-1.0, 2.0, 3.0]],
            vec![vec![-0.2, 0.1], vec![0.3, 0.25]],
            vec![vec![0.5, 0.5]],
            vec![vec![0.0, 2.0 * pi - 0.01], vec![1.0, 3.0]],
            vec![vec![-4096.0, 0.0, 4095.0]],
            vec![vec![-1.0, 0.0, 1.0], vec![-180.0, 180.0]],
            vec![vec![0.1, f64::NAN, 0.2]],
            vec![vec![7.0, 7.0]],
        ];
        for echoes in cases {
            let mut check = RadiansCheck::default();
            for e in &echoes {
                if !check.add(e) {
                    break;
                }
            }
            let mut scaled = echoes.clone();
            qsm_core::pipeline::scale_phases_to_pi(&mut scaled);
            let unchanged = scaled.iter().flatten().zip(echoes.iter().flatten()).all(|(a, b)| a.to_bits() == b.to_bits());
            assert_eq!(check.in_radians(), unchanged, "{echoes:?}");
        }
    }

    /// The steps that compute the magnitude echoes say they keep them in double precision, so
    /// echoes an older release rounded to float32 are not reused; phase scaling, which makes no
    /// magnitude, or a resampling without one, says nothing.
    #[test]
    fn the_steps_that_compute_magnitudes_are_keyed_by_their_precision() {
        let m = meta((2, 2, 2));
        let c = PipelineConfig::default();
        let windowed = Chain { windowed: true, resampled: true, ..ALONE };
        for p in [complex_params(&m, false, &ALONE), coil_params(&c, &m, &[1, 2], &ALONE),
                  tukey_params(&m, &c, &windowed), resample_params(&m, &windowed)] {
            assert_eq!(p["magnitude"], MAGNITUDE_KEPT, "{p}");
        }
        assert!(params(&m, &ALONE).get("magnitude").is_none());
        assert!(resample_params(&m, &Chain { has_magnitude: false, ..windowed }).get("magnitude").is_none());
        use Item::*;
        for item in [ConvertedMagnitude(1), CoilCombinedMagnitude(1), WindowedMagnitude(1), Magnitude(1), ScaledCoilPhase(1, 1)] {
            assert!(item.kept_in_double(), "{item:?}");
        }
        for item in [AcquiredMagnitude(1), Phase(1), ScaledPhase(1), CombinedEchoMagnitude(1), CombinedMagnitude, Chi] {
            assert!(!item.kept_in_double(), "{item:?}");
        }
    }
}
