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

/// The cheapest pipeline: what is under test is the sweep, not the maps.
const CHEAP: [&str; 4] = ["--unwrapping-algorithm", "laplacian", "--masking-input", "magnitude-first"];

/// The sweep the flags of `argv` give, planned on the single-echo test dataset in `dir`.
fn planned(dir: &Path, argv: &[&str]) -> qsmxt_io::Result<Planned> {
    let bids = dir.join("bids");
    if !bids.exists() {
        testutils::create_single_echo_bids(&bids);
    }
    let b = bids.to_str().unwrap().to_string();
    let mut full = vec!["run", b.as_str()];
    full.extend(argv);
    let Command::Run(a) = parse(&full) else { panic!() };
    let p = super::super::run::prepare(&a.dataset, &a.pipeline, &a.accept, None, false)?;
    plan(&a.sweep, &a.dataset, &a.pipeline, &p.config, &p.runs)
}

/// `--sweep` flags form a product named after `--sweep-name`; `--variants` runs each pipeline as
/// a variant of its own name; the flags conflict with `--variant` and with each other.
#[test]
fn sweep_flags_expand_to_named_variants() {
    let dir = tempfile::tempdir().unwrap();
    let p = planned(dir.path(), &["--sweep", "qsm-algorithm=tkd,tsvd", "--sweep", "bf-algorithm=vsharp,pdf", "--sweep-name", "inv"]).unwrap();
    let slugs: Vec<&str> = p.variants.iter().map(|v| v.variant.slug.as_str()).collect();
    assert_eq!(slugs, ["inv.qsm-tkd_bf-vsharp", "inv.qsm-tkd_bf-pdf", "inv.qsm-tsvd_bf-vsharp", "inv.qsm-tsvd_bf-pdf"]);
    assert!(p.spec_text.contains("\"inversion.algorithm\" = [\"tkd\", \"tsvd\"]"), "{}", p.spec_text);
    assert!(qsmxt_engine::sweep::SweepSpec::parse(&p.spec_text).is_ok(), "the flags are written as a sweep file");
    let p = planned(dir.path(), &["--variants", "qsmxt-defaults,medi-toolbox"]).unwrap();
    assert_eq!(p.variants.iter().map(|v| v.variant.slug.as_str()).collect::<Vec<_>>(), ["qsmxt-defaults", "medi-toolbox"]);
    for bad in [&["run", "/b", "--sweep", "qsm-algorithm=tkd", "--variant", "x"][..],
                &["run", "/b", "--sweep", "qsm-algorithm=tkd", "--sweep-file", "f.toml"],
                &["run", "/b", "--sweep-name", "x"]] {
        assert!(Cli::try_parse_from(std::iter::once("qsmxt").chain(bad.iter().copied())).is_err(), "{bad:?}");
    }
}

/// Before anything runs: a value a setting does not take refuses the sweep, naming the variant
/// and the setting, and more variants than the limit is refused.
#[test]
fn a_sweep_is_checked_before_anything_runs() {
    let dir = tempfile::tempdir().unwrap();
    let e = planned(dir.path(), &["--sweep", "qsm-algorithm=tkd,nonsense"]).unwrap_err().to_string();
    assert!(e.contains("sweep.qsm-nonsense") && e.contains("inversion.algorithm"), "{e}");
    let e = planned(dir.path(), &["--sweep", "qsm-algorithm=tkd,tsvd,rts", "--max-variants", "2"]).unwrap_err().to_string();
    assert!(e.contains("3 variants") && e.contains("--max-variants"), "{e}");
    let p = planned(dir.path(), &["--sweep", "qsm-algorithm=tkd,tsvd", "--max-variants", "2"]).unwrap();
    assert_eq!(p.variants.len(), 2);
}

/// `qsmxt sweep init` prints a sweep file that parses; written to a file, it refuses an existing one.
#[test]
fn sweep_init_writes_the_template() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inv.toml");
    let Command::Sweep { command } = parse(&["sweep", "init", "-o", path.to_str().unwrap()]) else { panic!() };
    execute(command).unwrap();
    assert!(qsmxt_engine::sweep::SweepSpec::parse(&fs_err::read_to_string(&path).unwrap()).is_ok());
    let Command::Sweep { command } = parse(&["sweep", "init", "-o", path.to_str().unwrap()]) else { panic!() };
    assert!(execute(command).unwrap_err().to_string().contains("already exists"));
}

/// A tiny end-to-end sweep, TKD and TSVD: each variant a complete derivatives dataset tagged with
/// the sweep, the sweep's own folder with its spec, variant list and methods, and the steps the
/// two share computed once (the second variant's mask comes from the shared step store).
#[test]
fn a_sweep_runs_each_variant_and_shares_their_common_steps() {
    let dir = tempfile::tempdir().unwrap();
    let (bids, out) = (dir.path().join("bids"), dir.path().join("out"));
    testutils::create_single_echo_bids(&bids);
    let (b, o) = (bids.to_str().unwrap(), out.to_str().unwrap());
    let mut argv = vec!["run", b, o, "--n-procs", "1", "--sweep", "qsm-algorithm=tkd,tsvd", "--sweep-name", "inv"];
    argv.extend(CHEAP);
    let mut dry = argv.clone();
    dry.push("--dry");
    run(&dry).unwrap();
    assert!(!out.join("derivatives").exists(), "a dry run writes nothing");
    run(&argv).unwrap();
    let container = out.join("derivatives/qsmxt-variants");
    for slug in ["inv.qsm-tkd", "inv.qsm-tsvd"] {
        let record = qsmxt_io::variants::read(&container.join(slug)).unwrap_or_else(|| panic!("{slug}"));
        assert_eq!((record.status.as_str(), record.sweep.as_deref()), ("done", Some("inv")), "{slug}");
        assert_eq!(record.axis_values.get("inversion.algorithm").and_then(|v| v.as_str()), Some(slug.trim_start_matches("inv.qsm-")));
        let anat = container.join(slug).join("sub-1/anat");
        assert!(fs_err::read_dir(&anat).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with("_Chimap.nii")), "{slug}");
    }
    let sweep = container.join("sweeps/inv");
    for f in ["sweep.toml", "variants.tsv", "methods.md", "qsmxt.log"] {
        assert!(sweep.join(f).exists(), "{f}");
    }
    assert!(fs_err::read_to_string(sweep.join("methods.md")).unwrap().contains("This gave 2 reconstructions of each run."));
    let log = fs_err::read_to_string(sweep.join("qsmxt.log")).unwrap();
    assert!(log.contains("Skipping mask (cached)") || log.contains("mask (cached)"), "the second variant reuses the mask");
    // Run again: every variant keeps its results, and nothing is recomputed.
    run(&argv).unwrap();
}
