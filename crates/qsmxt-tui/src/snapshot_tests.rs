//! Snapshots of the TUI's screens (under `tests/snapshots/`): every tab, every input mode,
//! and every Reconstruction section in Basic and Advanced mode, on a fresh form, as text.
//!
//! What the screens show must not change in a refactor. Regenerate with
//! `QSMXT_UPDATE_SNAPSHOTS=1 cargo test -p qsmxt-tui snapshot_tests` only for an intended
//! change, and say why in the PR.

use crate::snapshot;

use ratatui::{backend::TestBackend, Terminal};

use super::app::{App, InputMode, Page};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots");

/// Tall enough that the longest form fits.
const WIDTH: u16 = 120;
const HEIGHT: u16 = 100;

/// The screen as text, one line per row, trailing spaces trimmed. This machine's memory is
/// `<memory>`, and the build's versions in the tab rule `<version>` (with the rule's runs of ─
/// shortened, as their lengths follow the versions').
fn screen(app: &mut App) -> String {
    let mut t = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
    // As wide as a development QSMxT (a 15-character commit and …) with a tagged QSM.rs, which
    // the snapshots were made with; a commit-pinned QSM.rs would no longer fit on some tabs.
    crate::tabs::SNAPSHOT_VERSIONS.with(|c| c.set(Some("QSMxT 000000000000000… · QSM.rs v0.00.0")));
    app.prepare_frame();
    t.draw(|f| super::ui::draw(f, app)).unwrap();
    let buf = t.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect();
        out.push_str(row.trim_end());
        out.push('\n');
    }
    let memory = regex::Regex::new(r"\([0-9.]+ [KMGT]?B available here\) *").unwrap();
    let out = memory.replace_all(&out, "(<memory> available here) ");
    let versions = regex::Regex::new(r"QSMxT \S+ · QSM\.rs \S+").unwrap();
    let out = versions.replace_all(&out, "QSMxT <version> · QSM.rs <version>");
    let pipeline = regex::Regex::new(r"─+ Pipeline:").unwrap();
    let out = pipeline.replace_all(&out, "── Pipeline:");
    // The tab rule's other runs of ─ pad around the versions, so their lengths follow them too.
    let padding = regex::Regex::new(r"─{2,}").unwrap();
    out.lines().map(|line| if line.contains("QSMxT <version>") { padding.replace_all(line, "──").into_owned() } else { line.to_string() })
        .map(|line| line + "\n").collect()
}

/// A fresh form on `tab`, at `page` when given.
fn app_on(tab: usize, page: Option<Page>, advanced: bool) -> App {
    let mut app = App::new_for_trial();
    app.advanced = advanced;
    app.active_tab = tab;
    if page.is_some() {
        app.sub_page[tab] = page;
    }
    app.sync_pipeline_mode();
    app
}

fn name(s: &str) -> String {
    s.to_lowercase().replace(['/', ' '], "_")
}

#[test]
fn every_tab_and_section() {
    for advanced in [false, true] {
        let mode = if advanced { "advanced" } else { "basic" };
        for (tab, tab_name) in crate::task::Task::RUN.names().iter().enumerate() {
            let pages = app_on(tab, None, advanced).pages(tab);
            if pages.is_empty() {
                let mut app = app_on(tab, None, advanced);
                snapshot::check(DIR, &format!("{mode}/{}.txt", name(tab_name)), &screen(&mut app));
            }
            for page in pages {
                let mut app = app_on(tab, Some(page), advanced);
                snapshot::check(DIR, &format!("{mode}/{}_{}.txt", name(tab_name), name(page.label())), &screen(&mut app));
            }
        }
    }
}

#[test]
fn every_input_mode() {
    for (mode, label) in [(InputMode::Bids, "bids"), (InputMode::NIfTI, "nifti"),
                          (InputMode::DicomToBids, "dicom"), (InputMode::Example, "example")] {
        let mut app = app_on(0, None, false);
        app.input_mode = mode;
        snapshot::check(DIR, &format!("input_{label}.txt"), &screen(&mut app));
    }
}

/// What the next key and the config depend on: the settings, the context and page of the pipeline
/// form, where focus is, and the config built.
fn form_state(app: &App) -> String {
    let config = super::command::config_from_app(app).map(|c| serde_json::to_string(&c).unwrap());
    format!("{} {:?} {:?} {} {} {} {} {config:?}", app.rec_fingerprint(), app.active_tab, app.sub_page,
            app.active_field, app.subtab_focus, app.tab_focus, app.editing)
}

/// Drawing only shows the state ([`App::prepare_frame`] brings it up to date first): a frame
/// leaves the form, its focus and its config as they were, on every tab and section.
#[test]
fn drawing_changes_nothing_the_form_depends_on() {
    for advanced in [false, true] {
        for tab in 0..crate::task::Task::RUN.tabs.len() {
            let pages = app_on(tab, None, advanced).pages(tab);
            let pages: Vec<Option<Page>> = if pages.is_empty() { vec![None] } else { pages.into_iter().map(Some).collect() };
            for page in pages {
                let mut app = app_on(tab, page, advanced);
                app.prepare_frame();
                let before = form_state(&app);
                let mut t = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
                t.draw(|f| super::ui::draw(f, &mut app)).unwrap();
                assert_eq!(before, form_state(&app), "drawing tab {tab} {page:?} changed the form");
            }
        }
    }
}

/// A frame shows the config the form builds: [`App::prepare_frame`] builds it, and outside a
/// frame a change to the form is seen at once.
#[test]
fn the_frames_config_is_the_forms() {
    let fresh = |app: &App| Some(super::command::config_from_app(app).map_err(|e| e.to_string()));
    let mut app = App::new_for_trial();
    app.prepare_frame();
    assert_eq!(app.config, fresh(&app));
    app.set_field_select("inversion.algorithm", 7);
    assert_eq!(app.current_config().as_ref().as_ref().unwrap().inversion.algorithm, qsmxt_engine::QsmAlgorithm::Medi,
               "a key handler sees its own change");
    app.prepare_frame();
    assert_eq!(app.config, fresh(&app));
}

/// The Variants tab with a sweep set: two axes, a pipeline also run, one combination left out.
#[test]
fn the_variants_tab_with_a_sweep() {
    let mut app = app_on(super::app::TAB_VARIANTS, None, false);
    app.variants.name = "inv".into();
    app.variants.dir = Some("/sweeps".into());
    app.variants.set_axis("inversion.algorithm", vec!["rts".into(), "tv".into()]);
    app.variants.set_axis("bg_removal.algorithm", vec!["vsharp".into(), "pdf".into()]);
    app.variants.also_run.push("medi-toolbox".into());
    app.variants.exclude.push([("inversion.algorithm".to_string(), serde_json::json!("tv")), ("bg_removal.algorithm".to_string(), serde_json::json!("pdf"))].into());
    snapshot::check(DIR, "variants_sweep.txt", &screen(&mut app));
}

/// A Design task (`qsmxt pipelines new --tui`): its first screen (the Pipeline tab, its three
/// tabs, Save and exit in the footer) and Save and exit's name question.
#[test]
fn the_design_task_and_its_finish() {
    let mut app = App::new_for_trial();
    app.pipelines.library.dir = Some("/library".into());
    app.start_task(&super::task::TaskSpec::NewPipeline { bids: None, from: None }).unwrap();
    snapshot::check(DIR, "task_design.txt", &screen(&mut app));
    app.handle_key(crossterm::event::KeyEvent::from(crossterm::event::KeyCode::F(5)));
    for c in "My pipeline".chars() {
        app.handle_key(crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Char(c)));
    }
    snapshot::check(DIR, "task_design_save.txt", &screen(&mut app));
}

/// A screen with the test's temporary directory `tmp` named the same each time (its name has
/// the same length, so nothing moves).
fn screen_in(app: &mut App, tmp: &std::path::Path) -> String {
    let tmp = tmp.to_string_lossy().to_string();
    let fixed: String = "/tmp/qsmxt-snapshot".chars().chain(std::iter::repeat('x')).take(tmp.chars().count()).collect();
    screen(app).replace(&tmp, &fixed)
}

#[test]
fn the_dicom_convert_task() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::dicom::synth::write_fixture("swi_qsm_and_magnitude", dir.path());
    let mut app = App::new_for_trial();
    app.start_task(&super::task::TaskSpec::ConvertDicom { dir: dir.path().to_path_buf(), output: None, subjects: vec![], subject_map: None, keep_uids: false }).unwrap();
    while app.dicom_state.scan_status == crate::app::ScanStatus::Scanning {
        app.dicom_state.poll_scan();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    snapshot::check(DIR, "task_convert_dicom.txt", &screen_in(&mut app, dir.path()));
    app.handle_key(crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Char('2')));
    snapshot::check(DIR, "task_convert_dicom_series.txt", &screen_in(&mut app, dir.path()));
}

/// The full TUI's Input tab in DICOM mode, on two DICOM folders at once: the Convert task's
/// Series table, the first series focused, then left out with `d`.
#[test]
fn the_input_tabs_dicom_series_table() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    qsmxt_io::dicom::synth::write_fixture("swi_qsm_and_magnitude", &a);
    qsmxt_io::dicom::synth::write_fixture("repeat_same_settings", &b);
    let mut app = app_on(0, None, false);
    app.input_mode = InputMode::DicomToBids;
    app.dicom_state.dicom_dir = format!("{}; {}", a.display(), b.display());
    app.dicom_state.maybe_rescan();
    while app.dicom_state.scan_status == crate::app::ScanStatus::Scanning {
        app.dicom_state.poll_scan();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app.active_field = App::INPUT_IO_FIELDS;
    snapshot::check(DIR, "input_dicom_series.txt", &screen_in(&mut app, dir.path()));
    app.handle_key(crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Char('d')));
    snapshot::check(DIR, "input_dicom_series_left_out.txt", &screen_in(&mut app, dir.path()));
}

#[test]
fn the_nifti_convert_task_and_its_finish() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("loose");
    std::fs::create_dir_all(&input).unwrap();
    for e in 1..=2 {
        qsmxt_io::testutils::write_magnitude(&input.join(format!("mag_e{e}.nii.gz")));
        qsmxt_io::testutils::write_phase(&input.join(format!("phase_e{e}.nii.gz")));
    }
    let mut app = App::new_for_trial();
    app.start_task(&super::task::TaskSpec::ConvertNifti { inputs: vec![input], output: None }).unwrap();
    snapshot::check(DIR, "task_convert_nifti.txt", &screen_in(&mut app, dir.path()));
    {
        let ns = &mut app.nifti_state;
        let m = ns.mapping.as_mut().unwrap();
        for f in &mut m.files {
            f.echo_time_ms = f.echo.map(|e| e as f64 * 5.0);
        }
        qsmxt_io::nifti::batch::set_field_strength(m, Some(3.0));
        ns.refresh();
    }
    app.handle_key(crossterm::event::KeyEvent::from(crossterm::event::KeyCode::F(5)));
    snapshot::check(DIR, "task_convert_nifti_done.txt", &screen_in(&mut app, dir.path()));
}
