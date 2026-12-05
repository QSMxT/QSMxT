//! The Convert tasks' wiring: their tabs and keys, the Series table being the `--dry-run --json`
//! classification, the `--subject` labels, and how a task ends (converted, then open or quit;
//! quit without converting).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::*;
use crate::app::{App, TAB_IMAGES, TAB_SERIES, TAB_SOURCE, TAB_SUBJECTS};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// A DICOM task on fixture `name`, its scan finished.
fn dicom_task(dir: &std::path::Path, name: &str, subjects: Vec<String>) -> App {
    qsmxt_io::dicom::synth::write_fixture(name, dir);
    let mut app = App::new_for_trial();
    app.start_task(&TaskSpec::ConvertDicom { dir: dir.to_path_buf(), output: None, subjects, subject_map: None, keep_uids: false }).unwrap();
    for _ in 0..500 {
        app.dicom_state.poll_scan();
        if app.dicom_state.scan_status != ScanStatus::Scanning {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.poll_convert_task(None);
    assert_eq!(app.dicom_state.scan_status, ScanStatus::Done, "{:?}", app.dicom_state.scan_error);
    app
}

/// A NIfTI task on two echoes of loose magnitude and phase images.
fn nifti_task(dir: &std::path::Path) -> App {
    let input = dir.join("loose");
    std::fs::create_dir_all(&input).unwrap();
    for e in 1..=2 {
        qsmxt_io::testutils::write_magnitude(&input.join(format!("mag_e{e}.nii.gz")));
        qsmxt_io::testutils::write_phase(&input.join(format!("phase_e{e}.nii.gz")));
    }
    let mut app = App::new_for_trial();
    app.start_task(&TaskSpec::ConvertNifti { inputs: vec![input], output: Some(dir.join("bids")) }).unwrap();
    app
}

#[test]
fn the_dicom_task_has_its_three_tabs_and_starts_on_source() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = dicom_task(dir.path(), "swi_qsm_and_magnitude", vec![]);
    assert_eq!(app.task, Task::CONVERT_DICOM);
    assert_eq!(app.task.names(), ["Source", "Series", "Subjects & output"]);
    assert_eq!(app.active_tab, TAB_SOURCE);
    assert_eq!((app.task.finish.label(), app.task.finish.quit_label()), ("Convert and exit", "Quit"));
    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(app.active_tab, TAB_SERIES);
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.active_tab, TAB_SUBJECTS);
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.active_tab, TAB_SOURCE, "Tab wraps over the task's tabs only");
}

#[test]
fn the_series_tab_lists_the_dry_run_classification_and_d_leaves_a_series_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = dicom_task(dir.path(), "swi_qsm_and_magnitude", vec![]);
    let session = app.dicom_state.session.clone().unwrap();
    let table = qsmxt_io::dicom::classification::classify(&session);
    assert_eq!(app.series_count(), table.series.len());
    app.active_tab = TAB_SERIES;
    app.handle_key(key(KeyCode::Char('d')));
    let after = qsmxt_io::dicom::classification::classify(app.dicom_state.session.as_ref().unwrap());
    assert!(after.series[0].skipped(), "d leaves the focused series out");
    app.handle_key(key(KeyCode::Char('d')));
    let back = qsmxt_io::dicom::classification::classify(app.dicom_state.session.as_ref().unwrap());
    assert_eq!(back.series[0].kind, table.series[0].kind, "d again brings it back as it was");
    // Enter chooses its role, in the Input tab's pop-up.
    app.handle_key(key(KeyCode::Enter));
    assert!(app.algo_modal.is_some());
}

#[test]
fn subject_labels_from_the_command_line_are_given_once_scanned() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::dicom::synth::write_fixture("swi_qsm_and_magnitude", dir.path());
    let patient = {
        let s = qsmxt_io::dicom::scan_dicom_directory(dir.path(), std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0))).unwrap();
        s.subjects[0].patient_id.clone()
    };
    let other = tempfile::tempdir().unwrap();
    let app = dicom_task(other.path(), "swi_qsm_and_magnitude", vec![format!("{patient}=pilot1")]);
    assert_eq!(app.dicom_state.session.as_ref().unwrap().subjects[0].label(), "pilot1");
    assert!(app.error_message.is_none(), "{:?}", app.error_message);
}

#[test]
fn quitting_a_convert_task_converts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = nifti_task(dir.path());
    app.handle_key(key(KeyCode::Char('q')));
    assert!(app.should_quit);
    assert_eq!(app.convert.as_ref().unwrap().ended, Some(Ended::Quit { failed: None }));
    assert!(!dir.path().join("bids").exists());
}

#[test]
fn the_nifti_task_converts_on_f5_once_nothing_is_missing_then_asks_what_next() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = nifti_task(dir.path());
    assert_eq!(app.task.names(), ["Source", "Images", "Subjects & output"]);
    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(app.active_tab, TAB_IMAGES);
    // Echo times and field strength are missing: F5 is refused, and nothing is written.
    app.handle_key(key(KeyCode::F(5)));
    assert!(app.error_message.as_deref().is_some_and(|e| e.starts_with("Not yet")), "{:?}", app.error_message);
    assert!(!dir.path().join("bids").exists());
    {
        let ns = &mut app.nifti_state;
        let m = ns.mapping.as_mut().unwrap();
        for f in &mut m.files {
            f.echo_time_ms = f.echo.map(|e| e as f64 * 5.0);
        }
        qsmxt_io::nifti::batch::set_field_strength(m, Some(3.0));
        ns.refresh();
    }
    app.handle_key(key(KeyCode::F(5)));
    assert!(dir.path().join("bids/dataset_description.json").exists(), "{:?}", app.error_message);
    assert_eq!(app.active_tab, TAB_SUBJECTS, "the log is on Subjects & output");
    let m = app.choice_modal.as_ref().expect("Converted: open or quit");
    assert_eq!(m.buttons, ["Open in the QSMxT TUI", "Quit"]);
    app.handle_key(key(KeyCode::Enter));
    let Some(Ended::Converted { bids_dir, open_tui, log }) = app.convert.as_ref().unwrap().ended.clone() else { panic!("not converted") };
    assert_eq!((bids_dir, open_tui), (dir.path().join("bids"), true));
    assert!(log.iter().any(|l| l.starts_with("Done: 4 images")), "{log:?}");
    assert!(app.should_quit);
}

#[test]
fn the_subjects_tab_renames_a_nifti_subject_and_sets_the_output() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = nifti_task(dir.path());
    app.active_tab = TAB_SUBJECTS;
    assert_eq!(app.output_rows(), [OutputRow::Subject(0), OutputRow::Output, OutputRow::Convert]);
    app.handle_key(key(KeyCode::Enter));
    for _ in 0..10 {
        app.handle_key(key(KeyCode::Backspace));
    }
    for c in "pilot".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.nifti_state.subjects(), ["pilot"]);
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Enter));
    for _ in 0..200 {
        app.handle_key(key(KeyCode::Backspace));
    }
    for c in "/tmp/elsewhere".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.convert_target(), std::path::PathBuf::from("/tmp/elsewhere"));
}

#[test]
fn a_convert_task_tells_the_page_what_it_is_and_takes_only_its_look_tabs_previews_and_finish() {
    let dir = tempfile::tempdir().unwrap();
    let app = nifti_task(dir.path());
    let state = crate::browser::state(&app);
    assert_eq!(state["task"], "convert-nifti");
    assert_eq!(state["tabs"], serde_json::json!(["source", "images", "subjects & output"]));
    assert_eq!(state["capabilities"], serde_json::json!(["tab", "run", "theme", "previews"]));
}
