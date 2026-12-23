//! The run record ([`crate::record`]) of runs in memory: what each step did, what was decided
//! and why, kept for a run that reuses the steps; the graph after the run, and the methods text.

use super::tests::{phantom, phantom_at, with_mese, N};

/// The run tests' quick configuration, deciding nothing on the phantom: no phase offsets removed
/// (on the phantom some voxels' offsets cannot be estimated, which a run records), so a linear
/// echo fit and iSMV, which no rule asks to remove them for (the methods Note stays empty).
fn config() -> PipelineConfig {
    let mut c = super::tests::config();
    c.field_mapping.phase_offset_removal = false;
    c.field_mapping.b0_estimation = crate::enums::B0Estimation::LinearFit;
    c.bg_removal.algorithm = crate::enums::BfAlgorithm::Ismv;
    c
}
use super::*;
use crate::masking::{MaskOp, MaskSection, MaskThresholdMethod, MaskingInput};
use crate::observe::VolumeData;
use crate::methods::{generate_methods_for, methods_for_run, methods_structured};
use crate::pipeline_graph::{pipeline_graph, pipeline_graph_after};
use crate::record::{Choice, StepState, Topic};
use crate::store::MemoryStore;

fn run_recorded(config: &PipelineConfig, facts: &ScanFacts, store: &mut MemoryStore) -> (Plan, RunRecord) {
    let plan = crate::plan::plan(config, facts);
    let record = run(&plan, config, facts, store, &mut ()).unwrap();
    (plan, record)
}

fn states(record: &RunRecord) -> Vec<(&str, StepState)> {
    record.steps.iter().map(|s| (s.id.as_str(), s.state)).collect()
}

/// Where phase offset removal could not estimate an offset (here, far from the signal, with a
/// small smoothing kernel) the field-mapping step leaves voxels out of [`Item::FieldMask`]; the
/// steps after it work inside that mask, and the run record and the methods say so.
#[test]
fn the_steps_after_the_field_map_work_where_the_field_is_defined() {
    let (facts, mut store) = phantom();
    // The phantom's background is noise here, so that it is measured phase the mask takes in.
    for e in 1..=facts.n_echoes {
        let Some(VolumeData::Real(p)) = store.get(&Item::AcquiredPhase(e)).cloned() else { panic!() };
        let noisy: Vec<f64> = p.iter().enumerate()
            .map(|(i, &v)| if v == 0.0 { ((i * 37 + e * 101) % 628) as f64 / 100.0 - std::f64::consts::PI } else { v })
            .collect();
        store.insert(Item::AcquiredPhase(e), VolumeData::Real(noisy));
    }
    let mut config = config();
    config.masking.sections = vec![MaskSection {
        input: MaskingInput::Magnitude,
        generator: MaskOp::Threshold { method: MaskThresholdMethod::Fixed, value: Some(0.0) },
        refinements: vec![],
    }];
    config.field_mapping.unwrapping_algorithm = crate::enums::UnwrappingAlgorithm::Romeo;
    config.field_mapping.phase_offset_removal = true;
    config.field_mapping.phase_offset_sigma_mm = [1.0, 1.0, 1.0];
    let (plan, record) = run_recorded(&config, &facts, &mut store);

    let mask = |store: &MemoryStore, item: &Item| match store.get(item) {
        Some(VolumeData::Mask(m)) => m.clone(),
        other => panic!("{item:?}: {other:?}"),
    };
    let (brain, field_mask, local) = (mask(&store, &Item::BrainMask), mask(&store, &Item::FieldMask),
                                      mask(&store, &Item::LocalFieldMask(crate::plan::Pass::Main)));
    let count = |m: &[u8]| m.iter().filter(|&&v| v != 0).count();
    assert_eq!(count(&brain), brain.len());
    assert!(count(&field_mask) > 0 && count(&field_mask) < count(&brain), "{}", count(&field_mask));
    assert!(local.iter().zip(&field_mask).all(|(&l, &f)| l == 0 || f != 0), "the local field stays in the field mask");
    let Some(VolumeData::Real(field)) = store.get(&Item::FieldPpm) else { panic!() };
    assert!(field.iter().zip(&field_mask).all(|(&v, &f)| f != 0 || v == 0.0), "no field outside it");

    let decision = record.step("unwrap").unwrap().decisions.iter().find(|d| d.topic == Topic::FieldMask).expect("recorded");
    assert_eq!(decision.choice, Choice::Partial);
    assert!(methods_for_run(&config, &plan, &record, "qsmxt").to_markdown().contains("phase offset could not be estimated"));
}

/// A run that decides nothing records every step computed, then reused; its methods text is the
/// configuration's, and its graph after the run is the planned one with the states on its boxes.
#[test]
fn a_run_that_decides_nothing_records_its_steps_computed_then_reused() {
    let (facts, mut store) = phantom();
    let config = config();
    let (plan, first) = run_recorded(&config, &facts, &mut store);
    let ids: Vec<&str> = first.steps.iter().map(|s| s.id.as_str()).collect();
    let planned: Vec<String> = plan.steps.iter().map(|s| s.name.clone()).collect();
    assert_eq!(ids, planned, "one record per step of the plan, in its order");
    assert_eq!(states(&first), [
        ("load", StepState::Computed), ("scale_phase", StepState::Skipped),
        ("mask", StepState::Computed), ("motion", StepState::Skipped), ("unwrap", StepState::Computed),
        ("bgremove", StepState::Computed), ("invert", StepState::Computed), ("reference", StepState::Computed),
        ("output_space", StepState::Skipped),
    ]);
    // Motion correction is off and the run is not resampled: the plan already said so. The load
    // step decides only that the phantom's phase is in radians (so phase scaling is skipped).
    let decided: Vec<(&str, Topic, Choice)> = first.decisions().map(|(s, d)| (s.id.as_str(), d.topic, d.choice)).collect();
    assert_eq!(decided, [("load", Topic::PhaseUnits, Choice::Kept)], "{first:?}");
    assert_eq!(first.resampled, Some(false));

    let (_, again) = run_recorded(&config, &facts, &mut store);
    assert!(again.steps.iter().all(|s| s.state != StepState::Computed), "{:?}", states(&again));
    assert_eq!(again.step("invert").unwrap().state, StepState::Cached);

    for record in [&first, &again] {
        assert_eq!(methods_for_run(&config, &plan, record, "qsmxt").to_markdown(), generate_methods_for(&config, "qsmxt"));
        let after = pipeline_graph_after(&plan, &config, &facts, record);
        let before = pipeline_graph(&plan, &config, &facts, store.grid());
        assert!(!after.differs_from(&before), "nothing differed from the plan");
        assert!(after.nodes.iter().all(|n| n.run.is_some()));
    }
}

/// A supplied mask that cannot be brought onto the working grid is computed instead: the record
/// says so and why, the graph after the run draws the mask computed from the echoes, and the
/// methods text describes the recipe without "where available".
#[test]
fn a_supplied_mask_that_cannot_be_used_is_recorded_computed() {
    let (mut facts, mut store) = phantom();
    let mut config = config();
    config.masking.custom_mask_tool = Some("bet".into());
    config.masking.two_pass = true;
    facts.custom_mask = true;
    // A mask on a grid that shares nothing with the scan's.
    let mut far = [0.0; 16];
    for i in 0..4 { far[5 * i] = 1.0; }
    far[3] = 1000.0;
    store.supply_mask(Supplied::Found { origin: "sub-1_mask.nii".into(), data: vec![1.0; 8], dims: (2, 2, 2), affine: far }, "sub-1_mask.nii");
    let (plan, record) = run_recorded(&config, &facts, &mut store);
    assert!(!plan.two_pass, "the plan drops two-pass for a supplied mask");
    let mask = record.step("mask").unwrap();
    assert_eq!(mask.state, StepState::Computed);
    let source = mask.decision(Topic::MaskSource).unwrap();
    assert_eq!(source.choice, Choice::Computed);
    assert_eq!(source.detail.as_deref(), Some("sub-1_mask.nii"));
    assert_eq!(mask.decision(Topic::TwoPass).unwrap().choice, Choice::NotApplied);

    let before = pipeline_graph(&plan, &config, &facts, store.grid());
    let after = pipeline_graph_after(&plan, &config, &facts, &record);
    assert!(after.differs_from(&before));
    let node = after.node("mask").unwrap();
    // The phantom's phase is in radians: read as given.
    assert!(node.reads.iter().any(|r| r == "AcquiredPhase(1)") && !node.reads.iter().any(|r| r == "SuppliedMask"), "{:?}", node.reads);
    assert!(!before.node("load").unwrap().writes.is_empty());
    assert!(!after.node("load").unwrap().writes.iter().any(|w| w == "SuppliedMask"));

    let text = methods_for_run(&config, &plan, &record, "qsmxt").to_markdown();
    assert_ne!(text, generate_methods_for(&config, "qsmxt"));
    assert!(!text.contains("Where available") && text.contains("A brain mask was generated"), "{text}");
    assert!(!text.contains("Two-pass"), "{text}");

    // Reused, the step still says what it decided when it was computed.
    let (_, again) = run_recorded(&config, &facts, &mut store);
    let mask = again.step("mask").unwrap();
    assert_eq!(mask.state, StepState::Cached);
    assert_eq!(mask.decision(Topic::MaskSource).unwrap().choice, Choice::Computed);
    // ...and it survives a store restored over the same volumes (qsmbly's page).
    let recorded: crate::store::Recorded = serde_json::from_value(serde_json::to_value(store.recorded()).unwrap()).unwrap();
    let mut restored = MemoryStore::new(store.header().unwrap(), json!("phantom-1"));
    restored.restore(recorded);
    // (Kept with the step: what was decided computing it; two-pass is decided by every run.)
    let computing: Vec<_> = mask.decisions.iter().filter(|d| d.topic != Topic::TwoPass).cloned().collect();
    assert_eq!(StageStore::decisions(&mut restored, "mask"), computing);
}

/// A supplied mask that is used: the record and the methods text say it was taken from the
/// derivatives, and nothing differs from the plan.
#[test]
fn a_supplied_mask_that_is_used_is_recorded_supplied() {
    let (mut facts, mut store) = phantom();
    let mut config = config();
    config.masking.custom_mask_tool = Some("bet".into());
    facts.custom_mask = true;
    let header = store.header().unwrap();
    let ones = vec![1.0; header.dims.0 * header.dims.1 * header.dims.2];
    store.supply_mask(Supplied::Found { origin: "sub-1_mask.nii".into(), data: ones, dims: header.dims, affine: header.affine }, "sub-1_mask.nii");
    let (plan, record) = run_recorded(&config, &facts, &mut store);
    assert_eq!(record.step("mask").unwrap().decision(Topic::MaskSource).unwrap().choice, Choice::Supplied);
    let text = methods_for_run(&config, &plan, &record, "qsmxt").to_markdown();
    assert!(text.contains("The brain mask was supplied with the scan, from the 'bet' BIDS derivatives."), "{text}");
    assert!(!text.contains("A brain mask was generated") && !text.contains("Brain masks"), "{text}");
    config.masking.custom_mask_tool = Some("*".into());
    let text = methods_for_run(&config, &plan, &record, "qsmxt").to_markdown();
    assert!(text.contains("The brain mask was supplied with the scan, from its BIDS derivatives."), "{text}");
    let before = pipeline_graph(&plan, &config, &facts, store.grid());
    assert!(!pipeline_graph_after(&plan, &config, &facts, &record).differs_from(&before));
}

/// With `--use-custom-masks` and no mask found, the mask is computed and the text drops "where
/// available".
#[test]
fn a_supplied_mask_not_found_is_recorded_computed() {
    let (facts, mut store) = phantom();
    let mut config = config();
    config.masking.custom_mask_tool = Some("bet".into());
    let (plan, record) = run_recorded(&config, &facts, &mut store);
    let d = record.step("mask").unwrap().decision(Topic::MaskSource).unwrap().clone();
    assert_eq!((d.choice, d.detail.as_deref()), (Choice::Computed, Some("the loaded files")));
    let text = methods_for_run(&config, &plan, &record, "qsmxt").to_markdown();
    let expected = generate_methods_for(&config, "qsmxt").replace(
        "Where available, brain masks were sourced from the 'bet' BIDS derivatives; otherwise they were generated as follows. ", "");
    assert_eq!(text, expected);
}

/// Cropping to the mask records the box each reconstruction step ran in, without changing the
/// text or the graph's structure; reused, the boxes are still reported.
#[test]
fn the_reconstruction_box_is_recorded_from_the_mask() {
    let (facts, mut store) = phantom();
    // A background removal that keeps the small brain's rim, so the box crops.
    let mut config = config();
    config.bg_removal.algorithm = crate::enums::BfAlgorithm::Harperella;
    config.pipeline.crop_to_mask = true;
    config.pipeline.crop_margin_mm = 1.0;
    let (plan, record) = run_recorded(&config, &facts, &mut store);
    for step in ["bgremove", "invert"] {
        let d = record.step(step).unwrap().decision(Topic::ReconstructionBox).unwrap();
        assert_eq!(d.choice, Choice::Cropped, "{step}: {d:?}");
        assert!(d.detail.as_deref().is_some_and(|s| s.ends_with("of 16x16x16")), "{d:?}");
    }
    assert_eq!(methods_for_run(&config, &plan, &record, "qsmxt"), methods_structured(&config, &plan, "qsmxt"));
    let before = pipeline_graph(&plan, &config, &facts, store.grid());
    assert!(!pipeline_graph_after(&plan, &config, &facts, &record).differs_from(&before));
    let (_, again) = run_recorded(&config, &facts, &mut store);
    assert_eq!(again.step("invert").unwrap().decisions, record.step("invert").unwrap().decisions);
}

/// R2 from the MESE and R2′ measured: under `auto`, the text says R2′ was measured, not "where
/// available ... otherwise estimated".
#[test]
fn r2prime_measured_under_auto_is_said_measured() {
    let (mut facts, mut store) = phantom();
    with_mese(&mut facts, &mut store);
    let mut config = config();
    config.pipeline.do_r2starmap = true;
    config.pipeline.do_r2map = true;
    config.pipeline.do_r2primemap = true;
    let (plan, record) = run_recorded(&config, &facts, &mut store);
    let r2 = record.step("r2_r2prime").unwrap();
    assert_eq!(r2.decision(Topic::R2Source).unwrap().choice, Choice::Measured);
    assert_eq!(r2.decision(Topic::R2primeSource).unwrap().choice, Choice::Measured);
    let text = methods_for_run(&config, &plan, &record, "qsmxt").to_markdown();
    assert!(text.contains("R2' was computed as R2* - R2.") && !text.contains("R2PRIMEnet"), "{text}");
    assert!(generate_methods_for(&config, "qsmxt").contains("R2PRIMEnet"));
}

/// SMWI with no susceptibility map to weight by is skipped, with the reason.
#[test]
fn a_step_with_nothing_to_work_on_is_recorded_skipped() {
    let (facts, mut store) = phantom();
    let mut config = config();
    config.pipeline.do_smwi = true;
    let mut swi_only = super::tests::config();
    swi_only.pipeline.do_qsm = false;
    swi_only.pipeline.do_swi = true;
    run_recorded(&swi_only, &facts, &mut store);
    let meta = store.grid().unwrap().clone();
    let plan = crate::plan::plan(&config, &facts);
    let step = plan.steps.iter().find(|s| s.stage == Stage::Smwi).unwrap();
    let r = run_step(&plan, &config, &facts, &meta, step, &mut store, &mut ()).unwrap();
    assert_eq!(r.state, StepState::Skipped);
    assert_eq!(r.decision(Topic::Step).unwrap().reason, "There was no susceptibility map to weight by.");
}

/// A dataset's runs merged: a choice every run made is said as for one run, and where the runs
/// split, the configuration's "where available" stands; each step counted per run.
#[test]
fn a_datasets_methods_text_comes_from_its_merged_record() {
    use crate::methods::methods_for_dataset;
    use crate::record::merge;
    let mut config = config();
    config.masking.custom_mask_tool = Some("bet".into());
    let (facts, mut store) = phantom();
    let (_, computed) = run_recorded(&config, &facts, &mut store);
    let (mut supplied_facts, mut store) = phantom();
    supplied_facts.custom_mask = true;
    let header = store.header().unwrap();
    let ones = vec![1.0; header.dims.0 * header.dims.1 * header.dims.2];
    store.supply_mask(Supplied::Found { origin: "m.nii".into(), data: ones, dims: header.dims, affine: header.affine }, "m.nii");
    let (_, supplied) = run_recorded(&config, &supplied_facts, &mut store);

    let split = merge(&[computed.clone(), supplied.clone(), supplied.clone()]);
    assert_eq!(split.step("mask").unwrap().split(Topic::MaskSource), [(Choice::Computed, 1), (Choice::Supplied, 2)]);
    assert_eq!(split.step("invert").unwrap().computed, 3);
    let text = methods_for_dataset(&config, &split, "qsmxt").to_markdown();
    assert_eq!(text, generate_methods_for(&config, "qsmxt"), "the runs split: where available");
    let all = methods_for_dataset(&config, &merge(&[supplied.clone(), supplied]), "qsmxt").to_markdown();
    assert!(all.contains("Brain masks were sourced from the 'bet' BIDS derivatives.") && !all.contains("Where available"), "{all}");
    let none = methods_for_dataset(&config, &merge(&[computed.clone(), computed]), "qsmxt").to_markdown();
    assert!(!none.contains("BIDS derivatives") && none.contains("A brain mask was generated"), "{none}");
}

/// MEDI+0's CSF term is recorded as applied on 5 echoes and not on 2, and only for MEDI with the
/// term on.
#[test]
fn medi_csf_is_recorded_by_echo_count() {
    let mut c = config();
    assert!(super::medi_csf_decision(&c, 5).is_none(), "TKD has no CSF term");
    c.inversion.algorithm = crate::QsmAlgorithm::Medi;
    assert_eq!(super::medi_csf_decision(&c, 5).unwrap().choice, Choice::Applied);
    assert_eq!(super::medi_csf_decision(&c, 2).unwrap().choice, Choice::NotApplied);
    assert_eq!(super::medi_csf_decision(&c, 2).unwrap().topic, Topic::MediCsf);
    c.inversion.medi.csf = false;
    assert!(super::medi_csf_decision(&c, 5).is_none());
}

/// DECOMPOSE's χ bound from the echo spacing is recorded in ppm, from the run's field strength and
/// echo times; a fixed bound and another method record nothing.
#[test]
fn decomposes_echo_spacing_chi_bound_is_recorded_in_ppm() {
    let mut c = config();
    let te = [0.004, 0.012, 0.020, 0.028];
    assert!(super::chi_bound_decision(&c, 7.0, &te).is_none(), "not DECOMPOSE");
    c.separation.algorithm = crate::SeparationAlgorithm::Decompose;
    assert!(super::chi_bound_decision(&c, 7.0, &te).is_none(), "a fixed bound");
    c.separation.decompose.chi_bound = crate::ChiBoundChoice::EchoSpacing;
    let d = super::chi_bound_decision(&c, 7.0, &te).unwrap();
    assert_eq!((d.topic, d.choice), (Topic::ChiBound, Choice::Computed));
    assert_eq!(d.reason, "The χ search was bounded at 0.31 ppm, from the field strength and echo spacing.");
    assert!(super::chi_bound_decision(&c, 7.0, &[]).is_none(), "no echo times give no bound");

    // The methods text gives the bound when every run had the same one.
    use crate::methods::methods_for_dataset;
    use crate::record::{merge, StepRecord, StepState};
    c.pipeline.do_chi_separation = true;
    let run = |b0: f64| RunRecord {
        steps: vec![StepRecord {
            id: "chi_separation".into(), label: "χ-separation".into(), state: StepState::Computed,
            decisions: super::chi_bound_decision(&c, b0, &te).into_iter().collect(),
        }],
        ..Default::default()
    };
    let text = |records: &[RunRecord]| methods_for_dataset(&c, &merge(records), "qsmxt").to_markdown();
    let same = text(&[run(7.0), run(7.0)]);
    assert!(same.contains("The χ search was bounded at 0.31 ppm, from the field strength and echo spacing."), "{same}");
    let mixed = text(&[run(7.0), run(3.0)]);
    assert!(mixed.contains("The χ search was bounded from each scan's field strength and echo spacing."), "{mixed}");
}

/// Motion correction is decided per run (#397): applied to a multi-echo run with magnitude, not
/// to one with one echo or none, each recorded; the methods text says it plainly when every run
/// had it, that it was not applied when none did, and the condition when the runs differ.
#[test]
fn motion_correction_is_decided_per_run_and_said_for_the_runs_it_was_applied_to() {
    use crate::methods::methods_for_dataset;
    use crate::record::merge;
    let mut c = config();
    c.motion_correction.enabled = true;
    // A mask a run without magnitude can make too.
    c.masking.sections[0].input = crate::MaskingInput::PhaseQuality;
    let record = |one_echo: bool, magnitude: bool| {
        let (mut facts, mut store) = phantom();
        if one_echo {
            facts.n_echoes = 1;
            facts.echo_times.truncate(1);
        }
        facts.has_magnitude = magnitude;
        let (plan, record) = run_recorded(&c, &facts, &mut store);
        assert_eq!(plan.motion_corrected, !one_echo && magnitude);
        record
    };
    let (eligible, single, no_mag) = (record(false, true), record(true, true), record(false, false));
    let choice = |r: &RunRecord| r.step("motion").and_then(|s| s.decision(Topic::MotionCorrection)).map(|d| d.choice);
    assert_eq!(choice(&eligible), Some(Choice::Applied));
    assert_eq!(choice(&single), Some(Choice::NotApplied));
    assert_eq!(choice(&no_mag), Some(Choice::NotApplied));

    let text = |records: &[RunRecord]| methods_for_dataset(&c, &merge(records), "qsmxt").to_markdown();
    let all = text(&[eligible.clone(), eligible.clone()]);
    assert!(all.contains("Before field mapping, every echo was rigidly co-registered"), "{all}");
    let none = text(&[single.clone(), no_mag.clone()]);
    assert!(none.contains("Motion correction was not applied") && !none.contains("co-registered"), "{none}");
    let mixed = text(&[eligible, single, no_mag]);
    assert!(mixed.contains("Before field mapping, in runs with more than one echo and magnitude images, every echo"), "{mixed}");
}

/// The complex-fit field map on unevenly spaced echoes runs MEDI's `Fit_ppm_complex_TE`: the run
/// records it on the field map and the methods text names it; on evenly spaced echoes nothing is
/// recorded and the text names `Fit_ppm_complex`, as it did before.
#[test]
fn the_complex_fit_on_uneven_echoes_is_recorded_and_named() {
    let mut config = config();
    config.field_mapping.b0_estimation = crate::enums::B0Estimation::ComplexFit;
    let mut identity = [0.0; 16];
    for i in 0..4 { identity[5 * i] = 1.0; }

    let (facts, mut store) = phantom();
    let (plan, record) = run_recorded(&config, &facts, &mut store);
    assert!(record.step("unwrap").unwrap().decision(Topic::ComplexFit).is_none());
    let text = methods_for_run(&config, &plan, &record, "qsmxt").to_markdown();
    assert!(text.contains("(Fit_ppm_complex, MEDI toolbox; Liu et al., 2013); the fitted phase per echo spacing was \
                           unwrapped using the Laplacian method (Schofield & Zhu, 2003) and divided by the echo spacing."), "{text}");

    let (facts, mut store) = phantom_at(identity, &[0.004, 0.009, 0.016]);
    let (plan, record) = run_recorded(&config, &facts, &mut store);
    let d = record.step("unwrap").unwrap().decision(Topic::ComplexFit).expect("recorded");
    assert_eq!(d.choice, Choice::Uneven);
    let text = methods_for_run(&config, &plan, &record, "qsmxt").to_markdown();
    assert!(text.contains("The B0 field map was estimated by a magnitude-weighted nonlinear fit of the complex echo signal \
                           for unevenly spaced echoes (Fit_ppm_complex_TE, MEDI toolbox; Liu et al., 2013); the fitted phase \
                           per first echo spacing (TE2 − TE1) was unwrapped using the Laplacian method (Schofield & Zhu, 2003) \
                           and divided by that spacing."), "{text}");
    assert!(!text.contains("(Fit_ppm_complex,") && text.contains("https://doi.org/10.1002/mrm.24272"), "{text}");
    // Echo times within QSM.rs's 0.02 ms of even are even: the fit is Fit_ppm_complex.
    let (facts, mut store) = phantom_at(identity, &[0.005, 0.010, 0.01501]);
    let (_, record) = run_recorded(&config, &facts, &mut store);
    assert!(record.step("unwrap").unwrap().decision(Topic::ComplexFit).is_none());
}

/// A scan without a centre frequency falls back to the nominal field strength, records it on the
/// field map, and the methods text says so; with one (the phantom's), nothing is recorded.
#[test]
fn a_scan_without_imaging_frequency_records_the_nominal_fallback() {
    let (mut facts, mut store) = phantom();
    let config = config();
    let (_, record) = run_recorded(&config, &facts, &mut store);
    assert!(record.step("unwrap").unwrap().decision(Topic::CentreFrequency).is_none());

    let (_, mut store) = phantom();
    facts.imaging_frequency = None;
    facts.nominal_field_strength = None;
    let (plan, record) = run_recorded(&config, &facts, &mut store);
    let d = record.step("unwrap").unwrap().decision(Topic::CentreFrequency).expect("recorded");
    assert_eq!((d.choice, d.detail.as_deref()), (Choice::Unavailable, Some("3 T")));
    let text = methods_for_run(&config, &plan, &record, "qsmxt").to_markdown();
    assert!(text.contains("converted to ppm with the nominal field strength, as the data gave no centre frequency"), "{text}");
    assert!(generate_methods_for(&config, "qsmxt").contains("converted to ppm with the scanner's centre frequency (ImagingFrequency)."));
}

/// The methods text says only what the plan runs, and where the maps it read came from: an
/// analysis-only run over a supplied susceptibility map and segmentation names both and
/// describes no brain mask, and a segmentation-only run describes no brain mask either.
#[test]
fn the_methods_text_describes_only_planned_steps_and_names_supplied_maps() {
    let mut affine = [0.0; 16];
    for i in 0..4 { affine[5 * i] = 1.0; }
    let grid = crate::store::Geometry { dims: (N, N, N), voxel_size: (1.0, 1.0, 1.0), affine, orientation: None };
    let (mut facts, mut store) = phantom();
    let mut c = config();
    c.pipeline.do_qsm = false;
    c.pipeline.do_analysis = true;
    c.separation.custom_qsm_tool = Some("qsmxt-variants/tkd".into());
    c.segmentation.custom_dseg_tool = Some("qsmxt-variants/seg".into());
    (facts.custom_qsm, facts.custom_dseg) = (true, true);
    for (item, value) in [(Item::SuppliedChi, 0.01), (Item::SuppliedSegmentation, 10.0)] {
        store.insert(item, VolumeData::Real(vec![value; N * N * N]));
        store.supply(item, grid.clone(), format!("{item:?}"));
    }
    let (plan, record) = run_recorded(&c, &facts, &mut store);
    assert!(!plan.has(Stage::Mask(crate::plan::Pass::Main)) && record.step("analysis").is_some());
    let text = methods_for_run(&c, &plan, &record, "qsmxt").to_markdown();
    assert!(text.contains("Susceptibility maps were sourced from the 'qsmxt-variants/tkd' BIDS derivatives.")
        && text.contains("Segmentations were sourced from the 'qsmxt-variants/seg' BIDS derivatives."), "{text}");
    assert!(!text.contains("mask"), "{text}");
    assert_eq!(text, methods_structured(&c, &plan, "qsmxt").to_markdown());

    let (facts, _) = phantom();
    let mut c = config();
    c.pipeline.do_qsm = false;
    c.pipeline.do_segmentation = true;
    let plan = crate::plan::plan(&c, &facts);
    let text = methods_structured(&c, &plan, "qsmxt").to_markdown();
    assert!(text.contains("SynthSeg") && !text.contains("brain mask") && !text.contains("Otsu"), "{text}");
}

/// A run without magnitude records it at the load step, with why when its magnitude images were
/// on another grid; the methods text says the phase quality map was computed from phase alone,
/// and that the magnitude was not used for every run, or for how many of them.
#[test]
fn a_run_without_magnitude_is_recorded_and_said() {
    use crate::methods::methods_for_dataset;
    use crate::record::merge;
    let mut c = config();
    c.masking.sections[0].input = crate::MaskingInput::PhaseQuality;
    let record = |magnitude: bool, unused: Option<&str>| {
        let (mut facts, mut store) = phantom();
        facts.has_magnitude = magnitude;
        facts.magnitude_unused = unused.map(str::to_string);
        run_recorded(&c, &facts, &mut store).1
    };
    let decision = |r: &RunRecord| r.steps.iter().find(|s| s.id == "load").unwrap().decisions.iter()
        .find(|d| d.topic == Topic::Magnitude).map(|d| (d.choice, d.detail.clone()));
    let (with, none, unused) = (record(true, None), record(false, None), record(false, Some("the magnitude is 8x8x7")));
    assert_eq!(decision(&with), None);
    assert_eq!(decision(&none), Some((Choice::Unavailable, None)));
    assert_eq!(decision(&unused), Some((Choice::NotApplied, Some("the magnitude is 8x8x7".into()))));

    let text = |records: &[RunRecord]| methods_for_dataset(&c, &merge(records), "qsmxt").to_markdown();
    let all = text(&[unused.clone(), unused.clone()]);
    assert!(all.contains("Magnitude images were not used, as they were not on the phase images' voxel grid: \
                          processing used the phase alone"), "{all}");
    assert!(all.contains("phase quality map (computed from phase data alone)"), "{all}");
    let some = text(&[unused.clone(), with.clone()]);
    assert!(some.contains("For 1 of 2 runs, magnitude images were not used"), "{some}");
    assert!(!some.contains("computed from phase data alone"), "{some}");
    let phase_only = text(std::slice::from_ref(&none));
    assert!(!phase_only.contains("Magnitude images were not used") && phase_only.contains("computed from phase data alone"),
            "{phase_only}");
}

/// One echo has no phase offsets to remove and nothing to combine, and bipolar correction needs
/// three echoes: each run records what its field map did, and the methods text says it only of
/// the runs that did it, "for multi-echo data" where the runs differ.
#[test]
fn offsets_echo_combination_and_bipolar_correction_are_said_only_where_they_ran() {
    use crate::methods::methods_for_dataset;
    use crate::record::merge;
    let mut c = config();
    c.field_mapping.phase_offset_removal = true;
    c.field_mapping.bipolar_correction = true;
    c.field_mapping.b0_estimation = crate::enums::B0Estimation::WeightedAvg;
    // No polynomial after background removal, which iSMV's eroded mask on one echo cannot fit.
    c.bg_removal.offset_order = Some(0);
    let record = |n: usize| {
        let (mut facts, mut store) = phantom();
        facts.n_echoes = n;
        facts.echo_times.truncate(n);
        run_recorded(&c, &facts, &mut store).1
    };
    let (three, two, one) = (record(3), record(2), record(1));
    let choice = |r: &RunRecord, t: Topic| r.step("unwrap").and_then(|s| s.decision(t)).map(|d| d.choice);
    assert_eq!(choice(&one, Topic::EchoCombination), Some(Choice::NotApplied));
    assert_eq!(choice(&two, Topic::BipolarCorrection), Some(Choice::NotApplied));
    assert_eq!(choice(&three, Topic::BipolarCorrection), Some(Choice::Applied));

    // The text, without its Note (which may list the reference's advice about bipolar correction).
    let text = |records: &[RunRecord]| {
        let md = methods_for_dataset(&c, &merge(records), "qsmxt").to_markdown();
        md.split("## Note").next().unwrap_or_default().to_string()
    };
    let single = text(std::slice::from_ref(&one));
    for absent in ["Phase offset removal", "phase offset removal", "weighted average", "ipolar"] {
        assert!(!single.contains(absent), "{absent}: {single}");
    }
    let two_echoes = text(std::slice::from_ref(&two));
    assert!(two_echoes.contains("Phase offset removal was performed using MCPC-3D-S") && !two_echoes.contains("ipolar"), "{two_echoes}");
    let all = text(std::slice::from_ref(&three));
    assert!(all.contains("Phase offset removal (Eckstein et al., 2018) and bipolar gradient correction (Eckstein, 2021) were applied."), "{all}");
    let mixed = text(&[three, two, one]);
    assert!(mixed.contains("For multi-echo data, phase offset removal was performed using MCPC-3D-S"), "{mixed}");
    assert!(mixed.contains("For data with three or more echoes, bipolar gradient correction"), "{mixed}");
    assert!(mixed.contains("For multi-echo data, the B0 field map was estimated as a weighted average"), "{mixed}");

    // The plan's text, before the run, for a scan of one echo and of two.
    let planned = |n: usize| {
        let (mut facts, _) = phantom();
        facts.n_echoes = n;
        facts.echo_times.truncate(n);
        methods_structured(&c, &crate::plan::plan(&c, &facts), "qsmxt").to_markdown()
    };
    let (one, two) = (planned(1), planned(2));
    assert!(!one.contains("hase offset removal") && !one.contains("weighted average"), "{one}");
    assert!(one.split("## Note").next().is_some_and(|t| !t.contains("ipolar")), "{one}");
    assert!(two.split("## Note").next().is_some_and(|t| t.contains("Phase offset removal was performed") && !t.contains("ipolar")), "{two}");
}

/// A single-echo run whose field map was cached before the echo decisions were recorded gets
/// them in its record when the cached step is reused, so the dataset's text leaves out what one
/// echo does not do; so does a two-echo run with bipolar correction on.
#[test]
fn a_cached_field_map_without_echo_decisions_gets_them() {
    let mut c = config();
    c.field_mapping.phase_offset_removal = true;
    c.field_mapping.bipolar_correction = true;
    c.bg_removal.offset_order = Some(0);
    for (n, topic, choice) in [(1, Topic::EchoCombination, Choice::NotApplied), (2, Topic::BipolarCorrection, Choice::NotApplied)] {
        let (mut facts, mut store) = phantom();
        facts.n_echoes = n;
        facts.echo_times.truncate(n);
        run_recorded(&c, &facts, &mut store);
        // As an earlier version left it: the field map's decisions without the echo ones.
        let mut recorded = store.recorded();
        if let Some(d) = recorded.decisions.get_mut("unwrap") {
            d.retain(|d| d.topic != topic);
        }
        store.restore(recorded);
        let (_, record) = run_recorded(&c, &facts, &mut store);
        let unwrap = record.step("unwrap").unwrap();
        assert_eq!(unwrap.state, StepState::Cached, "{n} echoes");
        assert_eq!(unwrap.decision(topic).map(|d| d.choice), Some(choice), "{n} echoes");
    }
}
