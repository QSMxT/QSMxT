//! Susceptibility source separation (χ-separation): the susceptibility map split into its
//! paramagnetic (χ+) and diamagnetic (χ−) sources.

use crate::config::PipelineConfig;
use crate::enums::{ChiSepNetRoute, SeparationAlgorithm};
use crate::error::EngineError;
use crate::observe::Observer;
use crate::scan::{scan_metadata, RunMetadata};

mod step;

/// The `chi_separation` step's parameters. A network's patch is there only when the network is
/// the method and the patch is not its default, so a run at the default keeps the cache key it
/// had before the setting existed.
pub fn params(config: &PipelineConfig, meta: &RunMetadata, has_mese: bool) -> serde_json::Value {
    let s = &config.separation;
    let d = crate::config::SeparationConfig::default();
    let mut params = serde_json::json!({
        "algorithm": format!("{}", s.algorithm),
        "echo_times": meta.echo_times,
        "field_strength": meta.field_strength,
        "has_mese": has_mese,
        "custom_qsm": s.custom_qsm_tool,
        "custom_r2prime": s.custom_r2prime_tool,
        // `domain` versions where the fit runs, so maps fitted over the whole brain mask by an
        // older release (the eroded rim taken as χ = 0) are recomputed rather than reused.
        "domain": "support",
    });
    // R2′ and R2* reach these methods unmasked (`takes_relaxation_unmasked`): maps an older
    // release fitted with them zeroed outside the support are recomputed rather than reused.
    if takes_relaxation_unmasked(config) {
        params["relaxation_maps"] = serde_json::json!("unmasked");
    }
    let patch = match s.algorithm {
        SeparationAlgorithm::ChiSepNet if s.chi_sepnet.route == ChiSepNetRoute::Native && s.chi_sepnet.patch != d.chi_sepnet.patch =>
            Some(serde_json::json!(s.chi_sepnet.patch)),
        SeparationAlgorithm::ChiSepNet if s.chi_sepnet.route == ChiSepNetRoute::Toolbox => {
            s.chi_sepnet.frame_patch.map(|p| serde_json::json!(p))
        }
        SeparationAlgorithm::SusepNet if s.susep_net != d.susep_net => Some(serde_json::json!(s.susep_net.patch)),
        _ => None,
    };
    // χ-sepnet's route is always in the key: maps made by the network alone (the only route
    // before the toolbox's) are not reused for the toolbox's, which is the default.
    if s.algorithm == SeparationAlgorithm::ChiSepNet {
        params["route"] = serde_json::json!(s.chi_sepnet.route.to_string());
        if s.chi_sepnet.route == ChiSepNetRoute::Toolbox && s.r2primenet.ignore_field_mismatch {
            params["ignore_field_mismatch"] = serde_json::json!(true);
        }
    }
    if let Some(patch) = patch {
        params["patch"] = patch;
    }
    // DECOMPOSE given a per-echo QSM's echoes' maps rather than the one QSM at every echo.
    if s.algorithm == SeparationAlgorithm::Decompose && s.custom_qsm_tool.is_none()
        && crate::bridge::per_echo(config, meta.n_echoes)
    {
        params["qsm_per_echo"] = serde_json::json!(true);
    }
    // QSM.rs#536 made HC-ChiSep follow its current reference (a fixed Dr+, Dr− = Dr+, the
    // white-matter branch gated on the echo train): maps made before it are recomputed.
    if s.algorithm == SeparationAlgorithm::HcChisep {
        params["hc_chisep"] = serde_json::json!(2);
    }
    // DECOMPOSE's unwrapping only unwraps since QSM.rs#345: it no longer also bounds the χ search
    // at the echo spacing (now `chi_bound = "echo-spacing"`), so maps an older release fitted
    // with it on are recomputed rather than reused.
    if s.algorithm == SeparationAlgorithm::Decompose && s.decompose.unwrap_phase {
        params["unwrap"] = serde_json::json!("echoes");
    }
    params
}

/// Why the selected network's patch cannot be used, if it cannot.
pub fn check_patch(config: &PipelineConfig) -> Result<(), EngineError> {
    let s = &config.separation;
    match s.algorithm {
        SeparationAlgorithm::ChiSepNet => s.chi_sepnet.validate(),
        SeparationAlgorithm::SusepNet => s.susep_net.validate(),
        _ => Ok(()),
    }
    .map_err(EngineError::Config)
}

/// Whether the step reconstructs the QSM it separates: χ-sep iLSQR and χ-sep MEDI, unless a QSM
/// is supplied, are initialised with an iLSQR QSM of the same local field, unreferenced, as the
/// χ-separation toolbox makes it for both (`Chisep_script.m` l. 145, 153-161; QSM.rs
/// `ChiSepIlsqrParams::qsm_ilsqr`, `ChiSepMediParams::qsm_ilsqr`). The run's own QSM is published
/// as it is, and not separated.
pub fn reconstructs_qsm(config: &PipelineConfig) -> bool {
    matches!(config.separation.algorithm, SeparationAlgorithm::ChiSepIlsqr | SeparationAlgorithm::ChiSepMedi)
        && config.separation.custom_qsm_tool.is_none()
}

/// The settings of the iLSQR that reconstructs the QSM ([`reconstructs_qsm`]): the selected
/// method's `qsm_ilsqr`.
pub fn initial_qsm_ilsqr(config: &PipelineConfig) -> &crate::config::IlsqrConfig {
    match config.separation.algorithm {
        SeparationAlgorithm::ChiSepMedi => &config.separation.chi_sep_medi.qsm_ilsqr,
        _ => &config.separation.chi_sep_ilsqr.qsm_ilsqr,
    }
}

/// The QSM χ-sep iLSQR and χ-sep MEDI are initialised with ([`reconstructs_qsm`]): iLSQR of
/// `local_field` (ppm) inside `mask`, with the method's `qsm_ilsqr` ([`initial_qsm_ilsqr`]).
/// Unreferenced, in ppm.
pub fn initial_qsm(
    local_field: &[f64], mask: &[u8], meta: &RunMetadata, config: &PipelineConfig, observer: &mut dyn Observer,
) -> Result<Vec<f64>, EngineError> {
    let (_, _, mut inversion, _) = crate::bridge::to_pipeline_stages(config);
    inversion.algorithm = qsm_core::pipeline::InversionAlgorithm::Ilsqr;
    inversion.ilsqr = initial_qsm_ilsqr(config).params();
    // The toolbox's iLSQR QSM, without HEIDI (χ-separation is not one of HEIDI's seeds).
    inversion.apply_heidi = false;
    qsm_core::pipeline::run_dipole_inversion(
        local_field, mask, &scan_metadata(meta), &inversion, None, &mut |done, total| observer.progress(done, total),
    ).map_err(|e| EngineError::Config(format!("chi-separation: the iLSQR QSM: {}", e)))
}

/// Whether the method takes R2′ and R2* as they are outside the support, as the χ-separation
/// toolbox's `Chisep_script.m` (v1.1.3) passes them: R2′ as the user has it and R2* as
/// `r2star_arlo` gives it over the brain mask, with the background-removal mask
/// (`mask_brain_new`) as the method's mask. The other methods get both zeroed outside the support.
///
/// - χ-sep iLSQR reads R2′ just past its mask (QSM.rs#455: step 1 starts from the unmasked
///   voxelwise solution, whose values there reach step 2's forward differences).
/// - χ-sep MEDI is given them the same way, by the same script (QSM.rs matches the toolbox given
///   the unmasked R2′; values just outside the mask reach its result).
/// - χ-sepnet's toolbox route interpolates R2′ (or R2*) into its training frame before masking it
///   there, so values just outside the mask reach the frame's edge voxels. The network alone
///   (`route = native`) z-scores and masks each channel on the acquired grid first, so it keeps
///   them zeroed.
///
/// The maps the method writes are 0 outside the support either way ([`Separated`]).
pub fn takes_relaxation_unmasked(config: &PipelineConfig) -> bool {
    let s = &config.separation;
    match s.algorithm {
        SeparationAlgorithm::ChiSepIlsqr | SeparationAlgorithm::ChiSepMedi => true,
        SeparationAlgorithm::ChiSepNet => s.chi_sepnet.route == ChiSepNetRoute::Toolbox,
        _ => false,
    }
}

/// Whether `algorithm` fits the local field.
pub fn uses_field(algorithm: SeparationAlgorithm) -> bool {
    matches!(algorithm,
        SeparationAlgorithm::ChiSepIlsqr | SeparationAlgorithm::ChiSepMedi
        | SeparationAlgorithm::SusepNet | SeparationAlgorithm::ChiSepNet)
}

/// What the inputs at hand lack for `algorithm`, by name: empty when it can run.
pub fn missing_inputs(
    algorithm: SeparationAlgorithm, inputs: &qsm_core::pipeline::SeparationInputs<'_>,
) -> Vec<&'static str> {
    let field = !inputs.local_field_ppm.is_empty();
    let (r2star, r2prime) = (inputs.r2star.is_some(), inputs.r2prime.is_some());
    let (multi, rss) = (inputs.magnitude_multi.is_some(), inputs.magnitude_rss.is_some());
    let needs: Vec<(bool, &'static str)> = match algorithm {
        SeparationAlgorithm::R2starQsm => vec![(r2star || multi, "R2* or multi-echo magnitude")],
        SeparationAlgorithm::Decompose => vec![(multi, "multi-echo magnitude")],
        // The χ-separation toolbox's `chi_sep_iLSQR` takes the magnitude but never uses it.
        SeparationAlgorithm::ChiSepIlsqr => vec![(field, "local field"), (r2prime, "R2'")],
        SeparationAlgorithm::ChiSepMedi => vec![
            (field, "local field"), (r2prime, "R2'"), (rss, "magnitude"),
            (inputs.n_std.is_some(), "noise map"), (inputs.mask_csf.is_some(), "CSF mask"),
        ],
        SeparationAlgorithm::WaveSep => vec![(r2prime, "R2'")],
        SeparationAlgorithm::HcChisep => vec![(r2prime, "R2'"), (multi, "multi-echo magnitude")],
        // SUSEP-Net (deep learning) consumes [QSM, R2', local field] → [χ+, χ−].
        SeparationAlgorithm::SusepNet => vec![(field, "local field"), (r2prime, "R2'")],
        // χ-sepnet: the local field and R2', or R2* (its toolbox route predicts R2' itself).
        SeparationAlgorithm::ChiSepNet => vec![(field, "local field"), (r2prime || r2star, "R2' or R2*")],
    };
    needs.into_iter().filter(|(have, _)| !have).map(|(_, what)| what).collect()
}

/// The voxels χ-separation is fitted on and writes.
///
/// `published` is the support referencing wrote for the pipeline's own χ (`desc-qsm_mask`); with
/// none — a bring-your-own χ — it is the brain mask less the voxels `chi` leaves undefined (the
/// rule of [`crate::referencing::defined_support`]). `local_field`, for the methods that fit it,
/// limits the support further to where the field is defined: a two-pass χ is the union of both
/// passes' supports, but the local field is the main pass's alone.
pub fn separation_support(
    brain: &[u8], published: Option<&[u8]>, chi: &[f64], local_field: Option<&[f64]>,
) -> Vec<u8> {
    let mut support: Vec<u8> = match published {
        Some(p) => p.iter().zip(brain).map(|(&p, &b)| u8::from(p != 0 && b != 0)).collect(),
        None => crate::referencing::defined_support(&[brain], chi),
    };
    if let Some(field) = local_field {
        for (s, &f) in support.iter_mut().zip(field) {
            if f == 0.0 || !f.is_finite() {
                *s = 0;
            }
        }
    }
    support
}

/// `map` at each of `n_echoes` echoes, voxel-major `(n_voxels, n_echoes)`: the per-echo QSM
/// DECOMPOSE takes, from the pipeline's one QSM.
pub fn repeat_per_echo(map: &[f64], n_echoes: usize) -> Vec<f64> {
    map.iter().flat_map(|&v| std::iter::repeat_n(v, n_echoes)).collect()
}

/// χ-sep MEDI's noise map and CSF mask, as the χ-separation toolbox's script makes them: `N_std`
/// from every echo's magnitude (MEDI's `Fit_ppm_complex` noise), and the CSF mask from R2* inside
/// `mask` by `csf_r2star` (ARLO, or the toolbox's `r2star_nnls`; qsm-core
/// `separation::csf_r2star`), then MEDI's `extract_CSF` at its defaults. `echo_major` holds the
/// echo magnitudes, one volume of `dims` voxels after another, at `echo_times` (s).
pub fn chi_sep_medi_inputs(
    echo_major: &[f64], echo_times: &[f64], mask: &[u8], dims: (usize, usize, usize),
    voxel_size: (f64, f64, f64), csf_r2star: crate::ChiSepCsfR2star,
) -> Result<(Vec<f64>, Vec<u8>), EngineError> {
    let n_std = qsm_core::utils::fit_ppm_complex_noise(echo_major, echo_times.len());
    let in_mask: Vec<bool> = mask.iter().map(|&m| m != 0).collect();
    let r2star = qsm_core::separation::csf_r2star(csf_r2star.into(), echo_major, echo_times, &in_mask)
        .map_err(|e| EngineError::Config(format!(
            "chi-separation (MEDI): the CSF mask's R2* ({}): {e}", csf_r2star.label())))?;
    let (nx, ny, nz) = dims;
    let (vx, vy, vz) = voxel_size;
    let grid = qsm_core::Grid::new(nx, ny, nz, vx, vy, vz);
    let d = qsm_core::inversion::MediParams::default();
    let csf = qsm_core::inversion::extract_csf(&r2star, mask, &grid, d.csf_r2s_threshold, d.csf_erode);
    Ok((n_std, csf))
}

/// Write 0 wherever `support` is 0.
pub fn zero_outside(support: &[u8], map: &mut [f64]) {
    for (v, &s) in map.iter_mut().zip(support) {
        if s == 0 {
            *v = 0.0;
        }
    }
}

/// R2′ or R2* as the configured method takes it: 0 outside `support`, or, for a method that takes
/// them unmasked ([`takes_relaxation_unmasked`]), only where there is no finite value there (a
/// supplied map's NaN background is no measurement).
pub fn restrict_relaxation(config: &PipelineConfig, support: &[u8], map: &mut [f64]) {
    let unmasked = takes_relaxation_unmasked(config);
    for (v, &s) in map.iter_mut().zip(support) {
        if s == 0 && (!unmasked || !v.is_finite()) {
            *v = 0.0;
        }
    }
}

/// The separated maps: χ+, |χ−| and the net χ, each 0 outside the support it was fitted on.
pub struct Separated {
    pub paramagnetic: Vec<f64>,
    /// The diamagnetic map as a magnitude, so both source maps are positive.
    pub diamagnetic: Vec<f64>,
    /// The signed net susceptibility, χ+ + χ−.
    pub total: Vec<f64>,
}

/// Separate `inputs` (already restricted to [`separation_support`]) with the configured method;
/// `se_echo_times` are the MESE's, for the method that reads its echoes. A network's weights
/// must be ready.
pub fn separate(
    inputs: qsm_core::pipeline::SeparationInputs<'_>, se_echo_times: Option<&[f64]>, meta: &RunMetadata,
    config: &PipelineConfig, observer: &mut dyn Observer,
) -> Result<Separated, EngineError> {
    let support = inputs.mask;
    check_patch(config)?;
    let mut sep_config = crate::bridge::to_separation_config(config);
    if let Some(tes) = se_echo_times {
        sep_config.hc_chisep.se_echo_times = tes.to_vec();
    }
    let mut result = qsm_core::pipeline::run_separation(
        inputs, &scan_metadata(meta), &sep_config, &mut |done, total| observer.progress(done, total),
    ).map_err(|e| EngineError::Config(format!("chi-separation: {}", e)))?;
    // Not every method zeroes outside the mask it is given (the networks predict everywhere).
    for map in [&mut result.chi_pos, &mut result.chi_neg, &mut result.chi_total] {
        zero_outside(support, map);
    }
    // χ− is signed-negative in qsm-core (so χ_total = χ+ + χ−); the diamagnetic map is written as
    // its magnitude |χ−|. χ_total stays the signed net susceptibility.
    let diamagnetic = result.chi_neg.iter().map(|&v| v.abs()).collect();
    Ok(Separated { paramagnetic: result.chi_pos, diamagnetic, total: result.chi_total })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// HC-ChiSep's maps from before QSM.rs#536 are keyed apart from today's; other methods carry no
    /// such marker.
    #[test]
    fn hc_chisep_is_keyed_apart_from_before_qsm_rs_536() {
        let meta = crate::stages::magnitude::tests::meta_4x4x4();
        let mut c = PipelineConfig::default();
        c.separation.algorithm = SeparationAlgorithm::HcChisep;
        assert_eq!(params(&c, &meta, false)["hc_chisep"], 2);
        c.separation.algorithm = SeparationAlgorithm::WaveSep;
        assert!(params(&c, &meta, false).get("hc_chisep").is_none());
    }

    /// R2′ and R2* reach the χ-separation toolbox's methods (and χ-sepnet's toolbox route) as
    /// they are outside the support, NaN aside; every other method gets them zeroed there.
    #[test]
    fn the_toolbox_methods_take_relaxation_maps_unmasked() {
        let support = [1u8, 0, 0, 1];
        let given = [2.0, 3.0, f64::NAN, 4.0];
        let mut c = PipelineConfig::default();
        let restricted = |c: &PipelineConfig| {
            let mut m = given;
            restrict_relaxation(c, &support, &mut m);
            m
        };
        for (algorithm, route, unmasked) in [
            (SeparationAlgorithm::ChiSepIlsqr, ChiSepNetRoute::Toolbox, true),
            (SeparationAlgorithm::ChiSepMedi, ChiSepNetRoute::Toolbox, true),
            (SeparationAlgorithm::ChiSepNet, ChiSepNetRoute::Toolbox, true),
            (SeparationAlgorithm::ChiSepNet, ChiSepNetRoute::Native, false),
            (SeparationAlgorithm::WaveSep, ChiSepNetRoute::Toolbox, false),
            (SeparationAlgorithm::HcChisep, ChiSepNetRoute::Toolbox, false),
            (SeparationAlgorithm::SusepNet, ChiSepNetRoute::Toolbox, false),
            (SeparationAlgorithm::R2starQsm, ChiSepNetRoute::Toolbox, false),
        ] {
            c.separation.algorithm = algorithm;
            c.separation.chi_sepnet.route = route;
            let want = if unmasked { [2.0, 3.0, 0.0, 4.0] } else { [2.0, 0.0, 0.0, 4.0] };
            assert_eq!(restricted(&c), want, "{algorithm:?} {route:?}");
            // ... and maps fitted the other way are not reused.
            let meta = crate::stages::magnitude::tests::meta_4x4x4();
            assert_eq!(params(&c, &meta, false).get("relaxation_maps").is_some(), unmasked, "{algorithm:?} {route:?}");
        }
    }

    #[test]
    fn separation_support_rules() {
        let brain = [1u8, 1, 1, 1, 0];
        let chi = [0.1, 0.0, 0.2, 0.3, 0.4];
        // The published support wins over χ's own zeros (a referenced voxel can land on 0.0), and
        // never reaches past the brain mask.
        assert_eq!(separation_support(&brain, Some(&[1, 1, 0, 1, 1]), &chi, None), vec![1, 1, 0, 1, 0]);
        // No published support (bring-your-own χ): the brain mask less χ's undefined voxels.
        assert_eq!(separation_support(&brain, None, &chi, None), vec![1, 0, 1, 1, 0]);
        // The field-based methods also need the local field.
        let field = [0.01, 0.01, 0.01, 0.0, 0.01];
        assert_eq!(separation_support(&brain, Some(&[1, 1, 1, 1, 0]), &chi, Some(&field)), vec![1, 1, 1, 0, 0]);
    }

    /// The cache key carries a network's patch only when it is that network's run and not its
    /// default; the default keeps the key of a run made before the setting existed.
    #[test]
    fn the_key_carries_a_non_default_patch_only() {
        let meta = crate::stages::magnitude::tests::meta_4x4x4();
        let mut c = PipelineConfig::default();
        let key = |c: &PipelineConfig| params(c, &meta, false);
        for alg in [SeparationAlgorithm::ChiSepNet, SeparationAlgorithm::SusepNet] {
            c.separation.algorithm = alg;
            assert!(key(&c).get("patch").is_none(), "{alg}");
        }
        // χ-sepnet: each route keys its own patch, and always its route.
        c.separation.chi_sepnet.patch = [128, 128, 64];
        c.separation.susep_net.patch = Some([64, 64, 64]);
        c.separation.algorithm = SeparationAlgorithm::ChiSepNet;
        assert!(key(&c).get("patch").is_none(), "the toolbox route ignores the native patch");
        assert_eq!(key(&c)["route"], "toolbox");
        c.separation.chi_sepnet.frame_patch = Some([96, 96, 64]);
        assert_eq!(key(&c)["patch"], serde_json::json!([96, 96, 64]));
        c.separation.chi_sepnet.route = crate::ChiSepNetRoute::Native;
        assert_eq!(key(&c)["patch"], serde_json::json!([128, 128, 64]));
        assert_eq!(key(&c)["route"], "native");
        c.separation.algorithm = SeparationAlgorithm::SusepNet;
        assert_eq!(key(&c)["patch"], serde_json::json!([64, 64, 64]));
        c.separation.algorithm = SeparationAlgorithm::WaveSep;
        assert!(key(&c).get("patch").is_none(), "another method's key ignores the patches");
    }

    #[test]
    fn a_patch_the_network_cannot_take_is_refused() {
        let mut c = PipelineConfig::default();
        c.separation.chi_sepnet.patch = [128, 120, 64];
        c.separation.susep_net.patch = Some([128, 128, 4]);
        assert!(check_patch(&c).is_ok(), "not the method");
        c.separation.algorithm = SeparationAlgorithm::ChiSepNet;
        c.separation.chi_sepnet.route = ChiSepNetRoute::Native;
        let e = check_patch(&c).unwrap_err().to_string();
        assert!(e.contains("χ-sepnet patch H = 120 must be a positive multiple of 16"), "{e}");
        c.separation.algorithm = SeparationAlgorithm::SusepNet;
        let e = check_patch(&c).unwrap_err().to_string();
        assert!(e.contains("SUSEP-Net patch W = 4 must be a positive multiple of 8"), "{e}");
        // Each route is checked on the patch it runs on: a value left in the other is ignored.
        c.separation.algorithm = SeparationAlgorithm::ChiSepNet;
        c.separation.chi_sepnet.route = ChiSepNetRoute::Toolbox;
        c.separation.chi_sepnet.frame_patch = Some([100, 128, 64]);
        let e = check_patch(&c).unwrap_err().to_string();
        assert!(e.contains("χ-sepnet frame patch D = 100 must be a positive multiple of 16"), "{e}");
        c.separation.chi_sepnet.frame_patch = Some([128, 128, 64]);
        assert!(check_patch(&c).is_ok(), "the network-only patch is not used here");
        assert_eq!(c.separation.chi_sepnet.params().frame_patch, Some((128, 128, 64)));
        c.separation.chi_sepnet.route = ChiSepNetRoute::Native;
        c.separation.chi_sepnet.frame_patch = Some([100, 128, 64]);
        c.separation.chi_sepnet.patch = [128, 128, 64];
        assert!(check_patch(&c).is_ok(), "the toolbox's frame patch is not used here");
        assert_eq!(c.separation.chi_sepnet.params().frame_patch, None);
        // The browser's are fine, and the configs map onto qsm-core's defaults.
        let b = PipelineConfig::browser();
        assert!(b.separation.chi_sepnet.validate().is_ok() && b.separation.susep_net.validate().is_ok());
        let d = crate::config::SeparationConfig::default();
        assert_eq!(d.chi_sepnet.params(), qsm_core::separation::ChiSepNetParams::default());
        assert_eq!(d.susep_net.params(), qsm_core::separation::SusepNetParams::default());
    }

    #[test]
    fn a_method_names_every_input_it_lacks() {
        let (qsm, mask) = ([0.0; 4], [1u8; 4]);
        let mut inputs = qsm_core::pipeline::SeparationInputs {
            local_field_ppm: &[], qsm: &qsm, qsm_per_echo: None, mask: &mask, r2prime: None, r2star: None,
            magnitude_rss: None, magnitude_multi: None, se_magnitude_multi: None, n_std: None, mask_csf: None,
        };
        assert_eq!(missing_inputs(SeparationAlgorithm::ChiSepIlsqr, &inputs), ["local field", "R2'"]);
        assert_eq!(missing_inputs(SeparationAlgorithm::ChiSepMedi, &inputs),
                   ["local field", "R2'", "magnitude", "noise map", "CSF mask"]);
        let r2prime = [1.0; 4];
        inputs.r2prime = Some(&r2prime);
        assert_eq!(missing_inputs(SeparationAlgorithm::WaveSep, &inputs), Vec::<&str>::new());
        assert_eq!(missing_inputs(SeparationAlgorithm::R2starQsm, &inputs), ["R2* or multi-echo magnitude"]);
    }

    /// DECOMPOSE's cached maps from before unwrapping stopped bounding the χ search are not
    /// reused with unwrapping on; with it off, and for the χ bound, the config's own values key it.
    #[test]
    fn decomposes_unwrapping_versions_its_cache_key() {
        let meta = crate::stages::magnitude::tests::meta_4x4x4();
        let mut c = PipelineConfig::default();
        c.separation.algorithm = SeparationAlgorithm::Decompose;
        c.pipeline.do_chi_separation = true;
        assert!(params(&c, &meta, false).get("unwrap").is_none());
        c.separation.decompose.unwrap_phase = true;
        assert_eq!(params(&c, &meta, false)["unwrap"], "echoes");
        let key = |c: &PipelineConfig| crate::cache::step_cache_key(crate::plan::Stage::ChiSeparation, None, &params(c, &meta, false), c);
        let fixed = key(&c);
        c.separation.decompose.chi_bound = crate::ChiBoundChoice::EchoSpacing;
        assert_ne!(key(&c), fixed);
    }

    #[test]
    fn decompose_gets_the_qsm_at_every_echo() {
        assert_eq!(repeat_per_echo(&[1.0, 2.0], 3), [1.0, 1.0, 1.0, 2.0, 2.0, 2.0]);
    }
}
