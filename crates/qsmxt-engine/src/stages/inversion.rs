//! Dipole inversion: the local field → the raw (unreferenced) susceptibility map, by whichever
//! route the algorithm takes — a local-field inversion, TGV, iQSM/iQSM+ from phase — and the
//! combination of a two-pass run's two maps.

use crate::config::{PipelineConfig, TgvConfig};
use crate::enums::QsmAlgorithm;
use crate::error::EngineError;
use crate::observe::Observer;
use crate::scan::{scan_metadata, scan_metadata_in, RunMetadata};
use crate::stages::crop::crop_box_for;

mod step;

/// The inversion step's parameters: the algorithm's user-facing parameters (the algorithm is
/// recorded beside them).
///
/// A parameter missing here is a parameter whose change does not invalidate a cached
/// reconstruction, so the run silently reuses a map computed with the old value.
pub fn params(config: &PipelineConfig) -> serde_json::Value {
    let mut key = method_params(config);
    // HEIDI after the inversion, when it runs in this step (a two-pass run fills the combined
    // map instead: [`heidi_params`]).
    if config.inversion.heidi.enabled {
        key["heidi"] = all(&config.inversion.heidi);
    }
    key
}

/// The inversion method's own settings, serialised whole, so that a setting added to its config
/// is recorded (and keyed) without anyone listing it here.
fn method_params(config: &PipelineConfig) -> serde_json::Value {
    let inv = &config.inversion;
    match inv.algorithm {
        QsmAlgorithm::Rts => all(&inv.rts),
        QsmAlgorithm::Tv => all(&inv.tv),
        QsmAlgorithm::Tkd => all(&inv.tkd),
        QsmAlgorithm::Tsvd => all(&inv.tsvd),
        QsmAlgorithm::Ilsqr => all(&inv.ilsqr),
        QsmAlgorithm::Star => all(&inv.star),
        QsmAlgorithm::Tikhonov => all(&inv.tikhonov),
        QsmAlgorithm::Nltv => all(&inv.nltv),
        QsmAlgorithm::Medi => all(&inv.medi),
        // The offset term left out when off, so the keys of TFI runs from before it existed match.
        QsmAlgorithm::Tfi => {
            let mut key = all(&inv.tfi);
            if matches!(inv.tfi.offset_order, None | Some(0)) {
                if let Some(o) = key.as_object_mut() { o.remove("offset_order"); }
            }
            key
        }
        QsmAlgorithm::Ndi => all(&inv.ndi),
        QsmAlgorithm::Fansi | QsmAlgorithm::FansiTgv => {
            let mut key = all(&inv.fansi);
            key["is_tgv"] = serde_json::json!(inv.algorithm == QsmAlgorithm::FansiTgv);
            key
        }
        QsmAlgorithm::L1qsm => all(&inv.l1qsm),
        QsmAlgorithm::Whqsm => {
            let mut key = all(&inv.whqsm);
            // QSM.rs#522 scaled the data term by mu2: a map made before it at another mu2 is
            // recomputed. At mu2 = 1 the map is the same, and so is the key.
            if inv.whqsm.mu2 != 1.0 {
                key["mu2_scales_the_data_term"] = serde_json::json!(true);
            }
            key
        }
        QsmAlgorithm::Hdqsm => all(&inv.hdqsm),
        QsmAlgorithm::AmpPe => all(&inv.amp_pe),
        QsmAlgorithm::Lsqr => serde_json::json!({ "lsqr": all(&inv.lsqr) }),
        a => network_params(config, a.tileable(), a.takes_dl_isotropic(), a.takes_dl_b0_aligned()),
    }
}

/// A network's parameters: it has none of its own, but a tiled run, or one on another grid, is a
/// different result, so the tiling (when on, for a `tileable` network) and, for a network that
/// takes them, `inversion.dl_isotropic` and `inversion.dl_b0_aligned` are recorded and keyed.
/// Empty for the methods that take none.
pub(crate) fn network_params(config: &PipelineConfig, tileable: bool, takes_dl_isotropic: bool, takes_dl_b0_aligned: bool) -> serde_json::Value {
    let mut key = serde_json::json!({});
    if let (true, Some((core, halo))) = (tileable, config.dl_tile()) {
        key["tile"] = serde_json::json!([core, halo]);
    }
    if takes_dl_isotropic {
        key["isotropic"] = serde_json::json!(config.inversion.dl_isotropic);
    }
    if takes_dl_b0_aligned {
        key["b0_aligned"] = serde_json::json!(config.inversion.dl_b0_aligned);
    }
    key
}

/// A method's settings, serialised whole.
fn all<T: serde::Serialize>(settings: &T) -> serde_json::Value {
    serde_json::to_value(settings).unwrap_or_default()
}

/// Which magnitude an inversion takes, by what qsm-core's dispatcher asks of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MagnitudeInput {
    /// The combined magnitude, when the run has one: the data weight of the methods that weight
    /// by the magnitude.
    Combined,
    /// The root sum of squares of the echo magnitudes, with no inhomogeneity correction: LSQR (and
    /// HEIDI after it), whose package weights by the magnitude it is given as it is; QSM-CI's
    /// verified reference gives it the RSS (audit 2026-11-10).
    Rss,
    /// Every echo's magnitude, stacked with the echo slowest: MEDI and TFI, which make their
    /// edge mask and noise map (MEDI toolbox `Fit_ppm_complex`, or `Fit_ppm_complex_TE` for
    /// unevenly spaced echoes) from the echoes, and HD-QSM,
    /// which weights by their echo-time-weighted combination (the paper's Eq. 2).
    Echoes,
}

/// The magnitude the configured inversion takes ([`MagnitudeInput`]), or `None` for one that
/// takes none.
pub fn magnitude_input(config: &PipelineConfig) -> Option<MagnitudeInput> {
    use QsmAlgorithm as A;
    match config.inversion.algorithm {
        A::Medi | A::Tfi | A::Hdqsm => Some(MagnitudeInput::Echoes),
        A::Lsqr => Some(MagnitudeInput::Rss),
        A::Nltv | A::Ndi | A::Fansi | A::FansiTgv | A::L1qsm | A::AmpPe => {
            Some(MagnitudeInput::Combined)
        }
        // WH-QSM weights by the magnitude only with a magnitude weight (WH_nlTV's default is flat).
        A::Whqsm => crate::bridge::to_pipeline_stages(config).2.whqsm.weight.needs_magnitude()
            .then_some(MagnitudeInput::Combined),
        _ => None,
    }
}

/// `volume` cropped to `cb`, or, for a stack of several volumes of `n` voxels each (the echoes,
/// echo slowest), each volume cropped and the results stacked again.
pub(crate) fn crop_stack(volume: &[f64], n: usize, cb: &qsm_core::crop::CropBox) -> Vec<f64> {
    if n == 0 || volume.len() == n {
        return qsm_core::crop::crop_volume(volume, cb);
    }
    volume.chunks(n).flat_map(|v| qsm_core::crop::crop_volume(v, cb)).collect()
}

/// Invert the local field `local_field` (ppm) inside `mask` (the mask background removal left, or
/// the brain mask for an inversion that removes the background itself, which then takes the total
/// field) with the configured algorithm. `magnitude` is what [`magnitude_input`] says the
/// algorithm takes: the combined magnitude, or every echo's, stacked with the echo slowest.
/// Returns the raw susceptibility map in ppm.
///
/// Runs in the reconstruction box ([`crop_box_for`]); the dipole kernel has infinite support, so
/// this is the stage most exposed to the periodic boundary moving inward, and the margin is there
/// to keep it off the object.
pub fn invert(
    local_field: &[f64], mask: &[u8], magnitude: Option<&[f64]>, meta: &RunMetadata,
    config: &PipelineConfig, observer: &mut dyn Observer,
) -> Result<Vec<f64>, EngineError> {
    let (_, _, inv_config, _) = crate::bridge::to_pipeline_stages(config);
    let cb = crop_box_for(config, meta, mask, "Dipole inversion");
    let magnitude = magnitude.map(|m| crop_stack(m, mask.len(), &cb));
    let chi = qsm_core::pipeline::run_dipole_inversion(
        &qsm_core::crop::crop_volume(local_field, &cb),
        &qsm_core::crop::crop_volume(mask, &cb),
        &scan_metadata_in(meta, &cb), &inv_config, magnitude.as_deref(),
        &mut |done, total| observer.progress(done, total),
    ).map_err(|e| EngineError::Config(format!("inversion: {}", e)))?;
    Ok(qsm_core::crop::uncrop_volume(&chi, &cb, 0.0))
}

/// HEIDI's settings, and the inversion its seed came from, for a two-pass run's combination
/// step, which fills the combined map ([`heidi_cone_fill`]); `None` when HEIDI is off.
pub fn heidi_params(config: &PipelineConfig) -> Option<serde_json::Value> {
    let inv = &config.inversion;
    inv.heidi.enabled.then(|| serde_json::json!({ "seed": inv.algorithm.to_string(), "heidi": all(&inv.heidi) }))
}

/// The config an inversion step runs with: a two-pass run inverts each pass without HEIDI and
/// fills the combined map once ([`heidi_cone_fill`]).
pub fn pass_config(config: &PipelineConfig, two_pass: bool) -> std::borrow::Cow<'_, PipelineConfig> {
    if two_pass && config.inversion.heidi.enabled {
        let mut c = config.clone();
        c.inversion.heidi.enabled = false;
        std::borrow::Cow::Owned(c)
    } else {
        std::borrow::Cow::Borrowed(config)
    }
}

/// HEIDI's cone fill on `chi` (ppm), the combined map of a two-pass run, with the main pass's
/// local field and mask ([`qsm_core::pipeline::run_heidi_cone_fill`]). Runs in the
/// reconstruction box, as the inversion does.
pub fn heidi_cone_fill(
    chi: &[f64], local_field: &[f64], mask: &[u8], meta: &RunMetadata, config: &PipelineConfig,
    observer: &mut dyn Observer,
) -> Result<Vec<f64>, EngineError> {
    let (_, _, inv_config, _) = crate::bridge::to_pipeline_stages(config);
    let cb = crop_box_for(config, meta, mask, "HEIDI");
    let filled = qsm_core::pipeline::run_heidi_cone_fill(
        &qsm_core::crop::crop_volume(chi, &cb),
        &qsm_core::crop::crop_volume(local_field, &cb),
        &qsm_core::crop::crop_volume(mask, &cb),
        &scan_metadata_in(meta, &cb), &inv_config,
        &mut |done, total| observer.progress(done, total),
    ).map_err(|e| EngineError::Config(format!("HEIDI: {}", e)))?;
    Ok(qsm_core::crop::uncrop_volume(&filled, &cb, 0.0))
}

/// What TGV reconstructs from: the combined field map of a multi-echo run, or the first echo's
/// wrapped phase of a single-echo one (which TGV unwraps itself and converts to ppm with TE1 and
/// B0). Either way its weights act at the echo time `te` gives ([`tgv_te`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TgvSource {
    /// The total field in ppm.
    FieldPpm,
    /// Echo 1's wrapped phase in radians.
    WrappedPhase,
}

/// What TGV reconstructs from for this run.
pub fn tgv_source(meta: &RunMetadata) -> TgvSource {
    if meta.n_echoes > 1 { TgvSource::FieldPpm } else { TgvSource::WrappedPhase }
}

/// The TGV step's parameters. α are in the reference's units, radians at the echo time `te` gives
/// ([`tgv_te`]) and the field strength.
pub fn tgv_params(config: &PipelineConfig, meta: &RunMetadata) -> serde_json::Value {
    let tgv = &config.inversion.tgv;
    let wrapped = tgv_source(meta) == TgvSource::WrappedPhase;
    serde_json::json!({
        "iterations": tgv.iterations,
        "alphas_rad": [tgv.alpha1, tgv.alpha0],
        "erosions": tgv.erosions,
        "step_size": tgv.step_size,
        "input": if wrapped { "wrapped_phase" } else { "field_ppm" },
        "te": tgv.te,
        "te_ms": tgv_te(config, meta).unwrap_or(f64::NAN) * 1000.0,
        "field_strength": meta.field_strength,
    })
}

/// The echo time TGV's weights act at, in seconds: the time `te` gives (5 ms by default), or the
/// one it picks from the scan's echo times; for a single echo, from that echo's (QSM.rs
/// `TgvInput::alpha_te`). A field is converted to phase at it; a single echo's weights are scaled
/// by its TE over it.
pub fn tgv_te(config: &PipelineConfig, meta: &RunMetadata) -> Result<f64, String> {
    let echo_times = match tgv_source(meta) {
        TgvSource::FieldPpm => &meta.echo_times[..],
        TgvSource::WrappedPhase => &meta.echo_times[..1],
    };
    qsm_core::EchoTime::from(config.inversion.tgv.te).resolve(echo_times)
}

/// The echo time the configured inversion converts the field from ppm to radians at, in seconds,
/// for a method that takes a `te` choice: the choice resolved against the scan's echo times.
/// `None` for a method without one, or when the choice cannot be resolved (requirements refuse
/// that run).
pub fn resolved_te(config: &PipelineConfig, meta: &RunMetadata) -> Option<f64> {
    let te = echo_time_choice(config, config.inversion.algorithm)?;
    qsm_core::EchoTime::from(te).resolve(&meta.echo_times).ok()
}

/// The echo time HEIDI converts the field at on this scan, when HEIDI runs after the inversion.
pub fn resolved_heidi_te(config: &PipelineConfig, meta: &RunMetadata) -> Option<f64> {
    let h = &config.inversion.heidi;
    h.enabled.then(|| qsm_core::EchoTime::from(h.te).resolve(&meta.echo_times).ok()).flatten()
}

/// The echo time choice of inversion `alg`, for a method that converts the field from ppm to
/// radians at one of the scan's echo times.
pub fn echo_time_choice(config: &PipelineConfig, alg: QsmAlgorithm) -> Option<crate::EchoTimeChoice> {
    let inv = &config.inversion;
    Some(match alg {
        QsmAlgorithm::Nltv => inv.nltv.te,
        QsmAlgorithm::Medi => inv.medi.te,
        QsmAlgorithm::Tfi => inv.tfi.te,
        QsmAlgorithm::Ndi => inv.ndi.te,
        QsmAlgorithm::Fansi | QsmAlgorithm::FansiTgv => inv.fansi.te,
        QsmAlgorithm::L1qsm => inv.l1qsm.te,
        QsmAlgorithm::Whqsm => inv.whqsm.te,
        QsmAlgorithm::Tgv => inv.tgv.te,
        _ => return None,
    })
}

/// qsm-core's TGV parameters from QSMxT's TGV config.
pub fn tgv_params_from_config(c: &TgvConfig) -> qsm_core::inversion::TgvParams {
    qsm_core::inversion::TgvParams {
        alpha0: c.alpha0 as f32,
        alpha1: c.alpha1 as f32,
        iterations: c.iterations,
        erosions: c.erosions,
        step_size: c.step_size as f32,
        te: c.te.into(),
        // qsm-core's defaults (exact adjoint, erosion from the array's edge too); not settings:
        // they only reproduce the reference package's quirks for parity.
        ..Default::default()
    }
}

/// TGV-QSM inside the brain `mask`, from `data`: what [`tgv_source`] says for this run (the total
/// field in ppm, which TGV expresses as phase at the echo time `te` gives, or echo 1's wrapped
/// phase, whose weights TGV scales to that echo time).
/// Returns the raw susceptibility map in ppm.
pub fn tgv(
    data: &[f64], mask: &[u8], meta: &RunMetadata, config: &PipelineConfig,
) -> Result<Vec<f64>, EngineError> {
    let tgv = &config.inversion.tgv;
    let te1_s = meta.echo_times[0];
    let b0_t = meta.field_strength;
    let iterations = tgv.iterations.map_or_else(|| "from the voxel size".to_string(), |n| n.to_string());
    let te_s = tgv_te(config, meta).map_err(|e| EngineError::Config(format!("TGV: {e}")))?;
    // A single echo's own TE scales the weights, so it must be usable too.
    let echo_s = if tgv_source(meta) == TgvSource::WrappedPhase { te1_s } else { te_s };
    if !(te_s.is_finite() && te_s > 0.0 && echo_s.is_finite() && echo_s > 0.0 && b0_t.is_finite() && b0_t > 0.0) {
        return Err(EngineError::Config(format!(
            "TGV needs a positive echo time and field strength (TE = {echo_s} s, B0 = {b0_t} T)"
        )));
    }
    let input = match tgv_source(meta) {
        TgvSource::FieldPpm => {
            log::info!(
                "TGV-QSM on the B0 field map (iterations {iterations}, alphas [{}, {}] rad at TE = {:.3}ms, erosions {})",
                tgv.alpha1, tgv.alpha0, te_s * 1000.0, tgv.erosions,
            );
            qsm_core::inversion::TgvInput::FieldPpm { field: data, echo_times: &meta.echo_times, b0_t }
        }
        TgvSource::WrappedPhase => {
            log::info!(
                "TGV-QSM on wrapped echo-1 phase (iterations {iterations}, alphas [{}, {}] rad at TE = {:.3}ms, erosions {}, echo TE={:.3}ms, B0={:.1}T)",
                tgv.alpha1, tgv.alpha0, te_s * 1000.0, tgv.erosions, te1_s * 1000.0, b0_t,
            );
            qsm_core::inversion::TgvInput::WrappedPhase { phase: data, te_s: te1_s, b0_t }
        }
    };
    let (nx, ny, nz) = meta.dims;
    let (vsx, vsy, vsz) = meta.voxel_size;
    let grid = qsm_core::Grid::new(nx, ny, nz, vsx, vsy, vsz);
    // Whether the erosions leave any of the mask depends on the mask, so this is known only now:
    // QSM.rs's message, with the setting that changes it.
    qsm_core::inversion::tgv_qsm(input, mask, &grid, &tgv_params_from_config(tgv), meta.b0_direction, |_, _| {})
        .map_err(|e| match e.0.starts_with("TGV erosions") {
            true => EngineError::InvalidInput(format!("{} (setting inversion.tgv.erosions, --tgv-erosions)", e.0)),
            false => e.into(),
        })
}

/// The algorithm id of an end-to-end reconstruction from phase (`iqsm` or `iqsm-plus`): its
/// step's algorithm and the model whose weights it needs. `None` for any other inversion.
pub fn iqsm_algorithm(config: &PipelineConfig) -> Option<&'static str> {
    match config.inversion.algorithm {
        QsmAlgorithm::Iqsm => Some("iqsm"),
        QsmAlgorithm::IqsmPlus => Some("iqsm-plus"),
        _ => None,
    }
}

/// The iQSM/iQSM+ step's parameters: the scan's, and the grid the network runs on
/// (`inversion.dl_isotropic`, `inversion.dl_b0_aligned`, for the network that takes each), as
/// [`network_params`] records them for the other networks. The grid settings are recorded only
/// where they differ from the defaults, so a run cached at the defaults keeps its key.
pub fn iqsm_params(config: &PipelineConfig, meta: &RunMetadata) -> serde_json::Value {
    let mut params = serde_json::json!({
        "echo_times": meta.echo_times,
        "field_strength": meta.field_strength,
        "b0_direction": [meta.b0_direction.0, meta.b0_direction.1, meta.b0_direction.2],
    });
    let (inv, d) = (&config.inversion, crate::config::InversionConfig::default());
    let grid = network_params(config, false,
        inv.algorithm.takes_dl_isotropic() && inv.dl_isotropic != d.dl_isotropic,
        inv.algorithm.takes_dl_b0_aligned() && inv.dl_b0_aligned != d.dl_b0_aligned);
    if let (Some(p), Some(g)) = (params.as_object_mut(), grid.as_object()) {
        p.extend(g.clone());
    }
    params
}

/// iQSM / iQSM+: the raw susceptibility map straight from every echo's wrapped phase (joint
/// unwrapping, background removal and dipole inversion in one network), inside the brain `mask`.
/// `magnitudes` may be empty (uniform weights). Referencing is left to the referencing stage.
pub fn iqsm(
    phases: &[&[f64]], magnitudes: &[&[f64]], mask: &[u8], meta: &RunMetadata,
    config: &PipelineConfig,
) -> Result<Vec<f64>, EngineError> {
    let alg = iqsm_algorithm(config).ok_or_else(|| EngineError::Config(format!(
        "iQSM reconstruction asked for with --qsm-algorithm {}", config.inversion.algorithm)))?;
    let plus = alg == "iqsm-plus";
    log::info!("{} reconstruction (end-to-end from phase)", if plus { "iQSM+" } else { "iQSM" });
    let scan_meta = scan_metadata(meta);
    let none = qsm_core::pipeline::QsmReference::None;
    if plus {
        qsm_core::pipeline::run_iqsm_plus(phases, magnitudes, mask, &scan_meta, none, config.dl_tile(), config.dl_isotropic())
    } else {
        qsm_core::pipeline::run_iqsm(phases, magnitudes, mask, &scan_meta, none, config.dl_tile(), Default::default(), config.dl_isotropic(), config.dl_b0_aligned())
    }.map_err(|e| EngineError::Config(format!("{}: {}", alg, e)))
}

/// Combine the two reconstructions of a two-pass run into one raw susceptibility map.
///
/// The reliable pass wins wherever it produced a value; the ordinary pass fills the holes its mask
/// left, and the rim background removal eroded off it. Nothing is averaged — each voxel comes from
/// exactly one pass — so this cannot blur the reliable pass's values with the ones it was run to
/// avoid.
///
/// Where the reliable pass produced a value is its declared support (`reliable_support`: the
/// mask its reconstruction was defined on), minus any voxel the reconstruction left at exactly
/// zero. Several algorithms erode beyond the mask they were handed — V-SHARP by its kernel radius,
/// TGV by `tgv_erosions` — and trusting the mask over that rim would ring every hole with a seam of
/// zeros instead of filling it from the single-pass map. An exact 0.0 inside a reconstruction is
/// masking, not a measurement. `brain` (the main pass's mask) is only for the log.
pub fn combine_two_pass(
    chi_reliable: &[f64], chi_main: &[f64], reliable_support: &[u8], brain: &[u8],
) -> Result<Vec<f64>, EngineError> {
    let support: Vec<u8> = reliable_support.iter().zip(chi_reliable)
        .map(|(&m, &chi)| u8::from(m != 0 && chi != 0.0))
        .collect();
    let kept = support.iter().filter(|&&v| v != 0).count();
    log::info!(
        "Two-pass combination: reliable pass over {} voxels ({:.1}% of the brain mask), \
         single-pass elsewhere",
        kept,
        100.0 * kept as f64 / brain.iter().filter(|&&v| v != 0).count().max(1) as f64,
    );
    qsm_core::pipeline::combine_two_pass(chi_reliable, chi_main, &support)
        .map_err(|e| EngineError::Config(format!("two-pass combination: {}", e)))
}

/// A `local` two-pass run's merge (qsm-core `pipeline::two_pass`): the second pass weighted 1
/// within 6 mm of a hole of the reliable mask (inside the main pass's `main_support`), falling to
/// 0 at 12 mm, the single-pass map elsewhere. The second pass's support is taken as for
/// [`combine_two_pass`]. `brain` is only for the log.
pub fn combine_two_pass_local(
    chi_reliable: &[f64], chi_main: &[f64], reliable_support: &[u8], reliable_mask: &[u8], brain: &[u8],
    main_support: &[u8], meta: &crate::scan::RunMetadata,
) -> Result<Vec<f64>, EngineError> {
    let failed = |e: qsm_core::pipeline::PipelineError| EngineError::Config(format!("two-pass combination: {e}"));
    let support: Vec<u8> = reliable_support.iter().zip(chi_reliable)
        .map(|(&m, &chi)| u8::from(m != 0 && chi != 0.0))
        .collect();
    let weights = qsm_core::pipeline::local_weights(reliable_mask, brain, main_support,
                                                    &crate::scan::scan_metadata(meta).grid(),
                                                    &qsm_core::pipeline::LocalTwoPassParams::default())
        .map_err(failed)?;
    let used = support.iter().zip(&weights).filter(|(&s, &w)| s != 0 && w > 0.0).count();
    log::info!(
        "Two-pass combination (local): second pass used near its holes over {} voxels ({:.1}% of the brain mask), \
         single-pass elsewhere",
        used,
        100.0 * used as f64 / brain.iter().filter(|&&v| v != 0).count().max(1) as f64,
    );
    qsm_core::pipeline::combine_two_pass_weighted(chi_reliable, chi_main, &support, &weights).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `inversion.dl_isotropic` reaches both QSM.rs stage configs, and is recorded (so keyed) for
    /// the networks that take it and for no other method.
    #[test]
    fn the_dl_isotropic_grid_reaches_qsm_rs_and_keys_the_networks_only() {
        use crate::config::DlIsotropic;
        use crate::enums::BfAlgorithm;
        use qsm_core::utils::IsotropicResampling as Core;
        let mut c = PipelineConfig::default();
        let (_, bg, inv, _) = crate::to_pipeline_stages(&c);
        assert_eq!((bg.isotropic, inv.isotropic), (Core::FinestVoxel, Core::FinestVoxel), "on by default");
        c.inversion.dl_isotropic = DlIsotropic::Off;
        let (_, bg, inv, _) = crate::to_pipeline_stages(&c);
        assert_eq!((bg.isotropic, inv.isotropic), (Core::Off, Core::Off));

        let recorded = |c: &PipelineConfig| params(c).get("isotropic").cloned();
        for alg in [QsmAlgorithm::Nextqsm, QsmAlgorithm::Qsmgan, QsmAlgorithm::Iqsm] {
            c.inversion.algorithm = alg;
            assert_eq!(recorded(&c), Some(serde_json::json!("off")), "{alg}");
        }
        for alg in [QsmAlgorithm::Tkd, QsmAlgorithm::Xqsm, QsmAlgorithm::Autoqsm] {
            c.inversion.algorithm = alg;
            assert_eq!(recorded(&c), None, "{alg} does not take it");
        }
        c.bg_removal.algorithm = BfAlgorithm::Bfrnet;
        c.inversion.dl_isotropic = DlIsotropic::Finest;
        assert_eq!(crate::stages::background::params(&c).get("isotropic"), Some(&serde_json::json!("finest")));
        c.bg_removal.algorithm = BfAlgorithm::Vsharp;
        assert_eq!(crate::stages::background::params(&c).get("isotropic"), None);
    }

    /// `inversion.dl_b0_aligned` takes qsm-core's default, reaches QSM.rs's inversion config, and
    /// is recorded (so keyed) for the networks QSM.rs rotates the grid for, iQFM among the
    /// background removals, and for no other method.
    #[test]
    fn the_dl_b0_aligned_grid_reaches_qsm_rs_and_keys_its_networks_only() {
        use crate::config::DlB0Aligned;
        use crate::enums::BfAlgorithm;
        use qsm_core::utils::B0AlignedResampling as Core;
        let mut c = PipelineConfig::default();
        assert_eq!(c.inversion.dl_b0_aligned, DlB0Aligned::from(Core::default()));
        assert_eq!(crate::to_pipeline_stages(&c).2.b0_aligned, Core::Rotate, "on by default");
        c.inversion.dl_b0_aligned = DlB0Aligned::Off;
        assert_eq!(crate::to_pipeline_stages(&c).2.b0_aligned, Core::Off);

        let recorded = |c: &PipelineConfig| params(c).get("b0_aligned").cloned();
        for alg in [QsmAlgorithm::Iqsm, QsmAlgorithm::Ir2qsm, QsmAlgorithm::Qsmnet, QsmAlgorithm::QsmnetPlus,
                    QsmAlgorithm::Xqsm, QsmAlgorithm::Qsmgan, QsmAlgorithm::ModlQsm, QsmAlgorithm::Nextqsm] {
            c.inversion.algorithm = alg;
            assert_eq!(recorded(&c), Some(serde_json::json!("off")), "{alg}");
        }
        for alg in [QsmAlgorithm::Tkd, QsmAlgorithm::Lpcnn, QsmAlgorithm::Autoqsm, QsmAlgorithm::IqsmPlus, QsmAlgorithm::Qsmnetme] {
            c.inversion.algorithm = alg;
            assert_eq!(recorded(&c), None, "{alg} does not take it");
        }
        let bg = |c: &PipelineConfig| crate::stages::background::params(c).get("b0_aligned").cloned();
        c.bg_removal.algorithm = BfAlgorithm::Iqfm;
        assert_eq!(bg(&c), Some(serde_json::json!("off")));
        c.bg_removal.algorithm = BfAlgorithm::Bfrnet;
        assert_eq!(bg(&c), None, "BFRnet does not take it");
    }

    /// HEIDI seeds itself with an LSQR solve, so an LSQR parameter changes the HEIDI result and
    /// must invalidate it. Its cache key therefore has to carry both groups — otherwise editing
    /// `--lsqr-tol` silently reuses a HEIDI map computed with the old tolerance.
    #[test]
    fn the_heidi_cache_key_covers_its_lsqr_seed() {
        let key = |c: &PipelineConfig| crate::cache::step_params_hash(
            Some(&format!("{}", c.inversion.algorithm)), &params(c));

        let mut c = PipelineConfig::default();
        c.inversion.algorithm = QsmAlgorithm::Lsqr;
        c.inversion.heidi.enabled = true;
        let base = key(&c);

        let mut edited = c.clone();
        edited.inversion.lsqr.tol *= 10.0;
        assert_ne!(key(&edited), base, "an LSQR tolerance change must invalidate HEIDI");

        let mut edited = c.clone();
        edited.inversion.lsqr.max_iter += 1;
        assert_ne!(key(&edited), base, "an LSQR iteration change must invalidate HEIDI");

        // And HEIDI's own knobs, including the flattened denoise sub-parameters.
        for mutate in [
            (|c: &mut PipelineConfig| c.inversion.heidi.cone_threshold += 0.05) as fn(&mut PipelineConfig),
            |c: &mut PipelineConfig| c.inversion.heidi.continuation_steps += 1,
            |c: &mut PipelineConfig| c.inversion.heidi.denoise = !c.inversion.heidi.denoise,
            |c: &mut PipelineConfig| c.inversion.heidi.denoise_conductance += 0.5,
            |c: &mut PipelineConfig| c.inversion.heidi.gradient_mask_floor += 0.05,
        ] {
            let mut edited = c.clone();
            mutate(&mut edited);
            assert_ne!(key(&edited), base, "a HEIDI parameter change must invalidate the cache");
        }

        // Plain LSQR must not be invalidated by HEIDI-only knobs it never reads.
        let mut l = PipelineConfig::default();
        l.inversion.algorithm = QsmAlgorithm::Lsqr;
        assert_ne!(key(&l), base, "turning HEIDI off must invalidate the map");
        let lbase = key(&l);
        let mut edited = l.clone();
        edited.inversion.heidi.cone_threshold += 0.05;
        assert_eq!(key(&edited), lbase, "plain LSQR does not read HEIDI's parameters");
        let mut edited = l.clone();
        edited.inversion.lsqr.tol *= 10.0;
        assert_ne!(key(&edited), lbase, "but it does read its own");
    }

    /// STAR-QSM's padding and echo time both change its result, so both are in its key.
    #[test]
    fn the_star_cache_key_covers_its_padding_and_echo_time() {
        let key = |c: &PipelineConfig| crate::cache::step_params_hash(
            Some(&format!("{}", c.inversion.algorithm)), &params(c));
        let mut c = PipelineConfig::default();
        c.inversion.algorithm = QsmAlgorithm::Star;
        let base = key(&c);
        let mut edited = c.clone();
        edited.inversion.star.pad[2] += 2;
        assert_ne!(key(&edited), base);
        let mut edited = c.clone();
        edited.inversion.star.te = crate::EchoTimeChoice::First;
        assert_ne!(key(&edited), base);
    }

    /// The echo time a method converts at is in its key, as chosen and as the scan resolves it
    /// (which `run` adds); TGV's key carries the resolved time too.
    #[test]
    fn the_echo_time_is_in_the_inversion_keys() {
        let key = |c: &PipelineConfig| crate::cache::step_params_hash(
            Some(&format!("{}", c.inversion.algorithm)), &params(c));
        let mut c = PipelineConfig::default();
        c.inversion.algorithm = QsmAlgorithm::Fansi;
        let base = key(&c);
        c.inversion.fansi.te = crate::EchoTimeChoice::First;
        assert_ne!(key(&c), base);
        let mut meta = crate::stages::magnitude::tests::meta_4x4x4();
        (meta.n_echoes, meta.echo_times) = (3, vec![0.004, 0.008, 0.012]);
        assert_eq!(resolved_te(&c, &meta), Some(0.004));
        c.inversion.fansi.te = crate::EchoTimeChoice::Spacing;
        assert!((resolved_te(&c, &meta).unwrap() - 0.004).abs() < 1e-12);
        c.inversion.algorithm = QsmAlgorithm::Ilsqr;
        assert_eq!(resolved_te(&c, &meta), None, "iLSQR does not convert the field");
        c.inversion.algorithm = QsmAlgorithm::Tgv;
        c.inversion.tgv.te = crate::EchoTimeChoice::Last;
        assert!((tgv_params(&c, &meta)["te_ms"].as_f64().unwrap() - 12.0).abs() < 1e-9);
        assert_eq!(tgv_params(&c, &meta)["te"], "last");
    }

    #[test]
    fn tgv_reads_the_field_for_several_echoes_and_echo_1_phase_for_one() {
        let mut meta = crate::stages::magnitude::tests::meta_4x4x4();
        let config = PipelineConfig::default();
        assert_eq!(tgv_source(&meta), TgvSource::WrappedPhase);
        assert_eq!(tgv_params(&config, &meta)["input"], "wrapped_phase");
        assert!(tgv_params(&config, &meta).get("te_ms").is_some());
        meta.n_echoes = 3;
        meta.echo_times = vec![0.004, 0.008, 0.012];
        assert_eq!(tgv_source(&meta), TgvSource::FieldPpm);
        // α are in radians at the 5 ms reference echo time and B0 either way, so both are in the
        // key; `first` picks TE1 for a field and the single echo's own TE for one echo.
        assert!((tgv_params(&config, &meta)["te_ms"].as_f64().unwrap() - 5.0).abs() < 1e-9);
        assert_eq!(tgv_params(&config, &meta)["input"], "field_ppm");
        let mut first = config.clone();
        first.inversion.tgv.te = crate::EchoTimeChoice::First;
        assert!((tgv_params(&first, &meta)["te_ms"].as_f64().unwrap() - 4.0).abs() < 1e-9);
        let one = RunMetadata { n_echoes: 1, echo_times: vec![0.025], ..meta.clone() };
        assert_eq!(tgv_te(&config, &one), Ok(0.005));
        assert_eq!(tgv_te(&first, &one), Ok(0.025));
        first.inversion.tgv.te = crate::EchoTimeChoice::Last;
        assert_eq!(tgv_te(&first, &one), Ok(0.025), "one echo: every choice but a time is its own");

        // An echo time or field strength TGV cannot use is refused, not divided by.
        meta.n_echoes = 1;
        meta.echo_times = vec![0.0];
        let err = tgv(&[0.0; 64], &[1; 64], &meta, &config).unwrap_err();
        assert!(format!("{err}").contains("TGV needs a positive echo time"), "{err}");
    }

    /// Erosions that leave nothing of this mask: QSM.rs's message, naming the setting.
    #[test]
    fn tgv_erosions_that_empty_the_mask_name_the_setting() {
        let meta = crate::stages::magnitude::tests::meta_4x4x4();
        let mut config = PipelineConfig::default();
        config.inversion.tgv.erosions = 3;
        let mut mask = [0u8; 64];
        mask[21] = 1;
        let err = tgv(&[0.0; 64], &mask, &meta, &config).unwrap_err().to_string();
        assert!(err.contains("TGV erosions = 3") && err.contains("--tgv-erosions"), "{err}");
    }

    /// The reliable pass is kept where it has a value; a zero inside its mask is a hole to fill.
    #[test]
    fn two_pass_fills_the_reliable_pass_holes_from_the_main_pass() {
        let reliable = [1.0, 0.0, 3.0, 4.0];
        let main = [10.0, 20.0, 30.0, 40.0];
        let support = [1u8, 1, 1, 0];
        let out = combine_two_pass(&reliable, &main, &support, &[1, 1, 1, 1]).unwrap();
        assert_eq!(out, vec![1.0, 20.0, 3.0, 40.0]);
    }

    /// iQSM's key changes with the grid it runs on, and is what it was at the defaults.
    #[test]
    fn the_iqsm_key_has_the_grid_settings_that_differ_from_the_defaults() {
        use crate::config::{DlB0Aligned, DlIsotropic};
        let meta = RunMetadata { n_echoes: 2, echo_times: vec![0.004, 0.008], field_strength: 3.0, b0_direction: (0.0, 0.0, 1.0), ..crate::stages::magnitude::tests::meta_4x4x4() };
        let mut c = PipelineConfig::default();
        c.inversion.algorithm = QsmAlgorithm::Iqsm;
        let at_defaults = iqsm_params(&c, &meta);
        assert_eq!(at_defaults, serde_json::json!({
            "echo_times": [0.004, 0.008], "field_strength": 3.0, "b0_direction": [0.0, 0.0, 1.0],
        }));
        c.inversion.dl_isotropic = DlIsotropic::Off;
        assert_eq!(iqsm_params(&c, &meta)["isotropic"], serde_json::json!("off"));
        c.inversion.dl_isotropic = DlIsotropic::Finest;
        c.inversion.dl_b0_aligned = DlB0Aligned::Off;
        assert_eq!(iqsm_params(&c, &meta)["b0_aligned"], serde_json::json!("off"));
        c.inversion.algorithm = QsmAlgorithm::IqsmPlus;
        assert!(iqsm_params(&c, &meta).get("b0_aligned").is_none(), "iQSM+ takes the B0 direction");
    }

    /// WH-QSM maps made before QSM.rs#522 at a mu2 other than 1 are keyed apart; at mu2 = 1
    /// the map and the key are as they were.
    #[test]
    fn whqsm_at_another_mu2_is_keyed_apart_from_before_qsm_rs_522() {
        let mut c = PipelineConfig::default();
        c.inversion.algorithm = QsmAlgorithm::Whqsm;
        assert_eq!(c.inversion.whqsm.mu2, 1.0);
        assert!(params(&c).get("mu2_scales_the_data_term").is_none());
        c.inversion.whqsm.mu2 = 2.0;
        assert_eq!(params(&c)["mu2_scales_the_data_term"], true);
    }

    #[test]
    fn only_the_phase_networks_are_iqsm() {
        let mut config = PipelineConfig::default();
        assert_eq!(iqsm_algorithm(&config), None);
        config.inversion.algorithm = QsmAlgorithm::IqsmPlus;
        assert_eq!(iqsm_algorithm(&config), Some("iqsm-plus"));
    }
}
