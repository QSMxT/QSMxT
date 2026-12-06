//! The tasks' wiring: which tabs a task shows and how its keys reach them, and how a Design task
//! saves or discards its pipeline.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::*;
use crate::app::{App, TAB_METHODS, TAB_PIPELINE, TAB_RECONSTRUCTION};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

/// A Design task for a new pipeline, saving to a library in `lib`.
fn new_design(lib: &std::path::Path, from: Option<&str>) -> App {
    let mut app = App::new_for_trial();
    app.pipelines.library.dir = Some(lib.to_path_buf());
    app.start_task(&TaskSpec::NewPipeline { bids: None, from: from.map(str::to_string) }).unwrap();
    app
}

/// Change one setting of the form.
fn change_something(app: &mut App) {
    app.set_field_select("inversion.algorithm", 7);
}

#[test]
fn the_run_task_has_every_tab_and_runs() {
    let app = App::new_for_trial();
    assert_eq!(app.task, Task::RUN);
    assert_eq!(app.task.names(), crate::app::TAB_NAMES[..6].to_vec());
    assert_eq!(app.task.finish.label(), "Run");
}

#[test]
fn a_design_task_shows_the_pipeline_reconstruction_and_methods_tabs() {
    let lib = tempfile::tempdir().unwrap();
    let mut app = new_design(lib.path(), None);
    assert_eq!(app.active_tab, TAB_PIPELINE);
    assert_eq!(app.task.names(), ["Pipeline", "Reconstruction", "Methods"]);
    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(app.active_tab, TAB_RECONSTRUCTION);
    app.tab_focus = true;
    app.handle_key(key(KeyCode::Right));
    assert_eq!(app.active_tab, TAB_METHODS);
    app.handle_key(key(KeyCode::Right));
    assert_eq!(app.active_tab, TAB_PIPELINE, "Tab wraps within the task's tabs");
    app.handle_key(key(KeyCode::Char('4')));
    assert_eq!(app.active_tab, TAB_PIPELINE, "there is no fourth tab");
    assert!(app.custom_entries().is_empty(), "no other pipeline is listed to open");
}

#[test]
fn save_and_exit_names_the_new_pipeline_and_saves_it_to_the_library() {
    let lib = tempfile::tempdir().unwrap();
    let mut app = new_design(lib.path(), Some("medi-toolbox"));
    assert_eq!(app.design_header().unwrap(), "New pipeline (from MEDI toolbox)");
    change_something(&mut app);
    app.handle_key(key(KeyCode::F(5)));
    assert!(app.choice_modal.as_ref().is_some_and(|m| m.input.is_some()), "F5 asks for a name");
    type_text(&mut app, "My MEDI");
    app.handle_key(key(KeyCode::Enter));
    assert!(app.should_quit);
    let path = lib.path().join("my-medi.toml");
    assert_eq!(app.design.as_ref().unwrap().done, Some(Done::Saved { name: "My MEDI".into(), path: path.clone() }));
    let saved = library::read(&path, library::Place::Library).unwrap();
    assert_eq!(saved.config.inversion.algorithm, qsmxt_engine::QsmAlgorithm::Medi);
}

#[test]
fn a_name_that_cannot_be_used_is_asked_for_again() {
    let lib = tempfile::tempdir().unwrap();
    let mut app = new_design(lib.path(), None);
    app.handle_key(key(KeyCode::F(5)));
    type_text(&mut app, "medi-toolbox");
    app.handle_key(key(KeyCode::Enter));
    assert!(!app.should_quit);
    let m = app.choice_modal.as_ref().expect("asked again");
    assert!(m.text.contains("built-in"), "{}", m.text);
    assert_eq!(m.input.as_deref(), Some("medi-toolbox"));
}

#[test]
fn quitting_without_changes_discards_at_once() {
    let lib = tempfile::tempdir().unwrap();
    let mut app = new_design(lib.path(), None);
    app.handle_key(key(KeyCode::Char('q')));
    assert!(app.should_quit);
    assert_eq!(app.design.as_ref().unwrap().done, Some(Done::Discarded));
}

#[test]
fn quitting_with_changes_asks_before_discarding() {
    let lib = tempfile::tempdir().unwrap();
    let mut app = new_design(lib.path(), None);
    change_something(&mut app);
    app.handle_key(key(KeyCode::Char('q')));
    assert!(!app.should_quit);
    assert_eq!(app.choice_modal.as_ref().unwrap().buttons, ["Discard", "Keep editing"]);
    app.handle_key(key(KeyCode::Esc));
    assert!(!app.should_quit, "Esc keeps editing");
    app.handle_key(key(KeyCode::Char('q')));
    app.handle_key(key(KeyCode::Enter));
    assert!(app.should_quit);
    assert_eq!(app.design.as_ref().unwrap().done, Some(Done::Discarded));
    assert_eq!(std::fs::read_dir(lib.path()).unwrap().count(), 0, "nothing written");
}

#[test]
fn editing_writes_the_pipeline_back_to_its_own_file_only_on_save() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = library::save_in(dir.path(), "Mine", "for tests", &qsmxt_engine::PipelineConfig::default(), false).unwrap();
    let mut app = App::new_for_trial();
    app.start_task(&TaskSpec::EditPipeline { name: s.path.to_string_lossy().into(), bids: None }).unwrap();
    assert_eq!(app.design_header().unwrap(), "Mine");
    change_something(&mut app);
    app.track_pipeline(true);
    assert_ne!(library::read(&s.path, library::Place::File).unwrap().config.inversion.algorithm,
               qsmxt_engine::QsmAlgorithm::Medi, "not saved while it changes");
    app.handle_key(key(KeyCode::F(5)));
    assert!(app.should_quit, "an edited pipeline is saved at once");
    let back = library::read(&s.path, library::Place::File).unwrap();
    assert_eq!(back.config.inversion.algorithm, qsmxt_engine::QsmAlgorithm::Medi);
    assert_eq!(back.header.description, "for tests");
}

#[test]
fn a_built_in_pipeline_cannot_be_edited() {
    let mut app = App::new_for_trial();
    let e = app.start_task(&TaskSpec::EditPipeline { name: "medi-toolbox".into(), bids: None }).unwrap_err();
    assert!(e.contains("pipelines new --tui --from medi-toolbox"), "{e}");
}

/// Click the first place `text` is drawn (a frame drawn first, recording where things are).
fn click(app: &mut App, text: &str) {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    app.prepare_frame();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    let buf = t.backend().buffer();
    let screen: Vec<String> = (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()).collect();
    let (y, line) = screen.iter().enumerate().find(|(_, l)| l.contains(text)).unwrap_or_else(|| panic!("{text} is not drawn:\n{}", screen.join("\n")));
    let x = line[..line.find(text).unwrap()].chars().count() as u16 + 1;
    app.handle_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y as u16, modifiers: KeyModifiers::NONE });
}

#[test]
fn the_finish_box_buttons_do_what_f5_and_q_do() {
    let lib = tempfile::tempdir().unwrap();
    let mut app = new_design(lib.path(), None);
    app.tip_modal = None;
    click(&mut app, "[ Save and exit ]");
    assert!(app.choice_modal.as_ref().is_some_and(|m| m.input.is_some()), "Save and exit asks for a name, as F5 does");
    app.handle_key(key(KeyCode::Esc));
    click(&mut app, "[ Discard ]");
    assert!(app.should_quit);
    assert_eq!(app.design.as_ref().unwrap().done, Some(Done::Discarded));
}

#[test]
fn the_command_previews_run_button_does_what_f5_does() {
    let mut app = App::new_for_trial();
    app.tip_modal = None;
    click(&mut app, "▶ Run");
    assert!(!app.should_run);
    assert_eq!(app.error_message.as_deref(), Some("BIDS directory is required"), "refused as F5 is");
    app.error_message = None;
    app.form.bids_dir = "/data/x".into();
    click(&mut app, "▶ Run");
    assert!(app.should_run, "{:?}", app.error_message);
}
