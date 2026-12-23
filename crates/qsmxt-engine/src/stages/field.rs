//! Field mapping: every echo's wrapped phase → the total B0 field, in ppm and in Hz.

use crate::config::PipelineConfig;
use crate::error::EngineError;
use crate::record::{Choice, Decision, Topic};
use crate::scan::{scan_metadata, RunMetadata};

mod step;

/// Whether the echoes' phase offsets are removed before unwrapping: multi-echo, asked for, with
/// any unwrapper (Laplacian unwrapping takes out only their harmonic part: QSM.rs
/// `pipeline::field_mapping`, *Phase offsets and Laplacian unwrapping*), and not MEDI's complex
/// fit, which fits its own phase offset. The run, its graph and its methods text all ask this.
pub(crate) fn removes_phase_offsets(config: &PipelineConfig, n_echoes: usize) -> bool {
    n_echoes > 1 && !crate::bridge::per_echo(config, n_echoes) && config.field_mapping.phase_offset_removal
        && config.field_mapping.b0_estimation != crate::enums::B0Estimation::ComplexFit
}

/// Whether bipolar correction runs: switched on, with the phase offsets removed, on three or
/// more echoes (QSM.rs `pipeline::field_mapping`, step 2 of the offset-removal path).
pub(crate) fn corrects_bipolar(config: &PipelineConfig, n_echoes: usize) -> bool {
    config.field_mapping.bipolar_correction && n_echoes >= 3 && removes_phase_offsets(config, n_echoes)
}

/// What the field map did with `n_echoes` echoes ([`Topic::EchoCombination`],
/// [`Topic::BipolarCorrection`]), so the methods text says it only of the runs that did it.
/// Nothing for a complex fit, which fits the echoes itself.
pub(crate) fn echo_decisions(config: &PipelineConfig, n_echoes: usize) -> Vec<Decision> {
    if config.field_mapping.b0_estimation == crate::enums::B0Estimation::ComplexFit {
        return Vec::new();
    }
    let mut out = Vec::new();
    if n_echoes == 1 {
        out.push(Decision::new(Topic::EchoCombination, Choice::NotApplied,
            "The scan has one echo: no phase offsets were removed and no echoes were combined."));
    }
    if config.field_mapping.bipolar_correction && removes_phase_offsets(config, n_echoes) {
        out.push(if corrects_bipolar(config, n_echoes) {
            Decision::new(Topic::BipolarCorrection, Choice::Applied, "Bipolar correction was applied.")
        } else {
            Decision::new(Topic::BipolarCorrection, Choice::NotApplied,
                "Bipolar correction was not applied: it needs at least three echoes.")
        });
    }
    out
}

/// The algorithm the `unwrap` step is recorded and cached under: `phase_offset_removal` when the
/// offsets are removed first, the unwrapping algorithm otherwise.
pub fn algorithm(config: &PipelineConfig, meta: &RunMetadata) -> String {
    if removes_phase_offsets(config, meta.n_echoes) {
        "phase_offset_removal".into()
    } else {
        format!("{}", config.field_mapping.unwrapping_algorithm)
    }
}

/// The `unwrap` step's parameters.
pub fn params(config: &PipelineConfig, meta: &RunMetadata) -> serde_json::Value {
    let fm = &config.field_mapping;
    let laplacian = fm.unwrapping_algorithm == crate::enums::UnwrappingAlgorithm::Laplacian;
    let mut params = serde_json::json!({
        "n_echoes": meta.n_echoes,
        "phase_offset_removal": fm.phase_offset_removal,
        "bipolar_correction": fm.bipolar_correction,
        "romeo_individual": fm.romeo.individual,
        "romeo_correct_global": fm.romeo.correct_global,
        "echo_times": meta.echo_times,
        "field_strength": meta.field_strength,
        // The echo combination: changing it must not reuse a field map cached under another.
        "b0_estimation": format!("{}", fm.b0_estimation),
        "b0_weight_type": format!("{}", fm.b0_weight_type),
        "b0_weight_assumed_t2star_ms": fm.b0_weight_assumed_t2star_ms,
        "linear_fit_estimate_offset": fm.linear_fit.estimate_offset,
        "robust_fit": fm.robust_fit,
        "complex_fit": fm.complex_fit,
        // Per-echo masked Laplacian + echo combination (crate::fieldmap); bump on a change to
        // that path so field maps from the old one are recomputed.
        // 3: phase offsets removed first by default (QSM.rs#484).
        "laplacian_echo_combination": if laplacian { 3 } else { 0 },
        "laplacian_solver": format!("{}", fm.laplacian_solver),
        "laplacian_fft_pad": fm.laplacian_fft_pad,
        "laplacian_unmasked": fm.laplacian_unmasked,
        "laplacian_keep_outside": fm.laplacian_keep_outside,
        // qsm-core's field-valid mask (MCPC-3D-S's undefined offsets excluded, ROMEO.jl's NaN
        // semantics) and its multi-echo ROMEO fixes: field maps from before them are recomputed.
        "field_mask": 1,
    });
    // QSM.rs#521 fixed ROMEO's best-path weights and its region merging (with several seeds): a
    // field map made before it with either is recomputed. Others keep their keys.
    let romeo = &fm.romeo;
    if fm.unwrapping_algorithm == crate::enums::UnwrappingAlgorithm::Romeo
        && (romeo.bestpath || (romeo.merge_regions && romeo.max_seeds > 1)) {
        params["romeo_weights"] = serde_json::json!(2);
    }
    // PRELUDE and its settings, recorded only when it unwraps (the parameters of runs with
    // another unwrapper stay as they were); with phase offset removal the step is not named for it.
    if fm.unwrapping_algorithm == crate::enums::UnwrappingAlgorithm::Prelude {
        params["unwrapping_algorithm"] = serde_json::json!("prelude");
        params["prelude"] = serde_json::json!(fm.prelude);
    }
    // Likewise MEDI's region growing (it has no settings).
    if fm.unwrapping_algorithm == crate::enums::UnwrappingAlgorithm::MediRegionGrowing {
        params["unwrapping_algorithm"] = serde_json::json!("medi-region-growing");
    }
    // Each acquisition's phase offset removed from its own echoes (QSMxT#631); keyed only for a
    // scan of several, so other runs keep their keys.
    if meta.echo_groups.len() > 1 && removes_phase_offsets(config, meta.n_echoes) {
        params["echo_groups"] = serde_json::json!(meta.echo_groups);
    }
    // A per-echo QSM's fields: each echo's own, without the echo combination.
    if crate::bridge::per_echo(config, meta.n_echoes) {
        params["per_echo"] = serde_json::json!(true);
    }
    if fm.b0_estimation == crate::enums::B0Estimation::QsmartEchofit {
        params["qsmart_fit_threshold"] = match fm.qsmart_fit_threshold() {
            qsm_core::utils::QsmartFitThreshold::Percentile(p) => serde_json::json!({ "percentile": p }),
            qsm_core::utils::QsmartFitThreshold::Absolute(t) => serde_json::json!({ "absolute": t }),
        };
    }
    params
}

/// The total field of a run.
pub struct FieldMap {
    /// The B0 field offset in ppm, zero outside the mask (QSMART's echo fit: over the whole
    /// volume, as QSMART fits it): what the inversions read.
    pub b0_field_ppm: Vec<f64>,
    /// The same field in Hz, as BIDS publishes a `fieldmap` (it takes Hz, rad/s or T, not ppm).
    pub total_field_hz: Vec<f64>,
    /// The robust echo fit's per-echo report ([`crate::fieldmap::robust_fit_report_json`]), when
    /// the echoes were combined by a robust fit.
    pub robust_fit_report: Option<serde_json::Value>,
    /// QSMART's reliability map `R_0` (1 = reliable), when the echoes were combined by QSMART's
    /// echo fit, over the whole volume: QSMART reconstructs where it and the brain mask are 1.
    pub reliability: Option<Vec<u8>>,
    /// The blurred fit residual `R_0` was cut at, when the echoes were combined by QSMART's echo
    /// fit: the value the percentile resolved to, or the fixed threshold.
    pub qsmart_fit_threshold: Option<f64>,
    /// Where the field is defined: `mask` less the voxels where the phase offset could not be
    /// estimated (qsm-core's `FieldMappingResult::valid_mask`; `mask` itself on every path that
    /// does not remove phase offsets).
    pub field_mask: Vec<u8>,
    /// How many voxels of `mask` that left out.
    pub excluded: usize,
}

/// Which of MEDI's fits of the complex echoes the complex-fit field map runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ComplexFit {
    /// `Fit_ppm_complex`: evenly spaced echoes.
    Even,
    /// `Fit_ppm_complex_TE`: unevenly spaced echoes.
    Te,
    /// `Fit_ppm_complex_bipolar`: with bipolar correction.
    Bipolar,
}

impl ComplexFit {
    /// The MEDI toolbox function's name.
    pub(crate) fn name(self) -> &'static str {
        match self {
            ComplexFit::Even => "Fit_ppm_complex",
            ComplexFit::Te => "Fit_ppm_complex_TE",
            ComplexFit::Bipolar => "Fit_ppm_complex_bipolar",
        }
    }
}

/// The fit the complex-fit field map runs on `meta`'s echoes, or `None` when the field is not
/// mapped by the complex fit. Uneven echoes are told apart by QSM.rs's own test
/// (`echo_spacing_problem`, 0.02 ms), the one its `fit_ppm_complex_any_spacing` uses to choose
/// `Fit_ppm_complex_TE`.
pub(crate) fn complex_fit(config: &PipelineConfig, meta: &RunMetadata) -> Option<ComplexFit> {
    let fm = &config.field_mapping;
    if fm.b0_estimation != crate::enums::B0Estimation::ComplexFit {
        return None;
    }
    Some(if fm.bipolar_correction && meta.n_echoes >= 3 {
        ComplexFit::Bipolar
    } else if qsm_core::fieldmap::echo_spacing_problem(&meta.echo_times).is_some() {
        ComplexFit::Te
    } else {
        ComplexFit::Even
    })
}

/// Map the total field from every echo's wrapped phase (radians) on the run's working grid, inside
/// `mask` ([`crate::fieldmap::run_field_mapping`], with everything from `config`). `magnitudes`
/// holds one per echo, or none (every echo and voxel weighted equally).
pub fn map_field(
    phases: &[&[f64]], magnitudes: &[&[f64]], mask: &[u8], meta: &RunMetadata,
    config: &PipelineConfig,
) -> Result<FieldMap, EngineError> {
    let fm = &config.field_mapping;
    let unwrap_name = format!("{}", fm.unwrapping_algorithm);
    if let Some(fit) = complex_fit(config, meta) {
        let fit = if fit == ComplexFit::Te { "Fit_ppm_complex_TE, for unevenly spaced echoes" } else { fit.name() };
        log::info!("Field mapping: complex fit of {} echoes ({fit}), then {} unwrapping of the fitted phase",
            meta.n_echoes, unwrap_name);
    } else if removes_phase_offsets(config, meta.n_echoes) {
        log::info!("Field mapping: offset removal + {} unwrapping ({} echoes)", unwrap_name, meta.n_echoes);
    } else if meta.n_echoes > 1 {
        log::info!("Field mapping: {} unwrapping ({} echoes)", unwrap_name, meta.n_echoes);
    } else {
        log::info!("Phase unwrapping ({}, single echo)", unwrap_name);
    }
    let laplacian = fm.unwrapping_algorithm == crate::enums::UnwrappingAlgorithm::Laplacian;
    let region = if fm.laplacian_unmasked { " of the raw phase over the whole volume" } else { "" };
    if fm.b0_estimation == crate::enums::B0Estimation::QsmartEchofit {
        let threshold = match fm.qsmart_fit_threshold() {
            qsm_core::utils::QsmartFitThreshold::Percentile(p) => format!("the {p}th percentile of the blurred residual"),
            qsm_core::utils::QsmartFitThreshold::Absolute(t) => format!("a residual of {t}"),
        };
        let unwrapping = if laplacian {
            format!("Laplacian unwrapping per echo{region} ({} solver), then ", fm.laplacian_solver)
        } else {
            String::new()
        };
        log::info!("{unwrapping}QSMART's echo fit (reliability threshold: {threshold})");
    } else if laplacian && meta.n_echoes > 1 && fm.b0_estimation != crate::enums::B0Estimation::ComplexFit {
        log::info!("Laplacian unwrapping per echo{region} ({} solver), then {} ({} weighting)",
            fm.laplacian_solver, fm.b0_estimation, fm.b0_weight_type);
    }

    if let Some(warning) = bipolar_signature_warning(phases, magnitudes, mask, meta, config) {
        log::warn!("{warning}");
    }
    let (mut fm_config, _, _, _) = crate::bridge::to_pipeline_stages(config);
    fm_config.echo_groups = meta.echo_groups.clone();
    let mags = if magnitudes.is_empty() { None } else { Some(magnitudes) };
    let field = crate::fieldmap::run_field_mapping(phases, mags, mask, &scan_metadata(meta), &fm_config)
        .map_err(|e| EngineError::Config(format!("field mapping: {}", e)))?;

    // QSM.rs's γ̄, so the published Hz map is exactly the ppm one the inversions read.
    let total_field_hz = qsm_core::pipeline::ppm_to_hz(&field.b0_field_ppm, meta.field_strength);
    let robust_fit_report = field.robust_fit.as_ref().map(|report| {
        crate::fieldmap::log_robust_fit_report(report);
        crate::fieldmap::robust_fit_report_json(report)
    });
    if let Some(t) = field.qsmart_fit_threshold {
        crate::fieldmap::log_qsmart_fit_threshold(t);
    }
    let excluded = crate::fieldmap::log_field_mask(mask, &field.valid_mask);
    Ok(FieldMap {
        b0_field_ppm: field.b0_field_ppm, total_field_hz, robust_fit_report, reliability: field.reliability,
        qsmart_fit_threshold: field.qsmart_fit_threshold, field_mask: field.valid_mask, excluded,
    })
}

/// What a run says when bipolar correction is off and the echoes show a bipolar readout's odd/even
/// phase pattern (QSM.rs's `bipolar_signature`, needing three evenly spaced echoes and their
/// magnitudes): QSMxT's `qsmxt.bipolar-signature` suggestion, made once the data is read, which a
/// run cannot do at plan time. `None` when the correction is on, or the echoes show no signature.
pub fn bipolar_signature_warning(
    phases: &[&[f64]], magnitudes: &[&[f64]], mask: &[u8], meta: &RunMetadata, config: &PipelineConfig,
) -> Option<String> {
    if config.field_mapping.bipolar_correction || config.qsm.per_echo || phases.len() < 3 || magnitudes.len() < 3 {
        return None;
    }
    let (nx, ny, nz) = meta.dims;
    let (vx, vy, vz) = meta.voxel_size;
    let grid = qsm_core::Grid::new(nx, ny, nz, vx, vy, vz);
    let s = qsm_core::fieldmap::bipolar_signature(phases, magnitudes, &meta.echo_times, mask, &grid)?;
    s.looks_bipolar().then(|| format!(
        "The echoes' phase alternates between odd and even echoes ({:.2} rad/cm), as a bipolar \
         (alternating-polarity) readout makes it, and bipolar correction is off. If this scan's readout is \
         bipolar, rerun with --bipolar-correction (or add \"ReadoutPolarity\": \"bipolar\" to its sidecars): \
         without it the field map takes the readout's phase errors for field",
        s.max_gradient()))
}

/// One echo's field in ppm for a per-echo QSM (`qsm.per_echo`), from its wrapped phase (radians)
/// and its magnitude, when there is one, inside `mask`: the echo unwrapped and divided by its own
/// echo time, as one echo of a single-echo scan is (qsm-core `per_echo::run_field_mapping_per_echo`).
/// `meta` is the echo's alone. The echo combination, phase-offset removal and bipolar correction
/// do not apply.
pub fn map_echo_field(
    phase: &[f64], magnitude: Option<&[f64]>, mask: &[u8], meta: &RunMetadata, config: &PipelineConfig,
) -> Result<Vec<f64>, EngineError> {
    log::info!("Phase unwrapping ({}), echo at {:.2} ms", config.field_mapping.unwrapping_algorithm, meta.echo_times[0] * 1e3);
    let (fm_config, _, _, _) = crate::bridge::to_pipeline_stages(config);
    let magnitudes = magnitude.map(|m| [m]);
    let mut fields = qsm_core::pipeline::per_echo::run_field_mapping_per_echo(
        &[phase], magnitudes.as_ref().map(|m| m.as_slice()), mask, &scan_metadata(meta), &fm_config, &mut |_, _| {},
    ).map_err(|e| EngineError::Config(format!("field mapping: {e}")))?;
    Ok(fields.remove(0).b0_field_ppm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::UnwrappingAlgorithm;

    fn meta(n_echoes: usize) -> RunMetadata {
        let mut m = crate::stages::magnitude::tests::meta_4x4x4();
        m.n_echoes = n_echoes;
        m.echo_times = (1..=n_echoes).map(|e| 0.005 * e as f64).collect();
        m
    }

    /// The complex fit is `Fit_ppm_complex_TE` on unevenly spaced echoes by QSM.rs's test
    /// (0.02 ms), `Fit_ppm_complex` on even ones, and the bipolar fit with bipolar correction;
    /// other field maps run none.
    #[test]
    fn the_complex_fit_is_chosen_by_the_echo_spacing() {
        let mut c = PipelineConfig::default();
        assert_eq!(complex_fit(&c, &meta(3)), None);
        c.field_mapping.b0_estimation = crate::enums::B0Estimation::ComplexFit;
        let at = |tes: &[f64]| RunMetadata { n_echoes: tes.len(), echo_times: tes.to_vec(), ..meta(tes.len()) };
        assert_eq!(complex_fit(&c, &meta(3)), Some(ComplexFit::Even));
        assert_eq!(complex_fit(&c, &at(&[0.005, 0.010, 0.01501])), Some(ComplexFit::Even));
        assert_eq!(complex_fit(&c, &at(&[0.005, 0.010, 0.016])), Some(ComplexFit::Te));
        assert_eq!(complex_fit(&c, &at(&[0.005])), Some(ComplexFit::Even));
        c.field_mapping.bipolar_correction = true;
        assert_eq!(complex_fit(&c, &meta(3)), Some(ComplexFit::Bipolar));
    }

    /// A run with bipolar correction off warns when the echoes show a bipolar readout, and not
    /// when they do not or the correction is on.
    #[test]
    fn a_bipolar_signature_is_warned_of_when_correction_is_off() {
        let mut m = meta(3);
        m.dims = (12, 12, 12);
        let n = 12 * 12 * 12;
        let echoes = |ramp: f64| -> Vec<Vec<f64>> {
            (0..3).map(|e| (0..n).map(|i| {
                let x = (i % 12) as f64;
                let alt = if e % 2 == 0 { 0.5 } else { -0.5 };
                (0.3 + 40.0 * m.echo_times[e] + alt * ramp * x + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
                    - std::f64::consts::PI
            }).collect()).collect()
        };
        let mag = vec![1.0; n];
        let mags = [mag.as_slice(); 3];
        let mask = vec![1u8; n];
        let warn = |p: &[Vec<f64>], c: &PipelineConfig| {
            bipolar_signature_warning(&p.iter().map(Vec::as_slice).collect::<Vec<_>>(), &mags, &mask, &m, c)
        };
        let mut config = PipelineConfig::default();
        let bipolar = echoes(0.1); // 1 rad/cm odd–even
        assert!(warn(&bipolar, &config).is_some_and(|w| w.contains("--bipolar-correction")));
        assert!(warn(&echoes(0.0), &config).is_none());
        config.field_mapping.bipolar_correction = true;
        assert!(warn(&bipolar, &config).is_none());
    }

    #[test]
    fn the_unwrap_step_is_named_for_offset_removal_only_when_it_happens() {
        let mut config = PipelineConfig::default();
        config.field_mapping.phase_offset_removal = true;
        config.field_mapping.unwrapping_algorithm = UnwrappingAlgorithm::Romeo;
        assert_eq!(algorithm(&config, &meta(3)), "phase_offset_removal");
        assert_eq!(algorithm(&config, &meta(1)), "romeo", "a single echo has no offsets to remove");
        config.field_mapping.unwrapping_algorithm = UnwrappingAlgorithm::Laplacian;
        assert_eq!(algorithm(&config, &meta(3)), "phase_offset_removal", "before Laplacian unwrapping too");
        assert_eq!(params(&config, &meta(3))["laplacian_echo_combination"], 3);
        config.field_mapping.phase_offset_removal = false;
        assert_eq!(algorithm(&config, &meta(3)), "laplacian");
    }

    /// MEDI's region growing is named for the unwrap step as ROMEO is, and recorded in the step's
    /// parameters, so a field map from another unwrapper is not reused for it.
    #[test]
    fn medi_region_growing_is_recorded_in_the_unwrap_step() {
        let mut config = PipelineConfig::default();
        assert!(params(&config, &meta(3)).get("unwrapping_algorithm").is_none());
        config.field_mapping.unwrapping_algorithm = UnwrappingAlgorithm::MediRegionGrowing;
        assert_eq!(algorithm(&config, &meta(3)), "phase_offset_removal");
        assert_eq!(algorithm(&config, &meta(1)), "medi-region-growing");
        assert_eq!(params(&config, &meta(3))["unwrapping_algorithm"], "medi-region-growing");
    }

    /// PRELUDE is named for the unwrap step as ROMEO is, and it and its settings are recorded in
    /// the step's parameters; the parameters of the other unwrappers carry no PRELUDE settings.
    #[test]
    fn prelude_is_recorded_in_the_unwrap_step() {
        let mut config = PipelineConfig::default();
        assert!(params(&config, &meta(3)).get("prelude").is_none());
        config.field_mapping.unwrapping_algorithm = UnwrappingAlgorithm::Prelude;
        assert_eq!(algorithm(&config, &meta(3)), "phase_offset_removal");
        assert_eq!(algorithm(&config, &meta(1)), "prelude");
        config.field_mapping.prelude.num_phase_partitions = 6;
        config.field_mapping.prelude.labelling = crate::enums::PreludeLabelling::Slices;
        let p = params(&config, &meta(3));
        assert_eq!(p["unwrapping_algorithm"], "prelude");
        assert_eq!(p["prelude"], serde_json::json!({ "num_phase_partitions": 6, "labelling": "slices" }));
        assert_eq!(p["laplacian_echo_combination"], 0);
    }

    /// The unmasked Laplacian unwrapping is recorded in the unwrap step's parameters, so a field
    /// map from the masked phase is not reused for it.
    #[test]
    fn the_unmasked_unwrapping_is_in_the_unwrap_parameters() {
        let mut config = PipelineConfig::default();
        config.field_mapping.unwrapping_algorithm = UnwrappingAlgorithm::Laplacian;
        let masked = params(&config, &meta(3));
        assert_eq!(masked["laplacian_unmasked"], false);
        config.field_mapping.laplacian_unmasked = true;
        let unmasked = params(&config, &meta(3));
        assert_eq!(unmasked["laplacian_unmasked"], true);
        let key = |p: &serde_json::Value, c: &PipelineConfig| {
            crate::cache::step_cache_key(crate::plan::Stage::FieldMap, Some("laplacian"), p, c)
        };
        let mut masked_config = config.clone();
        masked_config.field_mapping.laplacian_unmasked = false;
        assert_ne!(key(&unmasked, &config), key(&masked, &masked_config));
        assert!(masked.get("linear_fit_reliability_threshold").is_none());
    }

    #[test]
    fn the_published_field_is_the_ppm_field_in_hz() {
        let m = meta(1);
        let n = 64;
        let phase = vec![0.3f64; n];
        let mag = vec![1.0f64; n];
        let mask = vec![1u8; n];
        let config = PipelineConfig::default();
        let f = map_field(&[&phase], &[&mag], &mask, &m, &config).unwrap();
        let k = qsm_core::constants::GAMMA_BAR_HZ_PER_T * m.field_strength * 1e-6;
        assert!(f.b0_field_ppm.iter().zip(&f.total_field_hz).all(|(p, h)| *h == p * k));
        assert!(f.robust_fit_report.is_none());
        assert!(f.qsmart_fit_threshold.is_none());

        let err = map_field(&[&phase], &[&mag], &mask[..10], &m, &config).err().unwrap();
        assert!(format!("{err}").starts_with("field mapping:"), "{err}");
    }

    /// A scan of several acquisitions keys its field map by them, where the phase offsets are
    /// removed; one of one acquisition keeps its key.
    #[test]
    fn several_acquisitions_are_in_the_field_maps_key() {
        let c = PipelineConfig::default();
        let one = params(&c, &meta(4));
        assert!(one.get("echo_groups").is_none());
        let two = RunMetadata { echo_groups: vec![vec![0, 2], vec![1, 3]], ..meta(4) };
        assert_eq!(params(&c, &two)["echo_groups"], serde_json::json!([[0, 2], [1, 3]]));
        let mut off = c.clone();
        off.field_mapping.phase_offset_removal = false;
        assert_eq!(params(&off, &two), params(&off, &meta(4)), "nothing is done with them");
    }

    /// The field maps QSM.rs#521 changed (ROMEO's best-path weights; region merging with several
    /// seeds) are keyed apart from those made before it; the others keep their parameters.
    #[test]
    fn romeos_best_path_and_merging_are_keyed_apart_from_before_qsm_rs_521() {
        let m = meta(3);
        let mut c = PipelineConfig::default();
        c.field_mapping.unwrapping_algorithm = UnwrappingAlgorithm::Romeo;
        assert!(params(&c, &m).get("romeo_weights").is_none(), "the defaults keep their key");
        c.field_mapping.romeo.merge_regions = true;
        assert!(params(&c, &m).get("romeo_weights").is_none(), "merging one seed's region changed nothing");
        c.field_mapping.romeo.max_seeds = 3;
        assert_eq!(params(&c, &m)["romeo_weights"], 2);
        c.field_mapping.romeo.merge_regions = false;
        c.field_mapping.romeo.bestpath = true;
        assert_eq!(params(&c, &m)["romeo_weights"], 2);
        c.field_mapping.unwrapping_algorithm = UnwrappingAlgorithm::Laplacian;
        assert!(params(&c, &m).get("romeo_weights").is_none(), "ROMEO does not unwrap");
    }
}
