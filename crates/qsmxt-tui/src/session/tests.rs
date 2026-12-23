use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn config(app: &App) -> PipelineConfig {
    crate::command::config_from_app(app).unwrap()
}

/// A form with one setting changed and a BIDS directory.
fn changed_app() -> App {
    let mut app = App::new_for_trial();
    let mut c = PipelineConfig::default();
    c.bg_removal.algorithm = qsmxt_engine::enums::BfAlgorithm::Pdf;
    app.set_form_from_config(&c);
    app.form.bids_dir = "/data/study/bids".into();
    assert_eq!(config(&app).bg_removal.algorithm, qsmxt_engine::enums::BfAlgorithm::Pdf);
    app
}

/// The form's settings and Input paths go through the file and come back on Restore.
#[test]
fn the_form_round_trips_through_the_last_session() {
    let _s = crate::tips::TestSettings::new();
    let before = changed_app();
    let mut before = before;
    before.keep_session(true);

    let mut app = App::new_for_trial();
    app.offer_last_session();
    let m = app.choice_modal.as_ref().expect("the last session is offered");
    assert!(m.text.contains("1 setting differs from the defaults"), "{}", m.text);
    assert_eq!(app.top_modal(), Some(crate::app::ModalKind::Choice));
    app.handle_key(key(KeyCode::Enter));
    assert!(app.choice_modal.is_none());
    assert_eq!(config(&app), config(&before));
    assert_eq!(app.form.bids_dir, "/data/study/bids");
}

/// A last session that a fresh form would give anyway is not offered.
#[test]
fn the_offer_appears_only_when_the_session_differs_from_a_fresh_form() {
    let _s = crate::tips::TestSettings::new();
    let mut app = App::new_for_trial();
    app.offer_last_session();
    assert!(app.choice_modal.is_none(), "no file, no offer");
    app.keep_session(true);
    let mut app = App::new_for_trial();
    app.offer_last_session();
    assert!(app.choice_modal.is_none(), "QSMxT's defaults and no paths, no offer");
}

/// Nothing is applied without Restore, and the last session is not overwritten while the offer
/// is open: quitting then keeps it for the next launch.
#[test]
fn nothing_is_applied_or_overwritten_without_restore() {
    let _s = crate::tips::TestSettings::new();
    changed_app().keep_session(true);
    let mut app = App::new_for_trial();
    app.offer_last_session();
    app.keep_session(true);
    assert_eq!(load().unwrap().paths.bids_dir, "/data/study/bids", "kept while the offer is open");
    app.handle_key(key(KeyCode::Right));
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(config(&app), PipelineConfig::default(), "Start fresh changes nothing");
    assert!(app.form.bids_dir.is_empty());
    app.keep_session(true);
    assert!(load().unwrap().paths.bids_dir.is_empty(), "the new session is kept once answered");
}

/// A change is written a second after it, not on every frame.
#[test]
fn a_change_is_written_after_a_pause() {
    let _s = crate::tips::TestSettings::new();
    let mut app = App::new_for_trial();
    app.keep_session(false);
    assert!(load().is_none(), "not at once");
    app.session.changed_at = Some(Instant::now() - DEBOUNCE);
    app.keep_session(false);
    assert!(load().is_some());
}

/// A restored session's Config file field is not loaded again: the form it restores already has
/// the file's settings and the changes made after loading it.
#[test]
fn a_restored_settings_file_is_not_loaded_over_later_changes() {
    let _s = crate::tips::TestSettings::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.toml");
    fs_err::write(&path, "[bg_removal]\nalgorithm = \"lbv\"\n").unwrap();
    let mut before = changed_app();
    before.form.config_file = path.display().to_string();
    before.prepare_frame();
    assert_eq!(config(&before).bg_removal.algorithm, qsmxt_engine::enums::BfAlgorithm::Lbv);
    let mut later = PipelineConfig::default();
    later.bg_removal.algorithm = qsmxt_engine::enums::BfAlgorithm::Pdf;
    before.set_form_from_config(&later);
    before.keep_session(true);

    let mut app = App::new_for_trial();
    app.offer_last_session();
    app.handle_key(key(KeyCode::Enter));
    app.prepare_frame();
    assert_eq!(config(&app).bg_removal.algorithm, qsmxt_engine::enums::BfAlgorithm::Pdf, "the change made after loading stays");
    assert_eq!(app.run_refusal().filter(|w| w.contains("is not loaded")), None);
}
