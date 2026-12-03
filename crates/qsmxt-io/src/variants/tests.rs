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
