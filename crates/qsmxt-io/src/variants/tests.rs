use super::*;

fn rts() -> PipelineConfig {
    let mut c = PipelineConfig::default();
    c.inversion.algorithm = qsmxt_engine::enums::QsmAlgorithm::Rts;
    c
}

/// A new name is claimed and indexed; the same settings again are fine; other settings are refused
/// with what differs, before anything is written, and `--replace` empties it (keeping the log of
/// the invocation that replaces it).
#[test]
fn a_name_keeps_its_results_unless_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let v = Variant::new("RTS, PDF").unwrap();
    assert_eq!(v.slug, "rts-pdf");
    let vdir = claim(base, &v, &rts(), false).unwrap();
    assert_eq!(vdir, base.join("derivatives/qsmxt-variants/rts-pdf"));
    assert_eq!(read(&vdir).unwrap().status, "running");
    let index = fs_err::read_to_string(container(base).join(INDEX)).unwrap();
    assert!(index.lines().nth(1).unwrap().starts_with("rts-pdf\tRTS, PDF\t"), "{index}");
    assert_eq!(claim(base, &v, &rts(), false).unwrap(), vdir, "the same settings take it again");

    fs_err::write(vdir.join("pipeline_config.toml"), rts().to_toml().unwrap()).unwrap();
    fs_err::write(vdir.join("qsmxt.log"), "log").unwrap();
    fs_err::create_dir_all(vdir.join("sub-1/anat")).unwrap();
    let other = PipelineConfig::default();
    let e = claim(base, &v, &other, false).unwrap_err().to_string();
    assert!(e.contains("Variant 'rts-pdf' holds results made with other settings") && e.contains("RTS") && e.contains("--replace"), "{e}");
    assert!(check(base, &v, &other, false).is_err(), "a dry run refuses it too");
    assert!(vdir.join("sub-1").exists(), "nothing removed by a refusal");

    claim(base, &v, &other, true).unwrap();
    assert!(!vdir.join("sub-1").exists() && vdir.join("qsmxt.log").exists());
    assert_eq!(read(&vdir).unwrap().config_hash, qsmxt_engine::cache::config_hash(&other));

    finish(base, &v, 2, 1).unwrap();
    let r = read(&vdir).unwrap();
    assert_eq!((r.runs_ok, r.runs_failed, r.status.as_str()), (2, 1, "failed: 1 run(s)"));
    assert!(Variant::new("steps").is_err(), "the container's own folders are not variants");
}

/// `keep` moves `derivatives/qsmxt/` into the container and rewrites the state files' output paths;
/// `remove` takes a variant out of the folder and the index.
#[test]
fn keep_moves_results_and_rewrites_their_paths_and_rm_removes_them() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let qsmxt = base.join("derivatives/qsmxt");
    fs_err::create_dir_all(qsmxt.join("workflow/sub-1")).unwrap();
    fs_err::write(qsmxt.join("pipeline_config.toml"), rts().to_toml().unwrap()).unwrap();
    fs_err::write(qsmxt.join("dataset_description.json"), r#"{"GeneratedBy":[{"Name":"qsmxt"}]}"#).unwrap();
    let state = serde_json::json!({ "completed_steps": { "invert": { "outputs": [
        qsmxt.join("workflow/sub-1/invert/chi.nii").display().to_string(), "/elsewhere/x.nii",
        base.join("derivatives/qsmxt-variants/steps/a.nii").display().to_string(),
    ] } } });
    fs_err::write(qsmxt.join("workflow/sub-1/.pipeline_state.json"), state.to_string()).unwrap();

    let v = Variant::new("first").unwrap();
    let r = keep(base, &v).unwrap();
    assert_eq!((r.slug.as_str(), r.config_hash), ("first", qsmxt_engine::cache::config_hash(&rts())));
    assert!(!qsmxt.exists());
    let to = v.dir(base);
    let text = fs_err::read_to_string(to.join("workflow/sub-1/.pipeline_state.json")).unwrap();
    assert!(text.contains(&to.join("workflow/sub-1/invert/chi.nii").display().to_string()), "{text}");
    assert!(text.contains("/elsewhere/x.nii"), "other paths are left alone: {text}");
    assert!(text.contains(&container(base).join("steps/a.nii").display().to_string()), "whole components only: {text}");
    let desc: serde_json::Value = serde_json::from_str(&fs_err::read_to_string(to.join("dataset_description.json")).unwrap()).unwrap();
    assert_eq!(desc["QSMxTVariant"]["slug"], "first");
    assert!(keep(base, &v).is_err(), "nothing left to keep");
    assert_eq!(list(base).len(), 1);

    assert_eq!(remove(base, "first", true).unwrap(), to);
    assert!(to.exists(), "--dry removes nothing");
    remove(base, "first", false).unwrap();
    assert!(!to.exists() && list(base).is_empty());
    assert_eq!(fs_err::read_to_string(container(base).join(INDEX)).unwrap().lines().count(), 1);
    assert!(remove(base, "first", false).is_err());
}

/// What a front end asks about: other settings under the name (with what differs), and the next
/// free "<name> (n)".
#[test]
fn a_conflict_names_what_differs_and_the_next_free_name() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let v = Variant::new("Mine").unwrap();
    assert_eq!(conflict(base, &v, &rts()), None, "a new name");
    let vdir = claim(base, &v, &rts(), false).unwrap();
    fs_err::write(vdir.join("pipeline_config.toml"), rts().to_toml().unwrap()).unwrap();
    assert_eq!(conflict(base, &v, &rts()), None, "the same settings");
    assert!(conflict(base, &v, &PipelineConfig::default()).unwrap().contains("RTS"));
    assert_eq!(next_free(base, "Mine").unwrap().name, "Mine (2)");
    let mut two = next_free(base, "Mine").unwrap();
    two.from_pipeline = Some("Mine".into());
    claim(base, &two, &rts(), false).unwrap();
    assert_eq!(read(&two.dir(base)).unwrap().pipeline.as_deref(), Some("Mine"));
    assert_eq!(next_free(base, "Mine").unwrap().name, "Mine (3)");
}

/// `rename` refuses a variant being run, one recorded as running (unless forced), a taken name and
/// a reserved one; otherwise it moves the folder and renames the variant in its records, its state
/// files' paths into its own folder (not the step store's), the index and the sweeps' records, and
/// lists the comparisons that still name it. `--dry` changes nothing.
#[test]
fn a_rename_moves_the_variant_and_updates_what_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let c = container(base);
    let v = Variant::new("RTS").unwrap();
    let vdir = claim(base, &v, &rts(), false).unwrap();
    let e = rename(base, "RTS", "TV", true, false).unwrap_err().to_string();
    assert!(e.contains("is being run"), "a live run is refused even with --force: {e}");
    finish(base, &v, 1, 0).unwrap();

    fs_err::write(vdir.join("dataset_description.json"), r#"{"Name":"x","GeneratedBy":[{"Name":"QSMxT"}]}"#).unwrap();
    describe(&vdir, &v, &rts()).unwrap();
    fs_err::create_dir_all(vdir.join("workflow/sub-1")).unwrap();
    let stored = c.join("steps/sub-1/mask/abc/mask.nii").display().to_string();
    let own = vdir.join("sub-1/anat/sub-1_Chimap.nii").display().to_string();
    let state = serde_json::json!({ "completed_steps": { "mask": { "outputs": [stored, own] } } });
    fs_err::write(vdir.join("workflow/sub-1/.pipeline_state.json"), state.to_string()).unwrap();
    fs_err::create_dir_all(c.join("sweeps/s")).unwrap();
    fs_err::write(c.join("sweeps/s/variants.tsv"), "variant\tconfig_hash\taxis_values\tstatus\nrts\th\t{}\trun\nrts-2\t\t\tduplicate of rts\n").unwrap();
    fs_err::write(c.join("sweeps/s/methods.md"), "Run once: `rts-2` (as `rts`).\n").unwrap();
    fs_err::create_dir_all(c.join("compare")).unwrap();
    fs_err::write(c.join("compare/desc-variants_summary.tsv"), "slug\tname\nrts\tRTS\n").unwrap();

    let dry = rename(base, "rts", "Total variation", false, true).unwrap();
    assert!(dry.moved && vdir.exists() && read(&vdir).unwrap().name == "RTS", "--dry changes nothing");
    assert!(dry.updated.contains(&PathBuf::from("total-variation/workflow/sub-1/.pipeline_state.json")), "{:?}", dry.updated);

    let r = rename(base, "rts", "Total variation", false, false).unwrap();
    let to = c.join("total-variation");
    assert!(!vdir.exists() && to.is_dir());
    assert_eq!(r.stale_comparisons, vec![PathBuf::from("compare")]);
    let record = read(&to).unwrap();
    assert_eq!((record.slug.as_str(), record.name.as_str()), ("total-variation", "Total variation"));
    let text = fs_err::read_to_string(to.join("workflow/sub-1/.pipeline_state.json")).unwrap();
    assert!(text.contains(&to.join("sub-1/anat/sub-1_Chimap.nii").display().to_string()) && text.contains(&stored), "{text}");
    let desc: serde_json::Value = serde_json::from_str(&fs_err::read_to_string(to.join("dataset_description.json")).unwrap()).unwrap();
    assert_eq!(desc["QSMxTVariant"]["slug"], "total-variation");
    assert_eq!(desc["QSMxTVariant"]["config_hash"], qsmxt_engine::cache::config_hash(&rts()).as_str());
    assert_eq!(desc["GeneratedBy"][0]["Description"], "QSMxT variant 'Total variation'");
    let index = fs_err::read_to_string(c.join(INDEX)).unwrap();
    assert!(index.lines().nth(1).unwrap().starts_with("total-variation\tTotal variation\t"), "{index}");
    let sweep = fs_err::read_to_string(c.join("sweeps/s/variants.tsv")).unwrap();
    assert!(sweep.contains("\ntotal-variation\th\t") && sweep.contains("duplicate of total-variation"), "{sweep}");
    assert!(fs_err::read_to_string(c.join("sweeps/s/methods.md")).unwrap().contains("(as `total-variation`)"));

    let other = Variant::new("Other").unwrap();
    claim(base, &other, &rts(), false).unwrap();
    finish(base, &other, 1, 0).unwrap();
    assert!(rename(base, "total-variation", "Other", false, false).unwrap_err().to_string().contains("already exists"));
    assert!(rename(base, "total-variation", "steps", false, false).is_err(), "a reserved name");
    assert!(rename(base, "nothing", "x", false, false).unwrap_err().to_string().contains("No variant"));
    let mut running = read(&to).unwrap();
    running.status = "running".into();
    write(&to, &running).unwrap();
    assert!(rename(base, "total-variation", "TV", false, false).unwrap_err().to_string().contains("--force"));
    let same_slug = rename(base, "total-variation", "Total Variation", true, false).unwrap();
    assert!(!same_slug.moved && read(&to).unwrap().name == "Total Variation", "a new name with the same slug only renames");
}

/// `remove_runs` takes one run out of a variant: its published files (sidecars too), its workflow
/// folder but not another run's inside it, its status entries and its count, and the step-store
/// folders only it used; the other run keeps all of its. A run it does not hold, and a variant
/// being run, are refused.
#[test]
fn a_run_is_removed_with_its_records_and_only_its_steps() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let v = Variant::new("v").unwrap();
    let vdir = claim(base, &v, &rts(), false).unwrap();
    assert!(remove_runs(&vdir, &["sub-1_MEGRE".into()], false).is_err(), "refused while it is being run");
    finish(base, &v, 2, 0).unwrap();
    let steps = container(base).join("steps/sub-1/invert");
    let file = |p: &std::path::Path| {
        fs_err::create_dir_all(p.parent().unwrap()).unwrap();
        fs_err::write(p, "x").unwrap();
        p.display().to_string()
    };
    let run = |key: &str, wf: &str, anat: &str, step: &str| {
        let outputs = [file(&vdir.join(format!("sub-1/anat/{anat}_Chimap.nii"))), file(&vdir.join(format!("{wf}/invert/chi.nii"))),
                       file(&steps.join(step).join("chi.nii"))];
        file(&vdir.join(format!("sub-1/anat/{anat}_Chimap.json")));
        let state = serde_json::json!({ "version": "x", "config_hash": "h", "run_key": key, "status": "complete",
            "completed_steps": { "invert": { "outputs": outputs } } });
        fs_err::write(vdir.join(wf).join(".pipeline_state.json"), state.to_string()).unwrap();
    };
    run("sub-1_MEGRE", "workflow/sub-1", "sub-1", "ka");
    run("sub-1_acq-b_MEGRE", "workflow/sub-1/acq-b", "sub-1_acq-b", "kb");
    let status = vdir.join(crate::status::DIR).join("r1.json");
    fs_err::create_dir_all(status.parent().unwrap()).unwrap();
    fs_err::write(&status, serde_json::json!({ "protocol": 1, "run_id": "r1", "pid": 1, "host": "elsewhere", "started": 0.0,
        "heartbeat": 0.0, "state": "done", "runs": { "sub-1_MEGRE": { "state": "done" }, "sub-1_acq-b_MEGRE": { "state": "done" } } }).to_string()).unwrap();

    assert!(remove_runs(&vdir, &["sub-2_MEGRE".into()], false).is_err(), "no such run");
    let dry = remove_runs(&vdir, &["sub-1_MEGRE".into()], true).unwrap();
    assert!(!dry.removed.is_empty() && vdir.join("sub-1/anat/sub-1_Chimap.nii").exists(), "--dry removes nothing");
    let r = remove_runs(&vdir, &["sub-1_MEGRE".into()], false).unwrap();
    for gone in ["sub-1/anat/sub-1_Chimap.nii", "sub-1/anat/sub-1_Chimap.json", "workflow/sub-1/invert", "workflow/sub-1/.pipeline_state.json"] {
        assert!(!vdir.join(gone).exists(), "{gone} is still there");
    }
    for kept in ["sub-1/anat/sub-1_acq-b_Chimap.nii", "sub-1/anat/sub-1_acq-b_Chimap.json", "workflow/sub-1/acq-b/invert/chi.nii"] {
        assert!(vdir.join(kept).exists(), "{kept} went too");
    }
    assert_eq!(r.steps_freed, [steps.join("ka")]);
    assert!(steps.join("kb/chi.nii").exists(), "the other run's step stays");
    let left: serde_json::Value = serde_json::from_str(&fs_err::read_to_string(&status).unwrap()).unwrap();
    assert_eq!(left["runs"].as_object().unwrap().keys().collect::<Vec<_>>(), ["sub-1_acq-b_MEGRE"]);
    assert_eq!(read(&vdir).unwrap().runs_ok, 1);
    assert!(fs_err::read_to_string(container(base).join(INDEX)).unwrap().lines().nth(1).unwrap().contains("\t1\t0\t"));
    // The last run goes with its status file.
    remove_runs(&vdir, &["sub-1_acq-b_MEGRE".into()], false).unwrap();
    assert!(!status.exists() && !vdir.join("workflow/sub-1/acq-b").exists() && !steps.join("kb").exists());
}
