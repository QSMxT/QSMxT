use super::*;
use clap::Parser;
use std::sync::Mutex;

/// The library folder is an environment variable: one test at a time sets it.
static ENV: Mutex<()> = Mutex::new(());

fn with_library<T>(f: impl FnOnce(&Path) -> T) -> T {
    let _guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    std::env::set_var(library::DIR_VAR, dir.path().join("library"));
    f(dir.path())
}

fn qsmxt(argv: &[&str]) -> qsmxt_io::Result<()> {
    let cli = crate::cli::Cli::try_parse_from(std::iter::once("qsmxt").chain(argv.iter().copied()))
        .unwrap_or_else(|e| panic!("{argv:?}: {e}"));
    let crate::cli::Command::Pipelines { command } = cli.command else { panic!("not `qsmxt pipelines`") };
    execute(command)
}

/// `qsmxt pipelines save` with run flags, then `qsmxt run --pipeline <name>`, gives the same
/// configuration as the flags themselves.
#[test]
fn a_pipeline_saved_from_flags_runs_as_those_flags() {
    with_library(|_| {
        qsmxt(&["pipelines", "save", "RTS, PDF", "--bf-algorithm", "pdf", "--qsm-algorithm", "rts",
                "--description", "for 7T"]).unwrap();
        let direct = super::super::run::build_config(None, None,
            &crate::cli_settings::SettingsArgs::from_flags(&["--bf-algorithm", "pdf", "--qsm-algorithm", "rts"])).unwrap();
        let named = super::super::run::build_config(None, None,
            &crate::cli_settings::SettingsArgs::from_flags(&["--pipeline", "RTS, PDF"])).unwrap();
        assert_eq!(named, direct);
        // Flags after a saved pipeline change its settings, as after --config.
        let changed = super::super::run::build_config(None, None,
            &crate::cli_settings::SettingsArgs::from_flags(&["--pipeline", "rts-pdf", "--bf-algorithm", "vsharp"])).unwrap();
        assert_eq!(changed.bg_removal.algorithm, qsmxt_engine::enums::BfAlgorithm::Vsharp);
        let list = list_text(None).unwrap();
        assert!(list.contains("rts-pdf") && list.contains("RTS, PDF") && list.contains("medi-toolbox"), "{list}");
        let show = show_text("RTS, PDF", None, None).unwrap();
        assert!(show.contains("for 7T") && show.contains("PDF"), "{show}");
        let same = show_text("rts-pdf", Some("RTS, PDF"), None).unwrap();
        assert!(same.contains("The same settings"), "{same}");
    });
}

#[test]
fn the_library_commands_change_only_the_library() {
    with_library(|dir| {
        qsmxt(&["pipelines", "save", "a"]).unwrap();
        assert!(qsmxt(&["pipelines", "save", "a"]).unwrap_err().to_string().contains("--replace"));
        qsmxt(&["pipelines", "save", "a", "--replace", "--bf-algorithm", "pdf"]).unwrap();
        qsmxt(&["pipelines", "rename", "a", "b"]).unwrap();
        qsmxt(&["pipelines", "copy", "b", "c"]).unwrap();
        let file = dir.join("b.toml");
        qsmxt(&["pipelines", "export", "b", file.to_str().unwrap()]).unwrap();
        qsmxt(&["pipelines", "rm", "b"]).unwrap();
        qsmxt(&["pipelines", "import", file.to_str().unwrap()]).unwrap();
        let bids = dir.join("bids");
        qsmxt(&["pipelines", "save-to-dataset", "c", bids.to_str().unwrap()]).unwrap();
        let list = list_text(Some(&bids)).unwrap();
        assert!(list.contains("This dataset") && list.matches("  c ").count() == 2, "{list}");
        assert!(list.contains("  b "), "{list}");
    });
}

fn json_of(name: &str, bids: Option<&Path>, run: Option<&str>) -> serde_json::Value {
    serde_json::from_str(&details::json_text(name, bids, run).unwrap()).unwrap()
}

/// `qsmxt pipelines show --json` gives one object of the same shape for every kind of pipeline:
/// built in, toolbox, saved in the library and saved in a dataset.
#[test]
fn show_json_has_the_same_shape_for_every_kind_of_pipeline() {
    with_library(|dir| {
        qsmxt(&["pipelines", "save", "mine", "--bf-algorithm", "pdf", "--description", "for 7T"]).unwrap();
        let bids = dir.join("bids");
        qsmxt(&["pipelines", "save-to-dataset", "mine", bids.to_str().unwrap()]).unwrap();
        qsmxt(&["pipelines", "rm", "mine"]).unwrap();
        qsmxt(&["pipelines", "save", "lib", "--qsm-algorithm", "tkd"]).unwrap();
        for (name, kind) in [("qsmxt-defaults", "builtin"), ("medi-toolbox", "toolbox"), ("lib", "saved"), ("mine", "dataset")] {
            let v = json_of(name, Some(&bids), None);
            assert_eq!(v["kind"], kind, "{name}");
            for key in ["name", "id", "description", "settings_differing_from_defaults", "planned_on", "methods", "graph_svg", "graph"] {
                assert!(v.get(key).is_some(), "{name}: no {key}");
            }
            assert!(v["methods"].as_str().unwrap().starts_with("# Methods"), "{name}");
            assert!(v["graph_svg"].as_str().unwrap().starts_with("<svg"), "{name}");
            assert!(!v["graph"]["nodes"].as_array().unwrap().is_empty(), "{name}");
            assert!(v["graph"]["edges"].is_array(), "{name}");
        }
        assert_eq!(json_of("mine", Some(&bids), None)["description"], "for 7T");
        let changed = json_of("mine", Some(&bids), None)["settings_differing_from_defaults"].clone();
        assert!(changed.as_array().unwrap().iter().any(|d| d["path"] == "bg_removal.algorithm"), "{changed}");
        assert!(json_of("qsmxt-defaults", None, None)["settings_differing_from_defaults"].as_array().unwrap().is_empty());
    });
}

/// A toolbox pipeline's graph, drawn with no dataset, runs the toolbox's dipole inversion, and is
/// the graph the TUI's Methods tab draws with no run chosen.
#[test]
fn a_toolbox_pipelines_graph_contains_its_algorithm() {
    let config = library::config_of(&library::find("medi-toolbox", None).unwrap()).unwrap();
    let d = details::details(&config, None, None).unwrap();
    let invert = d.graph.node("invert").expect("a dipole inversion step");
    assert!(invert.algorithm_label.as_deref().unwrap_or_default().contains("MEDI"), "{invert:?}");
    let (_, tui) = qsmxt_engine::pipeline_graph::planned_graph(&config, &qsmxt_engine::scan::typical_scan());
    assert_eq!(d.graph, tui);
    assert_eq!(d.methods, qsmxt_engine::methods::generate_methods(&config));
    let mermaid = details::graph_text(&d.graph, crate::cli::GraphFormat::Mermaid);
    assert!(mermaid.contains("MEDI"), "{mermaid}");
}

/// Planned on a run of a dataset (`--bids` with `--run`), the steps a typical scan draws as
/// conditional (phase scaling: only when the phase is not in radians) are drawn as the run takes
/// them.
#[test]
fn planning_on_a_run_makes_the_conditional_steps_definite() {
    let dir = tempfile::tempdir().unwrap();
    let bids = qsmxt_io::testutils::create_multi_echo_bids(dir.path());
    let config = PipelineConfig::default();
    let typical = details::details(&config, None, None).unwrap();
    assert!(typical.graph.nodes.iter().any(|n| n.only_when.is_some()), "{:?}", typical.graph.nodes);
    let key = qsmxt_io::bids::discovery::discover_runs(&bids, &Default::default()).unwrap()[0].key.to_string();
    let on_run = details::details(&config, Some(&bids), Some(&key)).unwrap();
    assert_eq!(on_run.run.as_deref(), Some(key.as_str()));
    assert!(on_run.graph.nodes.iter().all(|n| n.only_when.is_none()), "{:?}", on_run.graph.nodes);
    let v = json_of("qsmxt-defaults", Some(&bids), Some(&key));
    assert_eq!(v["planned_on"]["run"], key.as_str());
    assert!(details::details(&config, Some(&bids), Some("sub-nobody")).is_err());
}
