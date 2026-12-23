use super::*;
use qsmxt_engine::schema::cli_apply::Given;
use std::sync::Mutex;

/// The library folder is an environment variable: one test at a time sets it.
static ENV: Mutex<()> = Mutex::new(());

/// A temporary library and BIDS folder, with `QSMXT_PIPELINES_DIR` pointing at the library.
struct Fixture {
    _guard: std::sync::MutexGuard<'static, ()>,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var(DIR_VAR, dir.path().join("library"));
        Fixture { _guard: guard, dir }
    }
    fn bids(&self) -> PathBuf {
        self.dir.path().join("bids")
    }
}

fn pdf() -> PipelineConfig {
    let mut c = PipelineConfig::default();
    c.bg_removal.algorithm = qsmxt_engine::enums::BfAlgorithm::Pdf;
    c
}

fn settings(flags: &[(&str, &str)]) -> RunSettings {
    RunSettings {
        given: flags.iter().map(|(f, v)| Given::new(f, vec![v.to_string()]).unwrap()).collect(),
        ..Default::default()
    }
}

/// Saved, listed and found again by its name or slug, with the same settings: what a run with
/// `--pipeline <name>` starts from.
#[test]
fn a_saved_pipeline_is_listed_and_found_by_name() {
    let f = Fixture::new();
    let (s, dropped) = save("RTS, PDF, 7T", "for 7T", &pdf(), false).unwrap();
    assert!(dropped.is_empty());
    assert_eq!(s.slug, "rts-pdf-7t");
    assert!(s.path.ends_with("library/rts-pdf-7t.toml"));
    let listed = list(&library_dir().unwrap(), Place::Library);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name(), "RTS, PDF, 7T");
    for name in ["RTS, PDF, 7T", "rts-pdf-7t"] {
        let Found::Saved(found) = find(name, Some(&f.bids())).unwrap() else { panic!("{name}: not saved") };
        assert_eq!(found.config, pdf());
        assert_eq!(found.header.description, "for 7T");
    }
    let (base, rest, used) = run_base(None, Some(&f.bids()), &settings(&[("pipeline", "RTS, PDF, 7T")])).unwrap();
    assert_eq!(base, pdf());
    assert!(rest.given.is_empty(), "the saved pipeline is not chosen again as a built-in");
    assert_eq!(used.map(|s| s.slug), Some("rts-pdf-7t".to_string()));
    assert!(save("rts pdf 7t", "", &pdf(), false).unwrap_err().to_string().contains("--replace"));
    save("rts pdf 7t", "", &PipelineConfig::default(), true).unwrap();
}

/// A built-in pipeline keeps its meaning (chosen on top of `--config`), by id or by name; a saved
/// one gives the whole configuration, so `--config` with it is refused.
#[test]
fn built_in_pipelines_stay_flags_and_a_saved_one_conflicts_with_config() {
    let f = Fixture::new();
    let (_, rest, used) = run_base(None, None, &settings(&[("pipeline", "MEDI toolbox")])).unwrap();
    assert!(used.is_none());
    assert_eq!(rest.given[0].values, ["medi-toolbox"]);
    assert!(save("MEDI toolbox", "", &pdf(), false).unwrap_err().to_string().contains("built-in"));
    save("mine", "", &pdf(), false).unwrap();
    let file = f.dir.path().join("c.toml");
    fs_err::write(&file, "").unwrap();
    let e = run_base(Some(&file), None, &settings(&[("pipeline", "mine")])).unwrap_err().to_string();
    assert!(e.contains("--config"), "{e}");
    let e = find("nothing-like-it", None).unwrap_err().to_string();
    assert!(e.contains("mine") && e.contains("medi-toolbox"), "{e}");
}

/// The dataset's copy is found first; one that differs from the library's is an error naming both.
#[test]
fn a_dataset_copy_that_differs_from_the_library_is_an_error() {
    let f = Fixture::new();
    save("cohort", "", &pdf(), false).unwrap();
    let copied = save_to_dataset("cohort", &f.bids(), false).unwrap();
    assert!(copied.ends_with("code/qsmxt/pipelines/cohort.toml"));
    let Found::Saved(s) = find("cohort", Some(&f.bids())).unwrap() else { panic!() };
    assert_eq!(s.place, Place::Dataset);
    save("cohort", "", &PipelineConfig::default(), true).unwrap();
    let e = find("cohort", Some(&f.bids())).unwrap_err().to_string();
    assert!(e.contains("code/qsmxt/pipelines/cohort.toml") && e.contains("library/cohort.toml"), "{e}");
}

#[test]
fn rename_copy_remove_export_and_import() {
    let f = Fixture::new();
    save("a", "first", &pdf(), false).unwrap();
    let r = rename("a", "B two").unwrap();
    assert_eq!(r.slug, "b-two");
    assert!(get("a").is_err());
    assert_eq!(get("B two").unwrap().header.description, "first");
    copy("b-two", "c", None).unwrap();
    assert_eq!(get("c").unwrap().config, pdf());
    copy("sti-suite-ilsqr", "d", None).unwrap();
    assert_eq!(get("d").unwrap().config.reference_pipeline.as_deref(), Some("sti-suite-ilsqr"));
    let out = f.dir.path().join("out/x.toml");
    export("c", &out, None).unwrap();
    remove("c").unwrap();
    assert!(get("c").is_err());
    let (back, _) = import(&out, None, false).unwrap();
    assert_eq!((back.slug.as_str(), back.config == pdf()), ("c", true));
    // A plain settings file has no name of its own.
    let plain = f.dir.path().join("pipeline_config.toml");
    fs_err::write(&plain, pdf().to_toml().unwrap()).unwrap();
    assert!(import(&plain, None, false).unwrap_err().to_string().contains("--name"));
    let (named, _) = import(&plain, Some("from run"), false).unwrap();
    assert_eq!(named.slug, "from-run");
    // `--pipeline <file>` reads the file as `--config` would, header or not.
    let Found::Saved(s) = find(plain.to_str().unwrap(), None).unwrap() else { panic!() };
    assert_eq!((s.place, s.config), (Place::File, pdf()));
}

#[test]
fn dataset_settings_are_dropped_on_save() {
    let _f = Fixture::new();
    let mut c = pdf();
    c.masking.custom_mask_tool = Some("bet".into());
    let (s, dropped) = save("x", "", &c, false).unwrap();
    assert_eq!(dropped.len(), 1);
    assert_eq!(s.config, pdf());
    assert_eq!(get("x").unwrap().config, pdf());
}

/// Every built-in pipeline is found by its id and by its display name, whose slug is not always
/// the id ("STI Suite · STAR-QSM" is `sti-suite-star`): a sweep file or `--pipeline` may name
/// either.
#[test]
fn every_built_in_pipeline_is_found_by_its_id_and_its_display_name() {
    let _f = Fixture::new();
    for p in qsmxt_engine::pipelines::pipelines() {
        for name in [p.id.to_string(), p.name.to_string(), p.name.to_uppercase()] {
            match find(&name, None) {
                Ok(Found::BuiltIn(id)) => assert_eq!(id, p.id, "{name}"),
                other => panic!("{name}: {other:?}"),
            }
        }
    }
}
