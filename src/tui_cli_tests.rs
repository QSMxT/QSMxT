//! The TUI and the command line agree: the command the TUI prints parses (with `qsmxt`'s own
//! parser) back to the run it starts, and the lists the two offer are the same. Here rather than in
//! the TUI because the TUI has no command line.

use std::path::PathBuf;

use qsmxt_tui::testutils::{build, build_command_string, build_run_args, build_slurm_args, command_words, explored, Act, App, DICOM_MAPS};

fn default_app() -> App {
    App::new()
}

fn explore() -> impl Iterator<Item = (&'static Vec<Act>, App)> {
    explored().iter().map(|acts| (acts, build(acts)))
}

/// The leaf paths at which two serialised configs differ.
fn differences(a: &serde_json::Value, b: &serde_json::Value, at: &str, out: &mut Vec<String>) {
    match (a, b) {
        (serde_json::Value::Object(x), serde_json::Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                let null = serde_json::Value::Null;
                differences(x.get(k).unwrap_or(&null), y.get(k).unwrap_or(&null), &format!("{at}.{k}"), out);
            }
        }
        _ if a != b => out.push(at.trim_start_matches('.').to_string()),
        _ => {}
    }
}

/// The forms the parity checks go through: every explored form, and each toolbox pipeline chosen
/// on a fresh one, named by how they were made.
fn forms() -> impl Iterator<Item = (String, App)> {
    let pipelines = qsmxt_engine::pipelines::ids().into_iter().filter_map(|id| {
        let mut app = default_app();
        app.choose_pipeline(id).ok().map(|()| (format!("pipeline {id}"), app))
    });
    explore().map(|(acts, app)| (format!("{acts:?}"), app)).chain(pipelines)
}

/// The command the TUI shows runs what F5 runs: the configuration the TUI's run is built with
/// (from [`build_run_args`] or [`build_slurm_args`], as `qsmxt run` and `qsmxt slurm` build it)
/// and the one built from the shown command, parsed with `qsmxt`'s own parser, are the same
/// throughout, the toolbox pipeline's label included.
#[test]
fn the_shown_command_runs_what_the_tui_runs() {
    use clap::{CommandFactory, FromArgMatches};
    use crate::commands::run::build_config;
    // Built once: building clap's command is most of the cost of a parse.
    let mut parser = crate::cli::Cli::command();
    parser.build();
    let mut failures = Vec::new();
    for (what, mut app) in forms() {
        app.form.bids_dir = "/bids".into();
        app.form.slurm_account = "acct".into();
        let slurm_too = what.starts_with("pipeline");
        for mode in if slurm_too { &[0, 1][..] } else { &[0][..] } {
            app.form.execution_mode = *mode;
            let ran = match mode {
                0 => crate::commands::tui::run_args(build_run_args(&app).unwrap()).pipeline,
                _ => crate::commands::tui::slurm_args(build_slurm_args(&app).unwrap()).pipeline,
            };
            let ran = build_config(None, None, &ran).unwrap_or_else(|e| panic!("{what}: {e}"));
            let words = command_words(&app).unwrap_or_else(|e| panic!("{what}: {e}"));
            let cli = parser.try_get_matches_from_mut(&words).and_then(|m| crate::cli::Cli::from_arg_matches(&m))
                .unwrap_or_else(|e| panic!("{e}\n{words:?}"));
            let (config, shown) = match cli.command {
                crate::cli::Command::Run(r) => (r.dataset.config, r.pipeline),
                crate::cli::Command::Slurm(s) => (s.dataset.config, s.pipeline),
                _ => panic!("expected run or slurm: {words:?}"),
            };
            let shown = build_config(config.as_deref(), None, &shown).unwrap_or_else(|e| panic!("{what}: {e}"));
            let (mut ran, mut shown) = (ran, shown);
            for c in [&mut ran, &mut shown] {
                // An unset reliable mask means the main mask without its hole filling.
                if c.masking.two_pass {
                    c.masking.two_pass_sections = Some(c.masking.resolved_two_pass_sections());
                }
                // The outputs the run turned on for other settings: the shown command names them.
                c.required_changes.clear();
            }
            let mut differ = Vec::new();
            differences(&serde_json::to_value(&ran).unwrap(), &serde_json::to_value(&shown).unwrap(), "", &mut differ);
            if !differ.is_empty() {
                failures.push(format!("{differ:?} after {what}, mode {mode}\n  {}", words.join(" ")));
            }
            // The two leaks this used to allow: the TUI no longer passes either while it is hidden.
            let fm = &ran.field_mapping;
            if fm.b0_estimation != qsmxt_engine::B0Estimation::WeightedAvg {
                assert_eq!(fm.b0_weight_type, qsmxt_engine::B0WeightType::PhaseSNR, "after {what}");
            }
            if fm.unwrapping_algorithm != qsmxt_engine::UnwrappingAlgorithm::Romeo {
                assert_eq!(fm.romeo.individual, qsmxt_engine::RomeoConfig::default().individual, "after {what}");
            }
        }
    }
    assert!(failures.is_empty(), "{} forms, e.g.:\n{}", failures.len(), failures[..failures.len().min(4)].join("\n"));
}

/// A toolbox pipeline chosen on the Pipeline tab labels the run F5 starts, as `--pipeline` labels
/// the shown command's, so the run completes its settings for each scan.
#[test]
fn the_tuis_run_follows_the_chosen_pipeline() {
    let mut app = default_app();
    app.form.bids_dir = "/bids".into();
    app.choose_pipeline("chi-sep-ilsqr").unwrap();
    let run = crate::commands::tui::run_args(build_run_args(&app).unwrap());
    let config = crate::commands::run::build_config(None, None, &run.pipeline).unwrap();
    assert_eq!(config.reference_pipeline.as_deref(), Some("chi-sep-ilsqr"));
}


/// The command the TUI prints in SLURM mode carries the pipeline flags, so
/// `qsmxt slurm` must actually accept them — a copy-pasted command has to run.
#[test]
fn test_slurm_command_string_parses() {
    use clap::Parser;
    let mut app = default_app();
    app.form.bids_dir = "/bids".to_string();
    app.form.execution_mode = 1;
    app.form.slurm_account = "acct".to_string();
    app.set_qsm_algorithm(4); // tgv
    *app.field_text_mut("inversion.tgv.erosions").unwrap() = "2".into();

    let cmd = build_command_string(&app);
    let argv: Vec<String> = cmd.split_whitespace().map(|s| s.to_string()).collect();
    let cli = crate::cli::Cli::try_parse_from(&argv)
        .unwrap_or_else(|e| panic!("TUI SLURM command did not parse: {}\ncmd: {}", e, cmd));
    match cli.command {
        crate::cli::Command::Slurm(args) => {
            let algorithm = args.pipeline.given.iter().find(|g| g.flag.long == "qsm-algorithm").map(|g| g.values.clone());
            assert_eq!(algorithm, Some(vec!["tgv".to_string()]));
            assert_eq!(args.job.account, "acct");
        }
        _ => panic!("expected the slurm subcommand"),
    }
}

/// Every execution setting that applies to a SLURM run reaches it: debug logging and DICOM
/// export's source directory and map list used to be local-only, dropped from the generated
/// jobs without a word. Checked on the arguments the TUI runs with and on the command it shows.
#[test]
fn slurm_mode_carries_debug_and_dicom_export() {
    use clap::Parser;
    let mut app = default_app();
    app.form.bids_dir = "/bids".to_string();
    app.form.execution_mode = 1;
    app.form.slurm_account = "acct".to_string();
    app.form.debug = true;
    app.form.export_dicom = true;
    app.form.source_dicom = "/dicom".to_string();
    // SWI makes swi and minIP; unticking minIP exports the magnitude, χ and SWI only.
    app.form.settings.set("pipeline.do_swi", true);
    app.form.settings.set("pipeline.do_magnitude", true);
    app.form.dicom_unticked = vec!["minip".to_string()];

    let args = build_slurm_args(&app).unwrap();
    assert!(args.exec.debug);
    assert_eq!(args.source_dicom, Some(PathBuf::from("/dicom")));
    assert_eq!(args.dicom_outputs, Some(vec!["magnitude".to_string(), "Chimap".to_string(), "swi".to_string()]));
    assert!(qsmxt_io::settings::build_config(Default::default(), &args.pipeline).unwrap().pipeline.export_dicom);

    let cmd = build_command_string(&app);
    let cli = crate::cli::Cli::try_parse_from(cmd.split_whitespace())
        .unwrap_or_else(|e| panic!("{e}\ncmd: {cmd}"));
    let crate::cli::Command::Slurm(shown) = cli.command else { panic!("not slurm: {cmd}") };
    assert_eq!((shown.exec.debug, shown.dicom.source_dicom, shown.dicom.dicom_outputs),
               (args.exec.debug, args.source_dicom, args.dicom_outputs), "{cmd}");

    // Without DICOM export its settings are not passed on.
    app.form.export_dicom = false;
    let args = build_slurm_args(&app).unwrap();
    assert_eq!((args.source_dicom, args.dicom_outputs), (None, None));
}


/// The checklist's maps are the ones `--dicom-outputs` accepts.
#[test]
fn the_checklist_and_the_cli_name_the_same_maps() {
    let mut ours: Vec<String> = DICOM_MAPS.iter().map(|m| m.suffix.to_lowercase()).collect();
    let mut cli: Vec<String> = crate::cli::DICOM_OUTPUT_TOKENS.iter().map(|t| t.to_string()).collect();
    ours.sort();
    cli.sort();
    assert_eq!(ours, cli);
}

/// `--dicom-outputs` takes one map per use or a comma list, and refuses unknown names.
#[test]
fn dicom_outputs_repeat_or_comma_separate() {
    use clap::Parser;
    let parse = |extra: &[&str]| {
        let mut argv = vec!["qsmxt", "run", "bids", "--export-dicom"];
        argv.extend_from_slice(extra);
        crate::cli::Cli::try_parse_from(argv)
    };
    for args in [&["--dicom-outputs", "chimap,swi"][..], &["--dicom-outputs", "Chimap", "--dicom-outputs", "SWI"][..]] {
        let crate::cli::Command::Run(r) = parse(args).unwrap().command else { panic!() };
        let got: Vec<String> = r.dicom.dicom_outputs.unwrap().iter().map(|s| s.to_lowercase()).collect();
        assert_eq!(got, ["chimap", "swi"], "{args:?}");
    }
    assert!(parse(&["--dicom-outputs", "chimapp"]).is_err(), "an unknown map is refused");
    // A space-separated list no longer swallows the BIDS directory.
    let argv = ["qsmxt", "run", "--export-dicom", "--dicom-outputs", "chimap", "bids"];
    let crate::cli::Command::Run(r) = crate::cli::Cli::try_parse_from(argv).unwrap().command else { panic!() };
    assert_eq!(r.dataset.bids_dir, std::path::PathBuf::from("bids"));
}

/// The CLI's `--mask-preset` values are `mask_presets()` (the TUI's preset row is checked against
/// the same list in the TUI).
#[test]
fn mask_preset_values_match_the_preset_list() {
    use clap::ValueEnum;
    let names: Vec<&str> = qsmxt_engine::mask_presets().iter().map(|(n, _)| *n).collect();
    let cli_names: Vec<String> = crate::cli::MaskPresetArg::value_variants().iter()
        .filter_map(|v| v.to_possible_value()).filter(|v| !v.is_hide_set())
        .map(|v| v.get_name().to_string()).collect();
    assert_eq!(cli_names, names, "--mask-preset values drifted from mask_presets()");
}
