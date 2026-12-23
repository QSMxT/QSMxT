//! An analysis over several χ sets (`--from chi=a,b`), run once per set
//! ([`crate::sources::chi_passes`]).

use crate::pipeline::runner::*;
use qsmxt_engine::masking::{MaskOp, MaskSection, MaskThresholdMethod, MaskingInput};

/// The cheapest χ pipeline: TKD, Laplacian unwrapping, an Otsu threshold of the magnitude.
fn chi_config(tkd_threshold: f64) -> PipelineConfig {
    let mut c = PipelineConfig::default();
    c.inversion.algorithm = QsmAlgorithm::Tkd;
    c.inversion.tkd.threshold = tkd_threshold;
    c.field_mapping.unwrapping_algorithm = qsmxt_engine::UnwrappingAlgorithm::Laplacian;
    c.masking.sections = vec![MaskSection {
        input: MaskingInput::Magnitude,
        generator: MaskOp::Threshold { method: MaskThresholdMethod::Otsu, value: None },
        refinements: vec![],
    }];
    c
}

/// The dataset of `dir` with χ sets `a` and `b` (TKD at two thresholds) made, and the
/// configuration of an analysis over both, with a supplied segmentation.
fn two_sets(dir: &std::path::Path) -> (std::path::PathBuf, QsmRun, PipelineConfig) {
    let bids = crate::testutils::create_multi_echo_bids(dir);
    let dseg = bids.join("derivatives/supplied/sub-1/anat/sub-1_dseg.nii");
    fs_err::create_dir_all(dseg.parent().unwrap()).unwrap();
    crate::testutils::write_dseg(&dseg);
    let runs = crate::bids::discovery::discover_runs(&bids, &Default::default()).unwrap();
    let run = &runs[0];
    for (name, threshold) in [("a", 0.15), ("b", 0.2)] {
        let config = chi_config(threshold);
        let variant = crate::variants::Variant::new(name).unwrap();
        let out = crate::variants::claim(&bids, &variant, &config, false).unwrap();
        run_pipeline_cached(run, &config, &DerivativeOutputs::new(&out), false, &|_| {}).unwrap();
        crate::variants::finish(&bids, &variant, 1, 0).unwrap();
    }
    let mut config = chi_config(0.15);
    qsmxt_engine::compose::add_from(&mut config, "chi=a,b").unwrap();
    config.pipeline.do_analysis = true;
    config.segmentation.custom_dseg_tool = Some("supplied".into());
    (bids, run.clone(), config)
}

/// The run of an analysis over two χ sets counts as run with the configuration it was given, as
/// `qsmxt aggregate` and the dataset's text ask, though each pass ran with one set.
#[test]
fn an_analysis_over_several_chi_sets_counts_as_run_with_the_configuration_given() {
    let dir = tempfile::tempdir().unwrap();
    let (bids, run, config) = two_sets(dir.path());
    let run = &run;
    let variant = crate::variants::Variant::new("both").unwrap();
    let out = crate::variants::claim(&bids, &variant, &config, false).unwrap();
    run_pipeline_cached(run, &config, &DerivativeOutputs::new(&out), false, &|_| {}).unwrap();
    crate::pipeline::graph::run_completed_under(&out, &run.key, &config).unwrap();
}

/// A run whose second χ set fails does not count as run with the configuration given: one set's
/// statistics are missing.
#[test]
fn an_analysis_stopped_after_its_first_chi_set_is_not_complete() {
    use qsmxt_engine::compose::Need;
    let dir = tempfile::tempdir().unwrap();
    let (bids, run, config) = two_sets(dir.path());
    // Set b's own files, those it does not share with a, made unreadable.
    let files = |slug: &str| crate::sources::resolve_one(&bids, slug, Need::Chi, &run.key).unwrap()
        .items.into_iter().map(|(_, path, _)| path).collect::<Vec<_>>();
    let a = files("a");
    for path in files("b").into_iter().filter(|p| !a.contains(p)) {
        fs_err::write(path, b"not a NIfTI").unwrap();
    }
    let variant = crate::variants::Variant::new("both").unwrap();
    let out = crate::variants::claim(&bids, &variant, &config, false).unwrap();
    assert!(run_pipeline_cached(&run, &config, &DerivativeOutputs::new(&out), false, &|_| {}).is_err());
    assert!(crate::pipeline::graph::run_completed_under(&out, &run.key, &config).is_err());
}
