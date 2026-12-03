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
