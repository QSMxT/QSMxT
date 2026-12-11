use super::*;

/// A file on disk is described as the run described it when it wrote it: the item whose BIDS
/// name it carries.
#[test]
fn files_on_disk_are_classified_as_qsmxt_names_them() {
    let c = |name: &str, step| classify(Path::new(name), step);
    let chi = c("/d/derivatives/qsmxt/sub-1/anat/sub-1_Chimap.nii.gz", Some("reference"));
    assert_eq!((chi.kind, chi.label.as_str(), chi.units.as_deref(), chi.published), (OutputKind::Chi, "Susceptibility", Some("ppm"), true));
    let raw = c("/d/derivatives/qsmxt/workflow/sub-1/invert/sub-1_desc-unreferenced_Chimap.nii", Some("invert-reliable"));
    assert_eq!(raw.kind, OutputKind::Chi);
    assert!(raw.label.ends_with("(reliable pass)") && !raw.published, "{raw:?}");
    let phase = c("/d/w/sub-1_echo-2_part-phase_MEGRE.nii", Some("scale_phase"));
    assert_eq!((phase.kind, phase.echo), (OutputKind::Phase, Some(2)));
    assert_eq!(c("/d/w/sub-1_desc-field_mask.nii", None).label, "Field mask");
    assert_eq!(c("/d/w/sub-1_whatever.nii", None).kind, OutputKind::Other);
}

/// Items that share a BIDS name are told apart by the file's echo and the step that wrote it (or,
/// without a record, its workflow folder): a normal run's local field and unreferenced map are
/// the per-pass items, a per-echo run's carry their echo, and only the two-pass step's map is the
/// combined one.
#[test]
fn items_sharing_a_name_are_told_apart_by_echo_and_step() {
    let w = "/d/derivatives/qsmxt/workflow/sub-1";
    let label = |file: &str, step: Option<&str>| classify(Path::new(&format!("{w}/{file}")), step).label;
    // A normal run.
    assert_eq!(label("bgremove/sub-1_localfield.nii", Some("bgremove")), "Local field");
    assert_eq!(label("bgremove/sub-1_bgmask.nii", Some("bgremove")), "Local field mask");
    assert_eq!(label("invert/sub-1_desc-unreferenced_Chimap.nii", Some("invert")), "Unreferenced susceptibility");
    assert_eq!(label("unwrap/sub-1_desc-totalppm_fieldmap.nii", Some("unwrap")), "Total field");
    // A per-echo run.
    assert_eq!(label("bgremove/sub-1_echo-2_localfield.nii", Some("bgremove")), "Echo local field");
    assert_eq!(label("bgremove/sub-1_echo-2_bgmask.nii", Some("bgremove")), "Echo local field mask");
    assert_eq!(label("invert/sub-1_echo-2_desc-unreferenced_Chimap.nii", Some("invert")), "Echo unreferenced susceptibility");
    assert_eq!(label("unwrap/sub-1_echo-2_desc-totalppm_fieldmap.nii", Some("unwrap")), "Echo field");
    // A two-pass run.
    assert_eq!(label("bgremove-reliable/sub-1_localfield.nii", Some("bgremove-reliable")), "Local field (reliable pass)");
    assert_eq!(label("invert-reliable/sub-1_desc-unreferenced_Chimap.nii", Some("invert-reliable")),
               "Unreferenced susceptibility (reliable pass)");
    assert_eq!(label("twopass/sub-1_desc-unreferenced_Chimap.nii", Some("twopass")), "Combined unreferenced susceptibility");
    // Without a record, the workflow folder says which step wrote it.
    assert_eq!(label("twopass/sub-1_desc-unreferenced_Chimap.nii", None), "Combined unreferenced susceptibility");
    assert_eq!(label("invert/sub-1_desc-unreferenced_Chimap.nii", None), "Unreferenced susceptibility");
}

/// A per-coil run's echo images are told apart: the coil combination's published combined echoes
/// from the working echoes it also writes (both `part-phase`), phase scaling's per-coil phase by
/// its coil, and an input by its `coil-` entity.
#[test]
fn a_per_coil_runs_echo_images_carry_their_coil_and_what_they_are() {
    let d = "/d/derivatives/qsmxt";
    let c = |name: &str, step| classify(Path::new(&format!("{d}/{name}")), step);
    let combined = c("sub-1/anat/sub-1_rec-mcpc3ds_echo-3_part-phase_MEGRE.nii", Some("combine_coils"));
    assert_eq!((combined.label.as_str(), combined.echo, combined.coil, combined.published), ("Coil-combined phase", Some(3), None, true));
    assert_eq!(c("sub-1/anat/sub-1_rec-mcpc3ds_echo-3_part-mag_MEGRE.nii", Some("combine_coils")).label, "Coil-combined magnitude");
    let working = c("workflow/sub-1_rec-uncombined_MEGRE/scale_phase/sub-1_rec-uncombined_echo-3_part-phase_desc-scaled_MEGRE.nii", Some("combine_coils"));
    assert_eq!((working.label.as_str(), working.echo, working.coil), ("Phase", Some(3), None));
    let coil = c("workflow/sub-1_rec-uncombined_MEGRE/scale_phase/sub-1_rec-uncombined_echo-2_part-phase_desc-coil2_MEGRE.nii", Some("scale_phase"));
    assert_eq!((coil.label.as_str(), coil.echo, coil.coil), ("Coil phase", Some(2), Some(2)));
    let acquired = c("workflow/sub-1/combine_coils/sub-1_echo-2_part-mag_desc-acquiredgrid_MEGRE.nii", Some("combine_coils"));
    assert_eq!(acquired.label, "Coil-combined magnitude (acquired grid)");
    let input = classify(Path::new("/d/sub-1/anat/sub-1_rec-uncombined_coil-02_echo-1_part-phase_MEGRE.nii.gz"), None);
    assert_eq!((input.echo, input.coil), (Some(1), Some(2)));
}

/// A dataset's reconstructions: the plain results and a variant, named, kinded and with their
/// runs' status; and a reconstruction's runs with their steps and outputs as data paths.
#[test]
fn a_datasets_results_are_listed_with_names_kinds_and_runs() {
    let root = tempfile::tempdir().unwrap();
    let ds = root.path().join("ds");
    let plain = ds.join("derivatives/qsmxt");
    let variant = ds.join("derivatives/qsmxt-variants/sti-suite-star");
    for (folder, status) in [(&plain, "complete"), (&variant, "pending")] {
        let run = folder.join("workflow/sub-1");
        std::fs::create_dir_all(run.join("invert")).unwrap();
        let chi = run.join("invert/sub-1_desc-unreferenced_Chimap.nii");
        std::fs::write(&chi, b"x").unwrap();
        std::fs::write(run.join("invert/provenance.json"), r#"{"duration_secs": 2.5}"#).unwrap();
        std::fs::write(run.join(".pipeline_state.json"), serde_json::json!({
            "version": "x", "config_hash": "h", "run_key": "sub-1_MEGRE", "status": status,
            "completed_steps": {"invert": {"outputs": [chi]}},
        }).to_string()).unwrap();
    }
    std::fs::write(variant.join("variant.json"), serde_json::json!({
        "slug": "sti-suite-star", "name": "sti-suite-star", "config_hash": "h", "base_pipeline": "sti-suite-star", "status": "running", "runs_ok": 0, "runs_failed": 0, "created": "2026-12-04T08:00:00+10:00",
    }).to_string()).unwrap();
    std::fs::write(plain.join("methods.md"), format!("{}\ntext", crate::dataset::PROVISIONAL)).unwrap();
    std::fs::write(plain.join("pipeline_config.toml"), qsmxt_engine::PipelineConfig::default().to_toml().unwrap()).unwrap();
    let r = Root(root.path().to_path_buf());
    let list = list(&r, &DataPath::new("ds").unwrap(), &|_| false);
    let names: Vec<(&str, ReconKind)> = list.reconstructions.iter().map(|x| (x.name.as_str(), x.kind)).collect();
    assert_eq!(names, [("QSMxT defaults", ReconKind::Unnamed), ("STI Suite · STAR-QSM", ReconKind::Toolbox)]);
    let (p, v) = (&list.reconstructions[0], &list.reconstructions[1]);
    assert_eq!(p.folder.as_str(), "ds/derivatives/qsmxt");
    assert_eq!(p.status.state, qsmxt_protocol::FolderState::Done);
    assert!(p.methods.as_ref().is_some_and(|m| m.provisional));
    assert_eq!(p.seconds, 2.5);
    assert_eq!(v.status.state, qsmxt_protocol::FolderState::Interrupted);
    let d = detail(&r, &p.folder, None, &|_| false).unwrap();
    let run = &d.runs[0];
    assert_eq!((run.key.as_str(), run.entities.subject.as_str(), run.state), ("sub-1_MEGRE", "1", RunState::Done));
    assert_eq!(run.outputs[0].path, "ds/derivatives/qsmxt/workflow/sub-1/invert/sub-1_desc-unreferenced_Chimap.nii");
    assert_eq!((run.steps[0].step.as_str(), run.steps[0].short.name.as_str()), ("invert", "Inversion"));
    let vs = variants(&r, &DataPath::new("ds").unwrap(), &|_| false);
    assert_eq!((vs[0].slug.as_str(), vs[0].folder.as_str()), ("sti-suite-star", "ds/derivatives/qsmxt-variants/sti-suite-star"));
}

/// The plain results are called "QSMxT defaults" only when they were made with QSMxT's defaults:
/// with any setting changed they are "QSMxT (custom settings)", and with no settings file to tell,
/// "QSMxT results".
#[test]
fn the_plain_results_are_named_by_their_settings() {
    let root = tempfile::tempdir().unwrap();
    let plain = root.path().join("ds/derivatives/qsmxt");
    std::fs::create_dir_all(plain.join("workflow/sub-1")).unwrap();
    let r = Root(root.path().to_path_buf());
    let name = || list(&r, &DataPath::new("ds").unwrap(), &|_| false).reconstructions[0].name.clone();
    assert_eq!(name(), "QSMxT results");
    let mut config = qsmxt_engine::PipelineConfig::default();
    std::fs::write(plain.join("pipeline_config.toml"), config.to_toml().unwrap()).unwrap();
    assert_eq!(name(), "QSMxT defaults");
    config.bg_removal.algorithm = qsmxt_engine::enums::BfAlgorithm::Pdf;
    std::fs::write(plain.join("pipeline_config.toml"), config.to_toml().unwrap()).unwrap();
    assert_eq!(name(), "QSMxT (custom settings)");
}
