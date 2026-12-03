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
