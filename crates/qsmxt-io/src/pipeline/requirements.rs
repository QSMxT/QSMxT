//! What each enabled output needs from a run's data: the engine's rules (re-exported), applied
//! to the runs discovered in a BIDS directory.

use crate::bids::discovery::QsmRun;
use qsmxt_engine::PipelineConfig;

use qsmxt_engine::requirements::*;
use qsmxt_engine::scan::ScanFacts;

/// `config` for `run`: a pipeline chosen on the command line (`--pipeline`, applied before any scan
/// was read) completed with the scan's facts ([`qsmxt_engine::pipelines::on_scan`]), with the
/// changes it made, for the log. Unchanged when no pipeline was chosen.
pub fn run_config(run: &QsmRun, config: &PipelineConfig) -> crate::Result<(PipelineConfig, Vec<qsmxt_engine::pipelines::Change>)> {
    let facts = scan_facts(run, config);
    qsmxt_engine::pipelines::on_scan(config, &qsmxt_engine::schema::ViewFacts::from(&facts))
        .map_err(crate::error::QsmxtError::Config)
}

/// What the scan's acquisition requires of `config` (bipolar correction for a bipolar readout,
/// [`qsmxt_engine::normalise::scan_adjustments`]) and what `auto` makes of the single-echo
/// phase-offset settings, made in place. Returns a message for each change, for the log.
pub fn adjust_to_scan(config: &mut PipelineConfig, facts: &ScanFacts) -> Vec<String> {
    let mut said: Vec<String> = qsmxt_engine::normalise::scan_adjustments(config, facts.readout_polarity, Some(facts.n_echoes))
        .into_iter().map(|a| a.message).collect();
    said.extend(qsmxt_engine::normalise::single_echo_offsets(config, Some(facts.n_echoes)));
    said
}

/// `config` as a run on a scan with `facts` took it ([`crate::pipeline::runner::planned`]), for
/// a run that is done, whose record keeps its scan's facts. A pipeline that cannot be completed
/// on them stays as given.
pub fn completed_on(config: &PipelineConfig, facts: &ScanFacts) -> PipelineConfig {
    let mut completed = qsmxt_engine::pipelines::on_scan(config, &qsmxt_engine::schema::ViewFacts::from(facts))
        .map_or_else(|_| config.clone(), |(c, _)| c);
    adjust_to_scan(&mut completed, facts);
    completed
}

/// The config the runs will run, for text about them all (the dry run's methods, graph and
/// settings): each run's [`run_config`] when they all agree, else `config` as given. A run whose
/// config cannot be completed is logged here; the run itself reports the error when it starts.
pub fn planned_config(config: &PipelineConfig, runs: &[QsmRun]) -> PipelineConfig {
    let completed: Vec<PipelineConfig> = runs.iter().filter_map(|r| match run_config(r, config) {
        Ok((c, _)) => Some(c),
        Err(e) => {
            log::warn!("{}: {e}", r.key);
            None
        }
    }).collect();
    let same = |a: &PipelineConfig, b: &PipelineConfig| serde_json::to_value(a).ok() == serde_json::to_value(b).ok();
    match completed.first() {
        Some(first) if completed.len() == runs.len() && completed.iter().all(|c| same(c, first)) => first.clone(),
        _ => config.clone(),
    }
}

/// How the run's phase is converted to ppm, for the run listing: the centre frequency when its
/// sidecar gives `ImagingFrequency` (`, ppm from ImagingFrequency 123.200 MHz = 2.894 T`), else
/// a note that the nominal field strength is used.
pub fn centre_frequency_note(run: &QsmRun) -> String {
    let f = run.echoes.first()
        .and_then(|e| crate::bids::sidecar::read_sidecar(&e.phase_json).ok())
        .and_then(|sc| sc.imaging_frequency)
        .filter(|f| f.is_finite() && *f > 0.0);
    match f {
        Some(f) => format!(", ppm from ImagingFrequency {f:.3} MHz = {:.4} T",
            qsmxt_engine::scan::working_field_strength(run.magnetic_field_strength, Some(f))),
        None => ", no ImagingFrequency: ppm from the nominal field".to_string(),
    }
}

/// The facts about one run that decide what it can produce. Built from the discovered run; the
/// bring-your-own derivatives the config names are looked up here, not per stage.
pub fn scan_facts(run: &QsmRun, config: &PipelineConfig) -> ScanFacts {
    use crate::pipeline::runner::find_custom_derivative as find;
    let s = &config.separation;
    let found = |tool: Option<&str>, glob: &str, exclude: &[&str]| {
        tool.and_then(|t| find(run, t, glob, exclude)).is_some()
    };
    // The first echo's sidecar (already read once by discovery, so it parses).
    let sidecar = run.echoes.first().and_then(|e| crate::bids::sidecar::read_sidecar(&e.phase_json).ok());
    let imaging_frequency = sidecar.as_ref().and_then(|sc| sc.imaging_frequency).filter(|f| f.is_finite() && *f > 0.0);
    ScanFacts {
        dims: run.dims,
        voxel_size: None,
        // The header alone; a header that cannot be read is left to the run, which says why.
        affine: run.echoes.first().and_then(|e| crate::nifti::geometry::read_grid(&e.phase_nifti).ok()).map(|g| g.affine),
        n_echoes: run.echoes.len(),
        echo_times: run.echo_times.clone(),
        echo_numbers: if crate::bids::discovery::echoes_reordered(&run.echoes) {
            run.echoes.iter().map(|e| e.echo_number).collect()
        } else {
            Vec::new()
        },
        has_magnitude: run.has_magnitude,
        magnitude_unused: run.magnitude_unused.clone(),
        n_coils: run.coils.as_ref().map_or(1, |c| c.len()),
        real_imaginary: run.echoes.first().is_some_and(|e| e.imaginary_nifti.is_some()),
        field_strength: qsmxt_engine::scan::working_field_strength(run.magnetic_field_strength, imaging_frequency),
        nominal_field_strength: imaging_frequency.map(|_| run.magnetic_field_strength),
        imaging_frequency,
        b0_dir: run.b0_dir,
        mese_echo_times: run.mese.as_ref().map(|m| m.echo_times.clone()),
        custom_mask: config.masking.custom_mask_tool.as_deref()
            .and_then(|tool| crate::pipeline::runner::find_custom_mask(run, tool)).is_some(),
        custom_dseg: found(config.segmentation.custom_dseg_tool.as_deref(), "*_dseg.nii*", &[]),
        custom_qsm: found(s.custom_qsm_tool.as_deref(), "*_Chimap.nii*", &["desc-"]),
        custom_r2: found(s.custom_r2_tool.as_deref(), "*_R2map.nii*", &[]),
        custom_r2prime: found(s.custom_r2prime_tool.as_deref(), "*_R2primemap.nii*", &[]),
        sourced: crate::sources::sourced_items(run, config),
        manufacturer: sidecar.as_ref().and_then(|sc| sc.manufacturer.clone()),
        readout_polarity: sidecar.and_then(|sc| sc.readout_polarity),
        // Read from the phase by the run's load step.
        phase_in_radians: None,
    }
}

/// Check every run before any is processed. Warnings are logged; errors, all of them at once,
/// fail the command.
pub fn check_runs(runs: &[QsmRun], config: &PipelineConfig) -> crate::Result<()> {
    // The results sets a set builds on, each run's found through the step store, before the
    // outputs are checked (what they give decides what the run can make).
    let missing: Vec<String> = runs.iter().filter_map(|r| crate::sources::check(r, config).map(|e| format!("{}: {e}", r.key))).collect();
    if !missing.is_empty() {
        return Err(crate::error::QsmxtError::Config(missing.join("\n")));
    }
    // Each run's configuration as its scan completes it, which is what the run takes. One that
    // cannot be completed is checked as given; the run reports why when it starts.
    let mut check = Check::default();
    for run in runs {
        match crate::pipeline::runner::planned(run, config, false) {
            Ok((completed, facts, _)) => check_scan(&run.key.to_string(), &facts, &completed, &mut check),
            Err(_) => check_scan(&run.key.to_string(), &scan_facts(run, config), config, &mut check),
        }
    }
    Ok(check.finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bids::discovery::{EchoFiles, QsmRun};
    use crate::bids::entities::AcquisitionKey;
    use std::path::PathBuf;

    fn run(echo_times: &[f64], has_magnitude: bool) -> QsmRun {
        QsmRun {
            key: AcquisitionKey {
                subject: "01".into(), session: None, acquisition: None, reconstruction: None,
                inversion: None, run: None, suffix: "MEGRE".into(),
            },
            coils: None,
            echoes: (1..=echo_times.len()).map(|n| EchoFiles {
                echo_number: n as u32,
                phase_json: PathBuf::from("p.json"),
                phase_nifti: PathBuf::from("/nonexistent/sub-01/anat/p.nii"),
                imaginary_nifti: None,
                magnitude_json: None,
                magnitude_nifti: None,
            }).collect(),
            magnetic_field_strength: 3.0,
            echo_times: echo_times.to_vec(),
            b0_dir: None,
            dims: (4, 4, 4),
            has_magnitude,
            magnitude_reorientation: None, magnitude_unused: None,
            mese: None,
        }
    }

    #[test]
    fn check_runs_reports_every_problem_at_once() {
        let mut c = PipelineConfig::default();
        c.pipeline.do_swi = true;
        c.pipeline.do_r2starmap = true;
        let err = check_runs(&[run(&[0.005, 0.010], false)], &c).unwrap_err().to_string();
        assert!(err.contains("sub-01") && err.contains("--do-swi") && err.contains("--do-r2starmap"), "{err}");
        assert!(check_runs(&[run(&[0.005, 0.010, 0.015, 0.020], true)], &c).is_ok());
    }

    /// A bipolar readout turns bipolar correction on in the run, and MEDI's bipolar fit refuses
    /// uneven echoes: the check sees the configuration the run will take.
    #[test]
    fn the_check_sees_the_configuration_the_scan_completes() {
        let dir = tempfile::tempdir().unwrap();
        let json = dir.path().join("p.json");
        fs_err::write(&json, r#"{"EchoTime": 0.004, "MagneticFieldStrength": 3, "ReadoutPolarity": "bipolar"}"#).unwrap();
        let mut r = run(&[0.004, 0.008, 0.014], true);
        r.echoes[0].phase_json = json;
        let mut c = PipelineConfig::default();
        c.field_mapping.b0_estimation = qsmxt_engine::B0Estimation::ComplexFit;
        let err = check_runs(&[r], &c).unwrap_err().to_string();
        assert!(err.contains("--bipolar-correction"), "{err}");
    }

    /// A custom derivative the config names but the dataset does not have is not found.
    #[test]
    fn a_named_custom_derivative_that_is_not_there_is_not_found() {
        let mut c = PipelineConfig::default();
        c.separation.custom_r2_tool = Some("mytool".into());
        let f = scan_facts(&run(&[0.005, 0.010, 0.015], true), &c);
        assert!(!f.custom_r2 && !f.custom_dseg);
        assert_eq!(f.n_coils, 1);
        assert_eq!(f.n_echoes, 3);
    }
}
