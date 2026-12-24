//! Whether `qsmxt run --do-segmentation` can segment a run: what `qsmxt validate` reports.
//!
//! A run is segmented from a segmentation supplied with it (`--use-custom-dseg`), or by SynthSeg
//! on its magnitude. SynthSeg needs magnitude images ([`qsmxt_engine::requirements::segmentation_problem`],
//! the rule `qsmxt run` refuses `--do-segmentation` by), a build with deep-learning support,
//! and the weights of the SynthSeg generation the defaults choose
//! ([`qsmxt_io::pipeline::config::synthseg_weights_available`]).

use qsmxt_engine::scan::ScanFacts;
use qsmxt_engine::PipelineConfig;

/// Whether a run can be segmented, and how, or why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Segmentation {
    pub ok: bool,
    pub how: Option<String>,
    pub reason: Option<String>,
}

/// Whether the run `facts` describes can be segmented at `config`'s settings, with `supplied`
/// the tools under `derivatives/` that have a segmentation (`*_dseg.nii*`) for it, and `dl`
/// whether this build has deep-learning support.
pub(crate) fn segmentation(facts: &ScanFacts, config: &PipelineConfig, supplied: &[String], dl: bool) -> Segmentation {
    let yes = |how: String| Segmentation { ok: true, how: Some(how), reason: None };
    let no = |why: String| Segmentation { ok: false, how: None, reason: Some(why) };
    if !supplied.is_empty() {
        return yes(format!("supplied segmentation: {} (--use-custom-dseg)", supplied.join(", ")));
    }
    if let Some(why) = qsmxt_engine::requirements::segmentation_problem(facts) {
        return no(why);
    }
    if !dl {
        return no("SynthSeg needs a build with deep-learning support, and this one has none".into());
    }
    let version = config.segmentation.version;
    match qsmxt_io::pipeline::config::synthseg_weights_available(version) {
        Ok(()) => yes(format!("SynthSeg {version} on the magnitude{}", if weights_cached(version) {
            ""
        } else {
            ", its weights downloaded on first use"
        })),
        Err(e) => no(e.to_string()),
    }
}

/// Whether every weight file of `version` is already here (the model cache or `$QSM_MODEL_DIR`).
fn weights_cached(version: qsmxt_engine::enums::SynthSegVersion) -> bool {
    qsm_core::models::find_model(version.weights_id())
        .is_some_and(|spec| spec.files.iter().all(qsm_core::models::weight_file_present))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(has_magnitude: bool) -> ScanFacts {
        ScanFacts {
            dims: (64, 64, 64), voxel_size: None, affine: None, n_echoes: 3, echo_times: vec![0.004, 0.008, 0.012], echo_numbers: Vec::new(),
            has_magnitude, magnitude_unused: None, n_coils: 1, real_imaginary: false, field_strength: 3.0,
            nominal_field_strength: None, imaging_frequency: None, b0_dir: None, mese_echo_times: None,
            custom_mask: false, custom_dseg: false, custom_qsm: false, custom_r2: false,
            custom_r2prime: false, sourced: Vec::new(), manufacturer: None, readout_polarity: None, phase_in_radians: None,
        }
    }

    /// Without magnitude there is nothing to segment, unless a segmentation is supplied.
    #[test]
    fn a_run_without_magnitude_cannot_be_segmented_unless_one_is_supplied() {
        let config = PipelineConfig::default();
        let s = segmentation(&facts(false), &config, &[], true);
        assert!(!s.ok && s.reason.as_deref().unwrap().contains("magnitude"), "{s:?}");
        let s = segmentation(&facts(false), &config, &["synthseg".to_string()], false);
        assert!(s.ok && s.how.as_deref().unwrap().contains("synthseg"), "{s:?}");
    }

    /// A build without deep-learning support cannot run SynthSeg, and says so.
    #[test]
    fn a_build_without_deep_learning_cannot_run_synthseg() {
        let s = segmentation(&facts(true), &PipelineConfig::default(), &[], false);
        assert!(!s.ok && s.reason.as_deref().unwrap().contains("deep-learning"), "{s:?}");
    }

    /// With magnitude, a deep-learning build segments with SynthSeg at the default generation.
    #[test]
    fn a_run_with_magnitude_is_segmented_by_synthseg() {
        let s = segmentation(&facts(true), &PipelineConfig::default(), &[], true);
        assert!(s.ok && s.how.as_deref().unwrap().starts_with("SynthSeg v1"), "{s:?}");
    }
}
