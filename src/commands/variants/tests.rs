use super::*;
use clap::Parser;
use crate::cli::{Cli, Command};
use qsmxt_io::testutils;

fn parse(argv: &[&str]) -> Command {
    Cli::try_parse_from(std::iter::once("qsmxt").chain(argv.iter().copied()))
        .unwrap_or_else(|e| panic!("{argv:?}: {e}")).command
}

fn run(argv: &[&str]) -> qsmxt_io::Result<()> {
    let Command::Run(args) = parse(argv) else { panic!("not qsmxt run") };
    super::super::run::execute(args)
}

/// The cheapest pipeline: what is under test is where its results go.
const CHEAP: [&str; 6] = ["--qsm-algorithm", "tkd", "--unwrapping-algorithm", "laplacian", "--masking-input", "magnitude-first"];

/// `--variant <name>` takes the name; bare, the pipeline's; bare with no pipeline, an error.
#[test]
fn a_variant_is_named_or_takes_the_pipelines_name() {
    let dir = tempfile::tempdir().unwrap();
    let resolved = |argv: &[&str]| {
        let Command::Run(a) = parse(argv) else { panic!() };
        resolve(&a.variant, &a.pipeline, dir.path())
    };
    assert_eq!(resolved(&["run", "/b", "--variant", "RTS, PDF"]).unwrap().map(|v| v.slug), Some("rts-pdf".into()));
    assert_eq!(resolved(&["run", "/b", "--pipeline", "MEDI toolbox", "--variant"]).unwrap().map(|v| v.slug), Some("medi-toolbox".into()));
    assert!(resolved(&["run", "/b"]).unwrap().is_none());
    assert!(resolved(&["run", "/b", "--variant"]).unwrap_err().to_string().contains("--pipeline"));
    assert!(Cli::try_parse_from(["qsmxt", "run", "/b", "--replace"]).is_err(), "--replace needs --variant");
}

/// A run with `--variant` writes a complete derivatives dataset in the variant's folder and leaves
/// `derivatives/qsmxt/` alone; the same name with other settings is refused before anything runs.
#[test]
fn a_variants_results_go_in_its_own_folder_and_keep_their_name() {
    let dir = tempfile::tempdir().unwrap();
    let (bids, out) = (dir.path().join("bids"), dir.path().join("out"));
    testutils::create_single_echo_bids(&bids);
    let (b, o) = (bids.to_str().unwrap(), out.to_str().unwrap());
    let mut argv = vec!["run", b, o, "--n-procs", "1", "--variant", "tkd"];
    argv.extend(CHEAP);
    run(&argv).unwrap();
    let vdir = out.join("derivatives/qsmxt-variants/tkd");
    assert!(vdir.join("pipeline_config.toml").exists() && vdir.join("methods.md").exists());
    assert!(!out.join("derivatives/qsmxt").exists());
    let record = qsmxt_io::variants::read(&vdir).unwrap();
    assert_eq!((record.status.as_str(), record.runs_ok), ("done", 1));
    let desc = fs_err::read_to_string(vdir.join("dataset_description.json")).unwrap();
    assert!(desc.contains("QSMxTVariant"), "{desc}");
    assert!(list_text(&out).contains("tkd"));

    let mut other = argv.clone();
    other.extend(["--bf-algorithm", "pdf"]);
    let e = run(&other).unwrap_err().to_string();
    assert!(e.contains("holds results made with other settings") && e.contains("--replace"), "{e}");
    let mut dry = other.clone();
    dry.push("--dry");
    assert!(run(&dry).is_err(), "a dry run refuses it too");
}

/// `qsmxt slurm --variant` takes the variant once and every job writes into it.
#[test]
fn slurm_jobs_write_the_variant() {
    let dir = tempfile::tempdir().unwrap();
    let (bids, out) = (dir.path().join("bids"), dir.path().join("out"));
    testutils::create_single_echo_bids(&bids);
    let Command::Slurm(args) = parse(&["slurm", bids.to_str().unwrap(), out.to_str().unwrap(), "--account", "a", "--variant", "My run"]) else { panic!() };
    super::super::slurm::execute(args).unwrap();
    let vdir = out.join("derivatives/qsmxt-variants/my-run");
    assert!(qsmxt_io::variants::read(&vdir).is_some());
    let job = fs_err::read_dir(vdir.join("slurm")).unwrap().flatten().map(|e| e.path())
        .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("qsmxt_sub"))).unwrap();
    let text = fs_err::read_to_string(job).unwrap();
    assert!(text.contains("--variant 'My run'"), "{text}");
    let agg = fs_err::read_to_string(vdir.join("slurm/qsmxt_aggregate.sh")).unwrap();
    assert!(agg.contains("--variant 'My run'"), "{agg}");
}

/// The steps' state in a run's record.
fn step_states(vdir: &std::path::Path) -> std::collections::HashMap<String, String> {
    let record = glob::glob(&format!("{}/workflow/**/*_runrecord.json", vdir.display())).unwrap().next().unwrap().unwrap();
    let json: serde_json::Value = serde_json::from_str(&fs_err::read_to_string(record).unwrap()).unwrap();
    json["steps"].as_array().unwrap().iter()
        .map(|s| (s["id"].as_str().unwrap().to_string(), s["state"].as_str().unwrap_or_default().to_string())).collect()
}

/// Every map a variant published names, in its sidecar, the BIDS-Prov activity that made it (the
/// run otherwise warns that no step recorded writing it), and the steps' recorded outputs are
/// their data, not the step store's own files.
fn assert_published_maps_have_provenance(vdir: &std::path::Path) {
    let read = |p: &std::path::Path| -> serde_json::Value { serde_json::from_str(&fs_err::read_to_string(p).unwrap()).unwrap() };
    let act = read(&vdir.join("prov/prov-qsmxt_act.json"));
    let maps: Vec<_> = glob::glob(&format!("{}/sub-*/**/*.nii", vdir.display())).unwrap().flatten().collect();
    assert!(maps.len() >= 3, "{maps:?}");
    for map in &maps {
        let sidecar = read(&map.with_extension("json"));
        let by = sidecar["GeneratedBy"].as_str().unwrap_or_else(|| panic!("{} names no GeneratedBy: {sidecar}", map.display()));
        assert!(act.get(by).is_some(), "{}: {by} is not in prov/", map.display());
    }
    let state = glob::glob(&format!("{}/workflow/**/.pipeline_state.json", vdir.display())).unwrap().next().unwrap().unwrap();
    let state: qsmxt_io::pipeline::graph::PipelineState = serde_json::from_value(read(&state)).unwrap();
    for (step, r) in state.completed_steps.iter().filter(|(s, _)| *s != "load") {
        assert!(r.outputs.iter().all(|p| p.file_name().is_some_and(|n| n != "key.json")), "{step}: {:?}", r.outputs);
        assert!(r.store.as_ref().is_some_and(|d| d.join("done").is_file()), "{step} names its store folder: {:?}", r.store);
    }
}

/// Two variants that differ only in the inversion share the steps before it: the second finds them
/// in the step store and computes only the inversion and what reads it. Its published maps are
/// links into the store, and name the steps that made them, computed or reused. Removing a variant
/// keeps the steps the other still uses.
#[test]
fn variants_share_the_steps_they_have_in_common() {
    let dir = tempfile::tempdir().unwrap();
    let (bids, out) = (dir.path().join("bids"), dir.path().join("out"));
    testutils::create_single_echo_bids(&bids);
    let (b, o) = (bids.to_str().unwrap(), out.to_str().unwrap());
    let cheap = ["--unwrapping-algorithm", "laplacian", "--masking-input", "magnitude-first"];
    let mut first = vec!["run", b, o, "--n-procs", "1", "--variant", "tkd", "--qsm-algorithm", "tkd"];
    first.extend(cheap);
    run(&first).unwrap();
    let mut second = vec!["run", b, o, "--n-procs", "1", "--variant", "tsvd", "--qsm-algorithm", "tsvd"];
    second.extend(cheap);
    run(&second).unwrap();

    let container = out.join("derivatives/qsmxt-variants");
    let states = step_states(&container.join("tsvd"));
    for step in ["mask", "unwrap", "bgremove"] {
        assert_eq!(states.get(step).map(String::as_str), Some("cached"), "{step}: {states:?}");
    }
    assert_eq!(states.get("invert").map(String::as_str), Some("computed"), "{states:?}");
    assert!(container.join("steps").is_dir());
    let chi = |v: &str| glob::glob(&format!("{}/{v}/sub-*/anat/*_Chimap.nii", container.display())).unwrap().next().unwrap().unwrap();
    assert!(chi("tkd").exists() && chi("tsvd").exists());
    assert_published_maps_have_provenance(&container.join("tkd"));
    assert_published_maps_have_provenance(&container.join("tsvd"));

    // The second run of the same variant reuses everything.
    run(&second).unwrap();
    assert!(step_states(&container.join("tsvd")).values().all(|s| s != "computed"));

    let before = qsmxt_io::variants::gc(&out, true).unwrap();
    assert!(before.is_empty(), "every step is used: {before:?}");
    qsmxt_io::variants::remove(&out, "tkd", false).unwrap();
    assert!(chi("tsvd").exists(), "the shared steps the other variant uses stay");
    assert!(step_states(&container.join("tsvd")).contains_key("mask"));
    run(&second).unwrap();
    assert!(step_states(&container.join("tsvd")).values().all(|s| s != "computed"), "still all in the store");
}

/// A path relative to the working directory, without changing it (tests share the process).
fn relative_to_cwd(abs: &std::path::Path) -> std::path::PathBuf {
    let cwd = std::env::current_dir().unwrap();
    let up = cwd.components().count() - 1;
    let mut rel = std::path::PathBuf::new();
    for _ in 0..up {
        rel.push("..");
    }
    rel.join(abs.strip_prefix("/").unwrap_or(abs))
}

/// A run given relative paths records absolute ones: its state file's outputs and its variant's
/// folder hold from any working directory, so a later run from elsewhere finds them.
#[test]
fn a_run_given_relative_paths_records_absolute_ones() {
    let dir = tempfile::tempdir().unwrap();
    let (bids, out) = (dir.path().join("bids"), dir.path().join("out"));
    testutils::create_single_echo_bids(&bids);
    let (b, o) = (relative_to_cwd(&bids), relative_to_cwd(&out));
    assert!(b.is_relative());
    let mut argv = vec!["run", b.to_str().unwrap(), o.to_str().unwrap(), "--n-procs", "1"];
    argv.extend(CHEAP);
    run(&argv).unwrap();
    let states = glob::glob(&format!("{}/derivatives/qsmxt/workflow/**/.pipeline_state.json", out.display())).unwrap()
        .flatten().collect::<Vec<_>>();
    assert!(!states.is_empty());
    for state in states {
        let json: serde_json::Value = serde_json::from_str(&fs_err::read_to_string(&state).unwrap()).unwrap();
        let mut outputs = Vec::new();
        for step in json["completed_steps"].as_object().unwrap().values() {
            outputs.extend(step["outputs"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)));
        }
        assert!(!outputs.is_empty(), "{json}");
        assert!(outputs.iter().all(|p| std::path::Path::new(p).is_absolute()), "{outputs:?}");
    }
}

/// `qsmxt variants rename <dir> <old> <new>` renames the variant; `--dry` says what it would do.
#[test]
fn variants_rename_renames_the_variant() {
    let dir = tempfile::tempdir().unwrap();
    let v = qsmxt_io::variants::Variant::new("tkd").unwrap();
    qsmxt_io::variants::claim(dir.path(), &v, &qsmxt_engine::PipelineConfig::default(), false).unwrap();
    qsmxt_io::variants::finish(dir.path(), &v, 1, 0).unwrap();
    let d = dir.path().to_str().unwrap();
    let Command::Variants { command } = parse(&["variants", "rename", d, "tkd", "TKD fast", "--json"]) else { panic!() };
    execute(command).unwrap();
    let container = qsmxt_io::variants::container(dir.path());
    assert_eq!(qsmxt_io::variants::read(&container.join("tkd-fast")).unwrap().name, "TKD fast");
    let text = renamed_text(&qsmxt_io::variants::rename(dir.path(), "TKD fast", "tkd", false, true).unwrap());
    assert!(text.starts_with("Would rename variant 'TKD fast' (tkd-fast) to 'tkd' (tkd)") && text.contains("tkd/variant.json"), "{text}");
}
