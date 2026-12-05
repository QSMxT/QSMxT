//! Wiring of every query method on a small tree: what each answers, its paths as data paths,
//! and its refusals by code.

use super::*;

fn d(p: &str) -> DataPath {
    DataPath::new(p).unwrap()
}

/// A root with a dataset `ds` (one multi-echo run) and its plain results (one run, done).
fn tree() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_multi_echo_bids(&root.path().join("ds"));
    let run = root.path().join("ds/derivatives/qsmxt/workflow/sub-1");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join(".pipeline_state.json"), serde_json::json!({
        "version": "x", "config_hash": "h", "run_key": "sub-1_MEGRE", "status": "complete", "completed_steps": {},
    }).to_string()).unwrap();
    root
}

fn ask(root: &Path, request: Request) -> Result<Reply> {
    let inside = |p: &Path| inside(root, p);
    let ctx = Ctx { root: Root(root.to_path_buf()), guard: Some(&inside), also_alive: &|_| false, library: Some(root.join(".qsmxt/pipelines")) };
    query(&ctx, request)
}

/// The test's guard: the longest existing part of the path, resolved, is under the root.
fn inside(root: &Path, p: &Path) -> bool {
    let root = std::fs::canonicalize(root).unwrap();
    p.ancestors().find(|a| a.exists()).and_then(|a| std::fs::canonicalize(a).ok()).is_some_and(|r| r.starts_with(&root))
}

#[test]
fn results_status_and_variants_are_answered_with_data_paths() {
    let root = tree();
    let Reply::ResultsList(list) = ask(root.path(), Request::ResultsList { dataset: d("ds") }).unwrap() else { panic!() };
    assert_eq!(list.reconstructions.len(), 1);
    let plain = &list.reconstructions[0];
    assert_eq!((plain.folder.as_str(), plain.kind), ("ds/derivatives/qsmxt", ReconKind::Unnamed));
    let Reply::StatusGet(s) = ask(root.path(), Request::StatusGet { folder: plain.folder.clone() }).unwrap() else { panic!() };
    assert_eq!(s.state, qsmxt_protocol::FolderState::Done);
    let Reply::ResultsGet(g) = ask(root.path(), Request::ResultsGet { folder: plain.folder.clone(), runs: None }).unwrap() else { panic!() };
    assert_eq!(g.runs[0].workflow_dir.as_ref().map(DataPath::as_str), Some("ds/derivatives/qsmxt/workflow/sub-1"));
    let Reply::VariantsList(v) = ask(root.path(), Request::VariantsList { dataset: d("ds") }).unwrap() else { panic!() };
    assert!(v.is_empty());
    let e = ask(root.path(), Request::StatusGet { folder: d("nope") }).unwrap_err();
    assert_eq!(e.code(), "not_found");
}

#[cfg(unix)]
#[test]
fn a_path_through_a_link_outside_the_root_is_refused() {
    let root = tree();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("out")).unwrap();
    let e = ask(root.path(), Request::ResultsList { dataset: d("out") }).unwrap_err();
    assert_eq!(e.code(), "outside_root");
}

#[test]
fn pipelines_are_listed_shown_and_compared() {
    let root = tree();
    let Reply::PipelinesList(list) = ask(root.path(), Request::PipelinesList { dataset: Some(d("ds")) }).unwrap() else { panic!() };
    let star = list.iter().find(|p| p.id == "sti-suite-star").unwrap();
    assert_eq!((star.name.as_str(), star.kind), ("STI Suite · STAR-QSM", PipelineKind::Toolbox));
    let name = |n: &str| PipelineRef::Name { name: n.into() };
    let Reply::PipelinesShow(p) = ask(root.path(), Request::PipelinesShow { pipeline: name("sti-suite-star"), dataset: None, run: None }).unwrap() else { panic!() };
    assert_eq!((p.id.as_str(), p.kind, &p.planned_on), ("sti-suite-star", PipelineKind::Toolbox, &PlannedOn::TypicalScan));
    assert!(!p.settings_differing_from_defaults.is_empty() && !p.methods.is_empty());
    let Reply::PipelinesDiff(diff) = ask(root.path(), Request::PipelinesDiff { a: name("qsmxt-defaults"), b: name("sti-suite-star"), dataset: None }).unwrap() else { panic!() };
    assert_eq!(diff, p.settings_differing_from_defaults);
    assert_eq!(ask(root.path(), Request::PipelinesShow { pipeline: name("no-such"), dataset: None, run: None }).unwrap_err().code(), "invalid_params");
}

/// The library a query answers from is the Ctx's (the root's), not the process's own: a pipeline
/// saved there is listed and found by name.
#[test]
fn the_ctx_library_is_listed_and_found() {
    let root = tree();
    let lib = root.path().join(".qsmxt/pipelines");
    qsmxt_io::library::save_in(&lib, "Mine", "", &qsmxt_engine::PipelineConfig::default(), false).unwrap();
    let Reply::PipelinesList(list) = ask(root.path(), Request::PipelinesList { dataset: None }).unwrap() else { panic!() };
    let mine = list.iter().find(|p| p.id == "mine").expect("the root's library is listed");
    assert_eq!((mine.kind, mine.place, mine.path.as_ref().map(|p| p.as_str())),
        (PipelineKind::Saved, Some(PipelinePlace::Library), Some(".qsmxt/pipelines/mine.toml")));
    let Reply::PipelinesShow(p) = ask(root.path(), Request::PipelinesShow { pipeline: PipelineRef::Name { name: "mine".into() }, dataset: None, run: None }).unwrap() else { panic!() };
    assert_eq!(p.kind, PipelineKind::Saved);
}

#[test]
fn a_dataset_and_a_conversion_are_inspected_with_data_paths() {
    let root = tree();
    // A scanner's sidecar fields on the first echo's magnitude.
    for e in std::fs::read_dir(root.path().join("ds/sub-1/anat")).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.ends_with(".json") && name.contains("part-mag") && name.contains("echo-1") {
            let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(e.path()).unwrap()).unwrap();
            v["SeriesDescription"] = "GRE 3D".into();
            v["Manufacturer"] = "Siemens".into();
            v["ManufacturersModelName"] = "Prisma".into();
            std::fs::write(e.path(), v.to_string()).unwrap();
        }
    }
    let Reply::DatasetInspect(report) = ask(root.path(), Request::DatasetInspect { dataset: d("ds") }).unwrap() else { panic!() };
    assert_eq!((report.bids_dir.as_str(), report.qsm_ready), ("ds", true));
    let run = &report.runs[0];
    assert_eq!((run.echoes, run.dims), (3, [run.dims[0], run.dims[1], run.dims[2]]));
    assert!(run.images.phase.iter().all(|p| p.starts_with("ds/sub-1/anat/")) && run.images.phase.len() == 3, "{:?}", run.images);
    assert!(run.voxel_size_mm.is_some());
    assert_eq!((run.protocol.as_deref(), run.scanner.as_deref()), (Some("GRE 3D"), Some("Siemens Prisma")));
    let anat = root.path().join("ds/sub-1/anat");
    let inputs: Vec<DataPath> = std::fs::read_dir(&anat).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".nii")).map(|n| d(&format!("ds/sub-1/anat/{n}"))).collect();
    let Reply::ConvertPlan(plan) = ask(root.path(), Request::ConvertPlan { from: ConvertFrom::Nifti, inputs, target: d("ds-bids"), mapping: None }).unwrap() else { panic!() };
    assert_eq!(plan.plan["bids_dir"], "ds-bids");
    let first = plan.plan["files"][0]["path"].as_str().unwrap();
    assert!(first.starts_with("ds/sub-1/anat/"), "{first}");
    // The page's mapping (data paths) saved as QSMxT reads it (paths here).
    let Reply::ConvertSaveMapping(saved) = ask(root.path(), Request::ConvertSaveMapping { target: d("ds-bids"), mapping: plan.plan.clone() }).unwrap() else { panic!() };
    assert_eq!(saved.path.as_str(), "ds-bids.mapping.json");
    let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.path().join("ds-bids.mapping.json")).unwrap()).unwrap();
    assert!(Path::new(written["files"][0]["path"].as_str().unwrap()).starts_with(root.path()));
}

#[test]
fn a_variant_is_checked_and_renamed_with_refusals_by_code() {
    let root = tree();
    let run = |variant: &str, flags: &[&str]| qsmxt_protocol::spawn::RunArgs {
        dataset: d("ds"), variant: Some(variant.into()), flags: flags.iter().map(|s| s.to_string()).collect(), ..Default::default()
    };
    let Reply::VariantsCheck(c) = ask(root.path(), Request::VariantsCheck { run: run("RTS", &[]) }).unwrap() else { panic!() };
    assert_eq!((c.slug.as_str(), c.state, c.next_free.name.as_str()), ("rts", VariantCheckState::New, "RTS (2)"));
    // A variant made with other settings.
    let dir = root.path().join("ds/derivatives/qsmxt-variants/rts");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("variant.json"), serde_json::json!({ "slug": "rts", "name": "RTS", "config_hash": "other", "status": "done" }).to_string()).unwrap();
    let Reply::VariantsCheck(c) = ask(root.path(), Request::VariantsCheck { run: run("RTS", &["--qsm-algorithm", "rts"]) }).unwrap() else { panic!() };
    assert_eq!(c.state, VariantCheckState::Differs);
    let rename = |name: &str, force| Request::VariantsRename { dataset: d("ds"), variant: "rts".into(), name: name.into(), dry: true, force };
    let Reply::VariantsRename(r) = ask(root.path(), rename("Fast", false)).unwrap() else { panic!() };
    assert_eq!((r.slug.as_str(), r.moved, r.dry), ("fast", true, true));
    std::fs::create_dir_all(root.path().join("ds/derivatives/qsmxt-variants/taken")).unwrap();
    assert_eq!(ask(root.path(), rename("Taken", false)).unwrap_err().code(), "variant_exists");
    std::fs::write(dir.join("variant.json"), serde_json::json!({ "slug": "rts", "name": "RTS", "config_hash": "other", "status": "running" }).to_string()).unwrap();
    assert_eq!(ask(root.path(), rename("Fast", false)).unwrap_err().code(), "variant_running");
    assert!(ask(root.path(), rename("Fast", true)).is_ok());
}

#[test]
fn processes_are_not_queries() {
    let root = tree();
    assert!(!is_query(&Request::ProcessList));
    assert_eq!(ask(root.path(), Request::ProcessList).unwrap_err().code(), "unsupported");
}

/// `results.remove`: a run the folder holds goes (its workflow folder, as a data path), one it
/// does not is refused, and none at all is not a request.
#[test]
fn results_remove_takes_runs_out_of_a_folder() {
    let root = tree();
    let folder = d("ds/derivatives/qsmxt");
    let remove = |runs: &[&str]| ask(root.path(), Request::ResultsRemove { folder: folder.clone(), runs: runs.iter().map(|r| r.to_string()).collect() });
    assert_eq!(remove(&[]).unwrap_err().code(), "invalid_params");
    assert_eq!(remove(&["sub-2_MEGRE"]).unwrap_err().code(), "invalid_params");
    let Reply::ResultsRemove(r) = remove(&["sub-1_MEGRE"]).unwrap() else { panic!() };
    assert_eq!((r.runs.as_slice(), r.removed.iter().map(DataPath::as_str).collect::<Vec<_>>()), (&["sub-1_MEGRE".to_string()][..], vec!["ds/derivatives/qsmxt/workflow/sub-1"]));
    assert!(!root.path().join("ds/derivatives/qsmxt/workflow/sub-1").exists());
}
