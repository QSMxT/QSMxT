//! Background field removal: the total field → the local field, and the mask it is defined on.

use crate::config::PipelineConfig;
use crate::enums::BfAlgorithm;
use crate::error::EngineError;
use crate::observe::Observer;
use crate::scan::{scan_metadata, scan_metadata_in, RunMetadata};
use crate::stages::crop::crop_box_for;

mod step;

/// The background-removal step's parameters (the algorithm is recorded beside them): the method's
/// settings serialised whole, so that a setting added to its config is recorded (and keyed)
/// without anyone listing it here.
pub fn params(config: &PipelineConfig) -> serde_json::Value {
    fn all<T: serde::Serialize>(settings: &T) -> serde_json::Value {
        serde_json::to_value(settings).unwrap_or_default()
    }
    let bg = &config.bg_removal;
    match bg.algorithm {
        BfAlgorithm::Vsharp => all(&bg.vsharp),
        BfAlgorithm::Pdf => all(&bg.pdf),
        BfAlgorithm::Lbv => all(&bg.lbv),
        BfAlgorithm::Ismv => all(&bg.ismv),
        BfAlgorithm::Sharp => all(&bg.sharp),
        BfAlgorithm::Resharp => all(&bg.resharp),
        BfAlgorithm::Harperella => all(&bg.harperella),
        BfAlgorithm::Iharperella => all(&bg.iharperella),
        // BFRnet / iQFM (deep learning) have no network parameters; a tiled run is a different
        // result from a whole-volume one, so the tiling is in the key.
        BfAlgorithm::Bfrnet | BfAlgorithm::Iqfm => match config.dl_tile() {
            Some((core, halo)) => serde_json::json!({ "tile": [core, halo] }),
            None => serde_json::json!({}),
        },
    }
}

/// Whether the configured background removal takes every echo's magnitude: PDF, whose data
/// weight is the noise map qsm-core makes from them (MEDI toolbox `Fit_ppm_complex`, or
/// `Fit_ppm_complex_TE` for unevenly spaced echoes).
pub fn takes_echo_magnitudes(config: &PipelineConfig) -> bool {
    config.bg_removal.algorithm == BfAlgorithm::Pdf
}

/// A local field and the mask it is defined on.
pub struct LocalField {
    /// The local (tissue) field in ppm, zero outside `mask`.
    pub local_field_ppm: Vec<f64>,
    /// Where the local field is defined: the mask background removal eroded (by its kernel
    /// radius, for the SMV methods), or the brain mask for a method that keeps the edge.
    pub mask: Vec<u8>,
}

/// Remove the background field from the total field `field_ppm` (ppm) inside the brain `mask`,
/// with the configured algorithm (any but iQFM, which starts from phase: see [`iqfm`]).
/// `magnitudes` is every echo's magnitude, stacked with the echo slowest, for the method that
/// takes them ([`takes_echo_magnitudes`]), and `None` otherwise.
///
/// `reliability` is UK Biobank's phase-reliability maps over this `mask`
/// ([`ukb_phase_reliability`]), which the configured UK Biobank mask trimming needs
/// (`bg_removal.ukb_mask_trim`); `None` otherwise.
///
/// Runs in the reconstruction box ([`crop_box_for`]) and returns to the full grid: the local
/// field and the eroded mask are both undefined outside the box, so zero is the right fill for
/// each.
pub fn remove_background(
    field_ppm: &[f64], mask: &[u8], magnitudes: Option<&[f64]>,
    reliability: Option<&qsm_core::utils::UkbPhaseReliability>, meta: &RunMetadata,
    config: &PipelineConfig, observer: &mut dyn Observer,
) -> Result<LocalField, EngineError> {
    let (_, bg_config, _, _) = crate::bridge::to_pipeline_stages(config);
    let cb = crop_box_for(config, meta, mask, "Background removal");
    let magnitudes = magnitudes.map(|m| crate::stages::inversion::crop_stack(m, mask.len(), &cb));
    let reliability = reliability.map(|r| qsm_core::utils::UkbPhaseReliability {
        first_echo: qsm_core::crop::crop_volume(&r.first_echo, &cb),
        last_echo: qsm_core::crop::crop_volume(&r.last_echo, &cb),
    });
    let result = qsm_core::pipeline::run_bg_removal_trimmed(
        &qsm_core::crop::crop_volume(field_ppm, &cb),
        &qsm_core::crop::crop_volume(mask, &cb),
        &scan_metadata_in(meta, &cb), &bg_config, magnitudes.as_deref(), reliability.as_ref(),
        &mut |done, total| observer.progress(done, total),
    ).map_err(|e| EngineError::Config(format!("bg removal: {}", e)))?;
    Ok(LocalField {
        local_field_ppm: qsm_core::crop::uncrop_volume(&result.local_field_ppm, &cb, 0.0),
        mask: qsm_core::crop::uncrop_volume(&result.eroded_mask, &cb, 0u8),
    })
}

/// A `local` two-pass run's reliable pass: background removal's eroded rim around the holes
/// filled by LBV on the reliable `mask` and total field, inside the main pass's `support`
/// (qsm-core `pipeline::fill_eroded_rim`, which documents it). Returns the local field and the
/// mask the inversion runs on. LBV runs on the full grid, as the QSM QC emulation that set the
/// method ran `qsmxt bgremove lbv`.
pub fn fill_eroded_rim(
    field_ppm: &[f64], mask: &[u8], local: &[f64], local_mask: &[u8], support: &[u8], meta: &RunMetadata,
) -> Result<(Vec<f64>, Vec<u8>), EngineError> {
    qsm_core::pipeline::fill_eroded_rim(field_ppm, mask, local, local_mask, support, &scan_metadata(meta), |_, _| {})
        .map_err(|e| EngineError::Config(format!("two-pass rim fill: {e}")))
}

/// UK Biobank's phase-reliability maps (qsm-core `utils::phase_reliability`), for its mask
/// trimming (`bg_removal.ukb_mask_trim`): from the wrapped phase of the first and the last echo
/// (radians) over the untrimmed brain `mask`, on the full grid (the maps are a circular
/// convolution over the whole array, as UK Biobank computes them). `None` when the trim is off.
pub fn ukb_phase_reliability(
    phases: &[&[f64]], mask: &[u8], meta: &RunMetadata, config: &PipelineConfig,
) -> Result<Option<qsm_core::utils::UkbPhaseReliability>, EngineError> {
    if !config.bg_removal.ukb_mask_trim {
        return Ok(None);
    }
    qsm_core::utils::UkbPhaseReliability::compute(phases, mask, &scan_metadata(meta).grid())
        .map(Some)
        .map_err(|e| EngineError::Config(format!("bg removal: {e}")))
}

/// iQFM: the local field straight from every echo's wrapped phase (joint unwrapping and
/// background removal in one network), inside the brain `mask`. `magnitudes` may be empty
/// (uniform weights). iQFM keeps the brain edge, so the local field's mask is the brain mask.
pub fn iqfm(
    phases: &[&[f64]], magnitudes: &[&[f64]], mask: &[u8], meta: &RunMetadata,
    config: &PipelineConfig,
) -> Result<LocalField, EngineError> {
    log::info!("Background removal (iQFM, deep-learning joint unwrap+BFR)");
    let local_field_ppm = qsm_core::pipeline::run_iqfm(phases, magnitudes, mask, &scan_metadata(meta), config.dl_tile(), Default::default(), config.dl_isotropic())
        .map_err(|e| EngineError::Config(format!("iQFM: {}", e)))?;
    Ok(LocalField { local_field_ppm, mask: mask.to_vec() })
}
