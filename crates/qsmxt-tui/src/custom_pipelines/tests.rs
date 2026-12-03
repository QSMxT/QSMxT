use super::*;
use crossterm::event::KeyModifiers;
use qsmxt_engine::enums::BfAlgorithm;

fn key(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    app.track_pipeline(true);
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, KeyCode::Char(c));
    }
}

/// An app on the Pipeline tab with its library in `dir`.
fn app_in(dir: &std::path::Path) -> App {
    let mut app = App::new_for_trial();
    app.pipelines.library.dir = Some(dir.join("library"));
    app.active_tab = super::super::app::TAB_PIPELINE;
    app.tab_focus = false;
    app.track_pipeline(true);
    app
}

fn config(app: &App) -> PipelineConfig {
    super::super::command::config_from_app(app).unwrap()
}

/// Change one setting on the form, as editing a row does.
fn edit(app: &mut App, bf: BfAlgorithm) {
    let mut c = config(app);
    c.bg_removal.algorithm = bf;
    app.set_form_from_config(&c);
    app.track_pipeline(true);
}

/// Put the cursor on custom entry `e`.
fn highlight(app: &mut App, e: CustomEntry) {
    let k = app.custom_entries().iter().position(|x| *x == e).expect("listed");
    app.pipelines.cursor = pipelines::pipelines().len() + 1 + k;
}

fn library_files(dir: &std::path::Path) -> usize {
    fs_err::read_dir(dir.join("library")).map(|d| d.count()).unwrap_or(0)
}

/// Editing while a built-in is open makes the one untitled draft, named in the header and listed
/// first among the custom pipelines; nothing is written until it is saved with a name, which
/// opens it.
#[test]
fn editing_a_built_in_makes_the_draft_and_save_as_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    assert_eq!(app.open_pipeline_name(), None, "QSMxT's defaults are open");
    edit(&mut app, BfAlgorithm::Pdf);
    assert_eq!(app.open_pipeline_name().as_deref(), Some("Untitled pipeline"));
    assert_eq!(app.custom_entries(), [CustomEntry::New, CustomEntry::Draft]);
    assert_eq!(library_files(dir.path()), 0, "a draft is not in the library");
    highlight(&mut app, CustomEntry::Draft);
    key(&mut app, KeyCode::Char('s'));
    typed(&mut app, "PDF test");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.open_pipeline_name().as_deref(), Some("PDF test"));
    assert!(app.pipelines.library.draft.is_none());
    assert_eq!(library_files(dir.path()), 1);
    assert!(super::super::command::build_command_string(&app).contains("--variant 'PDF test'"), "it runs as its own variant");
}

/// New pipeline…: a starting point, a name, the preview, Apply: then it is open and saved as it
/// is edited.
#[test]
fn a_new_pipeline_is_created_from_a_starting_point_and_saves_as_it_is_edited() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    highlight(&mut app, CustomEntry::New);
    key(&mut app, KeyCode::Enter);
    let picker = app.algo_modal.as_mut().expect("the starting points");
    picker.cursor = 0; // QSMxT's defaults
    key(&mut app, KeyCode::Enter);
    typed(&mut app, "Mine");
    key(&mut app, KeyCode::Enter);
    assert!(app.pipelines.preview.is_some(), "loading goes through the preview");
    assert_eq!(library_files(dir.path()), 0, "nothing before Apply");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.open_pipeline_name().as_deref(), Some("Mine"));
    let path = dir.path().join("library/mine.toml");
    assert!(path.exists());
    edit(&mut app, BfAlgorithm::Lbv);
    let saved = qsmxt_io::library::read(&path, Place::Library).unwrap();
    assert_eq!(saved.config.bg_removal.algorithm, BfAlgorithm::Lbv, "saved as it was edited");
    // Undo goes back to the settings it was opened with, asked in the page.
    key(&mut app, KeyCode::Char('u'));
    assert!(app.choice_modal.is_some());
    key(&mut app, KeyCode::Enter);
    assert_eq!(config(&app).bg_removal.algorithm, PipelineConfig::default().bg_removal.algorithm);
}

/// Delete asks in the page; renaming, duplicating and deleting change only the library.
#[test]
fn rename_duplicate_and_delete_with_an_in_page_question() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    qsmxt_io::library::save_in(&dir.path().join("library"), "One", "", &PipelineConfig::default(), false).unwrap();
    app.refresh_custom(true);
    highlight(&mut app, CustomEntry::Saved(0));
    key(&mut app, KeyCode::Char('n'));
    for _ in 0..3 { key(&mut app, KeyCode::Backspace); }
    typed(&mut app, "Two");
    key(&mut app, KeyCode::Enter);
    assert!(dir.path().join("library/two.toml").exists() && !dir.path().join("library/one.toml").exists());
    key(&mut app, KeyCode::Char('c'));
    key(&mut app, KeyCode::Enter);
    assert_eq!(library_files(dir.path()), 2, "the copy");
    highlight(&mut app, CustomEntry::Saved(0));
    key(&mut app, KeyCode::Char('x'));
    assert!(app.choice_modal.is_some(), "asked in the page");
    key(&mut app, KeyCode::Esc);
    assert_eq!(library_files(dir.path()), 2, "Esc keeps it");
    key(&mut app, KeyCode::Char('x'));
    key(&mut app, KeyCode::Enter);
    assert_eq!(library_files(dir.path()), 1);
}

/// The draft survives closing the TUI: the last session keeps it, with what it started from.
#[test]
fn the_draft_survives_through_the_last_session() {
    let _s = crate::tips::TestSettings::new();
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    edit(&mut app, BfAlgorithm::Pdf);
    app.keep_session(true);
    let mut again = app_in(dir.path());
    again.offer_last_session();
    again.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(again.open_pipeline_name().as_deref(), Some("Untitled pipeline"));
    let d = again.pipelines.library.draft.as_ref().expect("the draft");
    assert_eq!((d.from, d.config.bg_removal.algorithm), (pipelines::QSMXT_DEFAULTS, BfAlgorithm::Pdf));
}

/// Editing a built-in while the draft holds other edits asks first: Cancel takes the edit back,
/// Discard makes the new edits the draft, Save as… names the old draft and then makes the new
/// edits the draft. The draft is never replaced silently.
#[test]
fn editing_a_built_in_with_a_draft_asks_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    edit(&mut app, BfAlgorithm::Pdf);
    // Back to a built-in (as Apply on it does), then edit it.
    app.opened(Opened::BuiltIn(pipelines::QSMXT_DEFAULTS));
    let built_in = PipelineConfig::default();
    app.load_into_form(&built_in).unwrap();
    app.track_pipeline(true);
    let ask = |app: &mut App| {
        edit(app, BfAlgorithm::Lbv);
        assert!(app.choice_modal.as_ref().is_some_and(|m| m.text.contains("Save the untitled pipeline first?")));
        assert_eq!(app.pipelines.library.draft.as_ref().unwrap().config.bg_removal.algorithm, BfAlgorithm::Pdf, "not replaced");
    };
    ask(&mut app);
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)); // Cancel
    app.track_pipeline(true);
    assert_eq!(config(&app).bg_removal.algorithm, built_in.bg_removal.algorithm, "Cancel takes the edit back");
    assert_eq!(app.pipelines.library.draft.as_ref().unwrap().config.bg_removal.algorithm, BfAlgorithm::Pdf);

    ask(&mut app);
    app.choice_modal.as_mut().unwrap().cursor = 0; // Save as…
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.active_tab, super::super::app::TAB_PIPELINE, "the name is typed on the Pipeline tab");
    typed(&mut app, "Old draft");
    key(&mut app, KeyCode::Enter);
    assert_eq!(library_files(dir.path()), 1, "the old draft is saved");
    assert_eq!(app.pipelines.library.draft.as_ref().unwrap().config.bg_removal.algorithm, BfAlgorithm::Lbv);
    assert_eq!(app.open_pipeline_name().as_deref(), Some("Untitled pipeline"));
}

/// F5 with a saved pipeline open whose variant holds results made with other settings asks:
/// Replace results runs with --replace; Keep both runs as "<name> (2)" from the same pipeline.
#[test]
fn f5_on_an_edited_saved_pipeline_asks_what_to_do_with_its_results() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    edit(&mut app, BfAlgorithm::Pdf);
    highlight(&mut app, CustomEntry::Draft);
    key(&mut app, KeyCode::Char('s'));
    typed(&mut app, "Mine");
    key(&mut app, KeyCode::Enter);
    let bids = dir.path().join("bids");
    fs_err::create_dir_all(&bids).unwrap();
    app.form.bids_dir = bids.display().to_string();
    // Results of "Mine" made with other settings.
    let v = qsmxt_io::variants::Variant::new("Mine").unwrap();
    let vdir = qsmxt_io::variants::claim(&bids, &v, &PipelineConfig::default(), false).unwrap();
    fs_err::write(vdir.join("pipeline_config.toml"), PipelineConfig::default().to_toml().unwrap()).unwrap();

    app.try_run();
    assert!(!app.should_run);
    let m = app.choice_modal.as_ref().expect("asked");
    assert!(m.text.starts_with("Mine's results were made with different settings") && m.text.contains("PDF"), "{}", m.text);
    app.choice_modal.as_mut().unwrap().cursor = 1; // Keep both
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.should_run);
    let cmd = super::super::command::build_command_string(&app);
    assert!(cmd.contains("--variant 'Mine (2)'") && cmd.contains("--from-pipeline Mine"), "{cmd}");

    app.should_run = false;
    app.pipelines.library.run_as = None;
    app.try_run();
    app.choice_modal.as_mut().unwrap().cursor = 0; // Replace results
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.should_run);
    let cmd = super::super::command::build_command_string(&app);
    assert!(cmd.contains("--variant Mine --replace"), "{cmd}");
}
