//! The Input tab: the example dataset, the BIDS run tree, NIfTI and DICOM, the input mode.

use super::*;

// ─── Example-dataset input mode ───

/// An app parked in Example mode with focus on the picker.
fn example_app() -> App {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.input_mode = InputMode::Example;
    app.active_field = App::INPUT_IO_FIELDS;
    app
}

#[test]
fn example_state_starts_on_the_button_with_the_default_ticked() {
    let app = example_app();
    assert_eq!(app.example_state.cursor, ExampleState::BUTTON);
    let picked = app.example_state.selected_examples();
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].id, qsmxt_io::example::DEFAULT_ID);
    assert_eq!(app.example_state.selected_bytes(), picked[0].bytes);
}

#[test]
fn example_picker_navigates_and_ticks() {
    let mut app = example_app();

    // Down from the button walks into the list, one row at a time; Space ticks a second
    // acquisition.
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.example_state.acquisition(), Some(1));
    app.handle_key(key(KeyCode::Char(' ')));
    assert_eq!(app.example_state.selected_examples().len(), 2);

    // Space again unticks it.
    app.handle_key(key(KeyCode::Char(' ')));
    assert_eq!(app.example_state.selected_examples().len(), 1);

    // Down cannot walk past the last acquisition.
    for _ in 0..=ExampleState::last_row() {
        app.handle_key(key(KeyCode::Down));
    }
    assert_eq!(app.example_state.cursor, ExampleState::last_row());
}

/// From the IO fields, Down reaches the button, and the next Down the first acquisition.
#[test]
fn example_picker_is_walked_in_the_order_it_is_drawn() {
    let mut app = example_app();
    app.active_field = App::INPUT_IO_FIELDS - 1;
    app.handle_key(key(KeyCode::Down));
    assert_eq!((app.active_field, app.example_state.cursor), (App::INPUT_IO_FIELDS, ExampleState::BUTTON));
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.example_state.acquisition(), Some(0));
    assert_eq!(qsmxt_io::example::EXAMPLES[0].id, "prisma-bridge-run1");
}

#[test]
fn example_picker_returns_to_the_io_fields_from_the_top() {
    let mut app = example_app();
    app.example_state.cursor = ExampleState::BUTTON;
    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.active_field, App::INPUT_IO_FIELDS - 1);
}

#[test]
fn example_download_refuses_an_empty_selection() {
    let mut app = example_app();
    app.example_state.selected = vec![false; qsmxt_io::example::EXAMPLES.len()];
    app.handle_key(key(KeyCode::Enter)); // cursor starts on the button
    assert_eq!(app.example_state.status, ConvertStatus::Idle);
    assert!(
        app.error_message.as_deref().unwrap_or("").contains("Select at least one"),
        "{:?}",
        app.error_message
    );
}

#[test]
fn example_reset_is_blocked_while_a_download_runs() {
    // Resetting mid-fetch would orphan the worker thread mid-write.
    let mut app = example_app();
    app.example_state.status = ConvertStatus::Converting;
    app.example_state.output_dir = "somewhere".to_string();
    app.handle_key(key(KeyCode::Char('r')));
    assert_eq!(app.example_state.output_dir, "somewhere", "state must survive");
    assert!(app.error_message.is_some());
}

#[test]
fn example_reset_clears_state_when_idle() {
    let mut app = example_app();
    app.example_state.output_dir = "somewhere".to_string();
    app.example_state.cursor = 1;
    app.handle_key(key(KeyCode::Char('r')));
    assert!(app.example_state.output_dir.is_empty());
    assert_eq!(app.example_state.cursor, ExampleState::BUTTON);
}

#[test]
fn example_dataset_dir_defaults_and_expands_tilde() {
    let mut app = example_app();
    assert_eq!(app.example_state.resolved_dir(), std::path::PathBuf::from(EXAMPLE_DEFAULT_DIR));

    app.example_state.output_dir = "  ~/data/example  ".to_string();
    if let Some(home) = std::env::var_os("HOME") {
        assert_eq!(
            app.example_state.resolved_dir(),
            std::path::Path::new(&home).join("data/example")
        );
    }

    app.example_state.output_dir = "/abs/path".to_string();
    assert_eq!(app.example_state.resolved_dir(), std::path::PathBuf::from("/abs/path"));
}

#[test]
fn example_poll_is_inert_without_a_worker() {
    let mut app = example_app();
    assert!(app.example_state.poll().is_none());
    assert!(app.example_state.progress().is_none());
}

#[test]
fn example_mode_blocks_a_run_until_the_dataset_exists() {
    let mut app = example_app();
    app.form.bids_dir = "/some/dir".to_string();
    app.try_run();
    assert!(!app.should_run);
    assert!(
        app.error_message.as_deref().unwrap_or("").contains("Download the example dataset"),
        "{:?}",
        app.error_message
    );
}

#[test]
fn example_mode_edits_the_dataset_dir_not_the_bids_dir() {
    // Field 1 in Example mode is the dataset directory; the pipeline's own output
    // directory stays on field 2, unlike the DICOM/NIfTI modes.
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.input_mode = InputMode::Example;
    app.active_field = 1;
    app.handle_key(key(KeyCode::Enter));
    for c in "mydata".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    assert_eq!(app.example_state.output_dir, "mydata");
    assert!(app.form.bids_dir.is_empty(), "the BIDS dir must not be touched");
}

#[test]
fn input_mode_cycles_through_all_four_modes() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = 0;
    let seen: Vec<InputMode> = (0..4)
        .map(|_| {
            step(&mut app, 1);
            app.input_mode
        })
        .collect();
    assert_eq!(
        seen,
        vec![InputMode::NIfTI, InputMode::DicomToBids, InputMode::Example, InputMode::Bids]
    );
}

// --- Filter tree tests ---

#[test]
fn test_filter_state_default() {
    let fs = super::FilterTreeState::default();
    assert!(fs.tree.is_none());
    assert_eq!(fs.include_pattern, "*");
    assert!(fs.exclude_pattern.is_empty());
    assert_eq!(fs.focus, super::FilterFocus::Include);
}

#[test]
fn test_filter_scan_with_bids() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_multi_echo_bids(dir.path());
    let mut fs = super::FilterTreeState::default();
    fs.maybe_rescan(dir.path().to_str().unwrap());
    assert!(fs.tree.is_some());
    let tree = fs.tree.as_ref().unwrap();
    assert_eq!(tree.subjects.len(), 1);
    assert_eq!(tree.subjects[0].name, "1");
}

#[test]
fn test_filter_scan_empty_dir() {
    let dir = tempfile::tempdir().unwrap();
    let mut fs = super::FilterTreeState::default();
    fs.maybe_rescan(dir.path().to_str().unwrap());
    // Tree may be Some with empty subjects, or None
    if let Some(ref tree) = fs.tree {
        assert!(tree.subjects.is_empty());
    }
}

#[test]
fn test_filter_scan_caches() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_single_echo_bids(dir.path());
    let mut fs = super::FilterTreeState::default();
    let path = dir.path().to_str().unwrap();
    fs.maybe_rescan(path);
    assert!(fs.tree.is_some());
    // Second call should not rescan
    fs.maybe_rescan(path);
    assert_eq!(fs.scanned_bids_dir.as_deref(), Some(path));
}

#[test]
fn test_filter_navigation() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_single_echo_bids(dir.path());
    let mut fs = super::FilterTreeState::default();
    fs.maybe_rescan(dir.path().to_str().unwrap());

    assert_eq!(fs.focus, super::FilterFocus::Include);
    fs.focus_next(); // -> Exclude
    assert_eq!(fs.focus, super::FilterFocus::Exclude);
    fs.focus_next(); // -> orientation group pattern
    assert_eq!(fs.focus, super::FilterFocus::OrientationGroup);
    // With no pattern set, its settings rows are skipped entirely — the single-orientation
    // majority should not have to tab past a feature they are not using.
    fs.focus_next(); // -> tree node 0 (subject)
    assert!(matches!(fs.focus, super::FilterFocus::TreeNode(0)));
    fs.focus_next(); // -> tree node 1 (run)
    fs.focus_next(); // -> NumEchoes
    assert_eq!(fs.focus, super::FilterFocus::NumEchoes);
    fs.focus_next(); // stays at NumEchoes
    assert_eq!(fs.focus, super::FilterFocus::NumEchoes);
    fs.focus_prev(); // back up
    assert!(matches!(fs.focus, super::FilterFocus::TreeNode(_)));
}

#[test]
fn test_filter_toggle_run() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_single_echo_bids(dir.path());
    let mut fs = super::FilterTreeState::default();
    fs.maybe_rescan(dir.path().to_str().unwrap());

    // Navigate to the run leaf
    fs.focus_next(); // orientation group pattern
    fs.focus_next(); // subject
    fs.focus_next(); // run leaf
    let tree = fs.tree.as_ref().unwrap();
    assert!(tree.subjects[0].runs[0].selected);
    fs.toggle_focused();
    let tree = fs.tree.as_ref().unwrap();
    assert!(!tree.subjects[0].runs[0].selected);
}

/// ←/→ on a run walks it through no group, each group of its session as a member and as
/// the reference, and a new group; the groups are kept as a `runs:` pattern. A typed
/// pattern's groups are where it starts.
#[test]
fn arrows_give_runs_their_orientation_groups() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_multi_orientation_bids(dir.path());
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.form.bids_dir = dir.path().to_string_lossy().into_owned();
    app.filter_state.maybe_rescan(&app.form.bids_dir.clone());
    app.active_field = App::INPUT_IO_FIELDS;
    let rows = app.filter_state.visible_rows();
    let runs: Vec<usize> = (0..rows.len()).filter(|&i| matches!(rows[i], TreeRow::Run { .. })).collect();
    let press = |app: &mut App, i: usize, code: KeyCode| {
        app.filter_state.focus = FilterFocus::TreeNode(i);
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    };
    let slot = |app: &mut App, i: usize| {
        app.filter_state.focus = FilterFocus::TreeNode(i);
        let (slots, now) = app.filter_state.orientation_slots("").unwrap();
        slots[now]
    };
    // → puts the first run in a new group; the next run's → joins it, then is its reference.
    press(&mut app, runs[0], KeyCode::Right);
    assert_eq!(slot(&mut app, runs[0]), OrientationSlot::New);
    press(&mut app, runs[1], KeyCode::Right);
    assert_eq!(slot(&mut app, runs[1]), OrientationSlot::Member(0));
    let preview = app.filter_state.orientation_preview("");
    assert_eq!(preview.groups.len(), 1);
    press(&mut app, runs[1], KeyCode::Right);
    assert_eq!(slot(&mut app, runs[1]), OrientationSlot::Reference(0));
    assert_eq!(app.filter_state.orientation_groups("")[0][0], app.filter_state.orientation_preview("").order[runs_order(&app, runs[1])]);
    // → again: a second group of its own; ← back.
    press(&mut app, runs[1], KeyCode::Right);
    assert_eq!(slot(&mut app, runs[1]), OrientationSlot::New);
    press(&mut app, runs[1], KeyCode::Left);
    assert_eq!(slot(&mut app, runs[1]), OrientationSlot::Reference(0));
    // ← all the way: out of every group, and with nothing grouped, off.
    for run in [runs[1], runs[0]] {
        for _ in 0..4 {
            press(&mut app, run, KeyCode::Left);
        }
        assert_eq!(slot(&mut app, run), OrientationSlot::None);
    }
    assert!(app.filter_state.orientation_group.is_empty(), "{}", app.filter_state.orientation_group);

    // From a typed pattern, the arrows start with what it grouped.
    app.filter_state.orientation_group = "*acq-dir*".into();
    let grouped = app.filter_state.orientation_preview("").member_of.len();
    let member = runs.iter().copied().find(|&i| slot(&mut app, i) != OrientationSlot::None).unwrap();
    press(&mut app, member, KeyCode::Left);
    assert!(app.filter_state.orientation_group.starts_with("runs:"));
    let listed: usize = app.filter_state.orientation_groups("").iter().map(Vec::len).sum();
    assert_eq!(listed, grouped);
    assert!(qsmxt_io::bids::orientation::parse_pattern(&app.filter_state.orientation_group).unwrap().is_some());

    // ←/→ on a subject or session still collapses and expands it.
    let subject = (0..rows.len()).find(|&i| matches!(rows[i], TreeRow::Subject(_))).unwrap();
    let before = app.filter_state.visible_rows().len();
    press(&mut app, subject, KeyCode::Left);
    assert!(app.filter_state.visible_rows().len() < before);
}

/// The position of the run at tree row `i` among the selected runs.
fn runs_order(app: &App, i: usize) -> usize {
    let rows = app.filter_state.visible_rows();
    let TreeRow::Run { sub, ses, run } = rows[i] else { panic!() };
    let tree = app.filter_state.tree.as_ref().unwrap();
    let key = match ses {
        Some(sei) => &tree.subjects[sub].sessions[sei].runs[run].key_string,
        None => &tree.subjects[sub].runs[run].key_string,
    };
    app.filter_state.orientation_preview("").order.iter().position(|k| k == key).unwrap()
}

/// The Input tab keeps only the pattern: its settings are on QSM → COSMOS/STI, so
/// focus goes from the pattern straight to the tree, set or not.
#[test]
fn the_input_tab_has_only_the_orientation_pattern() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_single_echo_bids(dir.path());
    let mut fs = super::FilterTreeState::default();
    fs.maybe_rescan(dir.path().to_str().unwrap());
    for pattern in ["*acq-dir*", ""] {
        fs.orientation_group = pattern.into();
        fs.focus = super::FilterFocus::OrientationGroup;
        fs.focus_next();
        assert!(matches!(fs.focus, super::FilterFocus::TreeNode(0)));
        fs.focus_prev();
        assert_eq!(fs.focus, super::FilterFocus::OrientationGroup);
    }
}

/// The preview is the safety feature: it has to report a bad pattern rather than
/// silently matching nothing.
#[test]
fn orientation_preview_reports_a_bad_pattern() {
    let mut fs = super::FilterTreeState {
        orientation_group: "chunk".into(),
        ..Default::default()
    };
    let preview = fs.orientation_preview("");
    assert!(preview.error.unwrap().contains("chunk"));

    fs.orientation_group = "re:(a)(b)".into();
    assert!(fs.orientation_preview("").error.is_some());
}

#[test]
fn orientation_preview_is_empty_when_off() {
    let fs = super::FilterTreeState::default();
    let preview = fs.orientation_preview("");
    assert!(preview.error.is_none());
    assert!(preview.groups.is_empty());
}

#[test]
fn the_orientation_grouping_is_none_until_a_pattern_is_set() {
    let mut fs = super::FilterTreeState::default();
    assert_eq!(fs.orientation_group_by(), None);
    fs.orientation_group = "  acq  ".into();
    assert_eq!(fs.orientation_group_by().as_deref(), Some("acq"), "the pattern is trimmed");
}

#[test]
fn test_filter_select_all_none() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_multi_echo_bids(dir.path());
    let mut fs = super::FilterTreeState::default();
    fs.maybe_rescan(dir.path().to_str().unwrap());

    let tree = fs.tree.as_mut().unwrap();
    tree.set_all(false);
    assert_eq!(tree.selected_runs(), 0);
    tree.set_all(true);
    assert_eq!(tree.selected_runs(), tree.total_runs());
}



#[test]
fn test_filter_collapse() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_single_echo_bids(dir.path());
    let mut fs = super::FilterTreeState::default();
    fs.maybe_rescan(dir.path().to_str().unwrap());

    let rows_before = fs.visible_rows().len();
    fs.focus = super::FilterFocus::TreeNode(0); // subject node
    fs.toggle_collapse();
    let rows_after = fs.visible_rows().len();
    assert!(rows_after < rows_before, "Collapsing should hide children");

    // Expand again
    fs.toggle_collapse();
    assert_eq!(fs.visible_rows().len(), rows_before);
}

// --- Right arrow on non-select does nothing ---

#[test]
fn test_left_right_on_text_field_does_nothing() {
    let mut app = App::new();
    app.active_field = 0; // Text field
    app.handle_key(key(KeyCode::Left));
    app.handle_key(key(KeyCode::Right));
    // No crash, no state change
    assert_eq!(app.active_field, 0);
}

// --- Cursor doesn't go below Config File when no BIDS tree ---

#[test]
fn test_input_tab_no_tree_cursor_stays() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = 3; // Config File (field 0=mode, 1=bids_dir, 2=output_dir, 3=config)
    // No BIDS tree loaded
    assert!(app.filter_state.tree.is_none());
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.active_field, 3); // Should stay on Config File
}

// --- NIfTI mode tests ---

#[test]
fn test_nifti_mode_switching() {
    let mut app = App::new();
    assert_eq!(app.input_mode, InputMode::Bids);
    // Field 0 is the mode selector; Right arrow cycles Bids -> NIfTI
    app.active_field = 0;
    step(&mut app, 1);
    assert_eq!(app.input_mode, InputMode::NIfTI);
}

#[test]
fn test_dicom_mode_switching() {
    let mut app = App::new();
    assert_eq!(app.input_mode, InputMode::Bids);
    app.active_field = 0;
    // Right twice: Bids -> NIfTI -> DicomToBids
    step(&mut app, 1);
    step(&mut app, 1);
    assert_eq!(app.input_mode, InputMode::DicomToBids);
}

#[test]
fn test_dicom_state_default_focus() {
    let ds = DicomConvertState::default();
    assert_eq!(ds.focus, DicomFocus::Series(0));
}

// ========== Filter tree key handler tests ==========

#[test]
fn test_filter_enter_include_editing() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS; // in filter tree area
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.focus = FilterFocus::Include;
    app.handle_key(key(KeyCode::Enter));
    assert!(app.filter_state.include_editing);
}

#[test]
fn test_filter_enter_exclude_editing() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.focus = FilterFocus::Exclude;
    app.handle_key(key(KeyCode::Enter));
    assert!(app.filter_state.exclude_editing);
}

#[test]
fn test_filter_type_in_include() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.focus = FilterFocus::Include;
    app.filter_state.include_editing = true;
    app.filter_state.include_pattern.clear();
    app.filter_state.include_cursor = 0;
    app.handle_key(key(KeyCode::Char('s')));
    app.handle_key(key(KeyCode::Char('u')));
    app.handle_key(key(KeyCode::Char('b')));
    assert_eq!(app.filter_state.include_pattern, "sub");
    assert_eq!(app.filter_state.include_cursor, 3);
}

#[test]
fn test_filter_esc_stops_include_editing() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.include_editing = true;
    app.handle_key(key(KeyCode::Esc));
    assert!(!app.filter_state.include_editing);
    assert!(!app.should_quit);
}

#[test]
fn test_filter_enter_stops_include_editing_and_applies() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.include_editing = true;
    app.filter_state.include_pattern = "sub-1*".to_string();
    app.handle_key(key(KeyCode::Enter));
    assert!(!app.filter_state.include_editing);
}

#[test]
fn test_filter_type_in_exclude() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.focus = FilterFocus::Exclude;
    app.filter_state.exclude_editing = true;
    app.filter_state.exclude_cursor = 0;
    app.handle_key(key(KeyCode::Char('x')));
    assert_eq!(app.filter_state.exclude_pattern, "x");
}

#[test]
fn test_filter_text_backspace() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.include_editing = true;
    app.filter_state.include_pattern = "abc".to_string();
    app.filter_state.include_cursor = 3;
    app.handle_key(key(KeyCode::Backspace));
    assert_eq!(app.filter_state.include_pattern, "ab");
    assert_eq!(app.filter_state.include_cursor, 2);
}

#[test]
fn test_filter_text_delete() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.include_editing = true;
    app.filter_state.include_pattern = "abc".to_string();
    app.filter_state.include_cursor = 0;
    app.handle_key(key(KeyCode::Delete));
    assert_eq!(app.filter_state.include_pattern, "bc");
}

#[test]
fn test_filter_text_home_end() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.include_editing = true;
    app.filter_state.include_pattern = "hello".to_string();
    app.filter_state.include_cursor = 3;
    app.handle_key(key(KeyCode::Home));
    assert_eq!(app.filter_state.include_cursor, 0);
    app.handle_key(key(KeyCode::End));
    assert_eq!(app.filter_state.include_cursor, 5);
}

#[test]
fn test_filter_text_left_right() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.include_editing = true;
    app.filter_state.include_pattern = "abc".to_string();
    app.filter_state.include_cursor = 2;
    app.handle_key(key(KeyCode::Left));
    assert_eq!(app.filter_state.include_cursor, 1);
    app.handle_key(key(KeyCode::Right));
    assert_eq!(app.filter_state.include_cursor, 2);
}

#[test]
fn test_filter_num_echoes_editing() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.focus = FilterFocus::NumEchoes;
    app.handle_key(key(KeyCode::Enter));
    assert!(app.filter_state.num_echoes_editing);
    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(app.filter_state.num_echoes, "2");
    app.handle_key(key(KeyCode::Backspace));
    assert_eq!(app.filter_state.num_echoes, "");
    app.handle_key(key(KeyCode::Char('4')));
    app.handle_key(key(KeyCode::Home));
    assert_eq!(app.filter_state.num_echoes_cursor, 0);
    app.handle_key(key(KeyCode::End));
    assert_eq!(app.filter_state.num_echoes_cursor, 1);
    app.handle_key(key(KeyCode::Left));
    assert_eq!(app.filter_state.num_echoes_cursor, 0);
    app.handle_key(key(KeyCode::Right));
    assert_eq!(app.filter_state.num_echoes_cursor, 1);
    // Delete at cursor
    app.handle_key(key(KeyCode::Home));
    app.handle_key(key(KeyCode::Delete));
    assert_eq!(app.filter_state.num_echoes, "");
    // Enter exits editing
    app.handle_key(key(KeyCode::Enter));
    assert!(!app.filter_state.num_echoes_editing);
}

#[test]
fn test_filter_select_all_via_key() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_single_echo_bids(dir.path());
    let mut app = App::new();
    app.filter_state.maybe_rescan(dir.path().to_str().unwrap());
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.focus = FilterFocus::TreeNode(0);
    // Select none
    app.handle_key(key(KeyCode::Char('n')));
    assert!(app.filter_state.manual_override);
    let tree = app.filter_state.tree.as_ref().unwrap();
    assert_eq!(tree.selected_runs(), 0);
    // Select all
    app.handle_key(key(KeyCode::Char('a')));
    let tree = app.filter_state.tree.as_ref().unwrap();
    assert_eq!(tree.selected_runs(), tree.total_runs());
}

#[test]
fn test_filter_space_toggles_node() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_single_echo_bids(dir.path());
    let mut app = App::new();
    app.filter_state.maybe_rescan(dir.path().to_str().unwrap());
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    // Navigate to a run leaf
    app.filter_state.focus = FilterFocus::Exclude;
    app.filter_state.focus_next(); // TreeNode(0) subject
    app.filter_state.focus_next(); // TreeNode(1) run
    let tree = app.filter_state.tree.as_ref().unwrap();
    let was_selected = tree.subjects[0].runs[0].selected;
    app.handle_key(key(KeyCode::Char(' ')));
    let tree = app.filter_state.tree.as_ref().unwrap();
    assert_ne!(tree.subjects[0].runs[0].selected, was_selected);
    assert!(app.filter_state.manual_override);
}

#[test]
fn test_filter_left_right_collapse() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_single_echo_bids(dir.path());
    let mut app = App::new();
    app.filter_state.maybe_rescan(dir.path().to_str().unwrap());
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.focus = FilterFocus::TreeNode(0); // subject
    let rows_before = app.filter_state.visible_rows().len();
    app.handle_key(key(KeyCode::Left));
    let rows_after = app.filter_state.visible_rows().len();
    assert!(rows_after < rows_before);
    // Expand with Right
    app.handle_key(key(KeyCode::Right));
    assert_eq!(app.filter_state.visible_rows().len(), rows_before);
}

#[test]
fn test_filter_up_at_include_goes_to_io() {
    let dir = tempfile::tempdir().unwrap();
    qsmxt_io::testutils::create_single_echo_bids(dir.path());
    let mut app = App::new();
    app.filter_state.maybe_rescan(dir.path().to_str().unwrap());
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.focus = FilterFocus::Include;
    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.active_field, App::INPUT_IO_FIELDS - 1);
}

#[test]
fn test_filter_tab_switch() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.focus = FilterFocus::Exclude;
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.active_tab, 1);
}

#[test]
fn test_filter_f5() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.filter_state.tree = Some(qsmxt_io::bids::discovery::BidsTree { subjects: vec![] });
    app.filter_state.focus = FilterFocus::Include;
    app.form.bids_dir = "/tmp/bids".to_string();
    app.handle_key(key(KeyCode::F(5)));
    assert!(app.should_run);
}

// ========== NIfTI handler tests (delete, reorder) ==========

// ========== DICOM tab handler tests ==========

#[test]
fn test_dicom_tab_navigate_up_to_io() {
    let mut app = App::new();
    app.input_mode = InputMode::DicomToBids;
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.dicom_state.focus = DicomFocus::Series(0);
    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.active_field, App::INPUT_IO_FIELDS - 1);
}

#[test]
fn test_dicom_tab_switch() {
    let mut app = App::new();
    app.input_mode = InputMode::DicomToBids;
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.active_tab, 1);
}

#[test]
fn test_dicom_tab_quit() {
    let mut app = App::new();
    app.input_mode = InputMode::DicomToBids;
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    app.handle_key(key(KeyCode::Char('q')));
    assert!(app.should_quit);
}

#[test]
fn test_dicom_focus_next_prev_no_session() {
    let mut ds = DicomConvertState::default();
    // No session, so focus_next from Series(0) goes to the keep-UIDs toggle, then the button
    ds.focus_next();
    assert_eq!(ds.focus, DicomFocus::KeepUids);
    ds.focus_next();
    assert_eq!(ds.focus, DicomFocus::ConvertButton);
    // Back up to the toggle; with no session there is no series above it
    ds.focus_prev();
    assert_eq!(ds.focus, DicomFocus::KeepUids);
    ds.focus_prev();
    assert_eq!(ds.focus, DicomFocus::KeepUids);
}

#[test]
fn test_dicom_navigate_down() {
    let mut app = App::new();
    app.input_mode = InputMode::DicomToBids;
    app.active_tab = TAB_INPUT;
    app.active_field = App::INPUT_IO_FIELDS;
    // No session, so ↓ goes to the keep-UIDs toggle, which Space flips, then the button
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.dicom_state.focus, DicomFocus::KeepUids);
    assert!(!app.dicom_state.keep_uids, "off by default: a fully de-identified dataset");
    app.handle_key(key(KeyCode::Char(' ')));
    assert!(app.dicom_state.keep_uids);
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.dicom_state.focus, DicomFocus::ConvertButton);
}

// ========== IO select (input mode picker) ==========

/// The input mode is chosen from its picker (Enter); ←/→ neither cycle it nor open it.
#[test]
fn test_left_right_leave_the_io_mode_alone() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = 0;
    assert_eq!(app.input_mode, InputMode::Bids);
    app.handle_key(key(KeyCode::Right));
    app.handle_key(key(KeyCode::Left));
    assert_eq!(app.input_mode, InputMode::Bids, "not cycled");
    assert!(app.algo_modal.is_none());
}

#[test]
fn test_enter_on_io_mode_opens_modal() {
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.active_field = 0;
    assert_eq!(app.input_mode, InputMode::Bids);
    // Enter opens the input-mode modal; picking NIfTI applies it.
    app.handle_key(key(KeyCode::Enter));
    assert!(app.algo_modal.is_some());
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.input_mode, InputMode::NIfTI);
    // Esc closes it with nothing changed.
    app.handle_key(key(KeyCode::Enter));
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Esc));
    assert!(app.algo_modal.is_none());
    assert_eq!(app.input_mode, InputMode::NIfTI);
}

// ========== NIfTI: focusable_items with files ==========

// ========== get_include_exclude tests ==========

#[test]
fn test_filter_get_include_exclude_pattern_mode() {
    let fs = FilterTreeState {
        include_pattern: "sub-1*".to_string(),
        exclude_pattern: "sub-2*".to_string(),
        ..Default::default()
    };
    let (inc, exc) = fs.get_include_exclude();
    assert_eq!(inc, Some(vec!["sub-1*".to_string()]));
    assert_eq!(exc, Some(vec!["sub-2*".to_string()]));
}

#[test]
fn test_filter_get_include_exclude_star_only() {
    let fs = FilterTreeState::default(); // include_pattern = "*"
    let (inc, exc) = fs.get_include_exclude();
    assert!(inc.is_none());
    assert!(exc.is_none());
}

// ─── NIfTI → BIDS ───

/// A NIfTI app on a folder of one scan: two echoes of magnitude and phase, no sidecars.
fn nifti_app(dir: &std::path::Path) -> App {
    use qsmxt_io::testutils::{write_magnitude, write_phase};
    for e in 1..=2 {
        write_magnitude(&dir.join(format!("gre_mag_e{e}.nii")));
        write_phase(&dir.join(format!("gre_phase_e{e}.nii")));
    }
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.input_mode = InputMode::NIfTI;
    app.nifti_state.input_dir = dir.to_string_lossy().into_owned();
    app.nifti_state.scan_input_directory();
    app.active_field = App::INPUT_IO_FIELDS;
    app
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

#[test]
fn a_single_subject_folder_keeps_its_dataset_names() {
    let src = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let mut app = nifti_app(src.path());
    app.nifti_state.output_dir = out.path().to_string_lossy().into_owned();
    assert_eq!(app.nifti_state.files().len(), 4);
    assert!(app.nifti_state.issues.iter().any(|i| i.what == "echo_time"));
    // B0 from the images' orientation unless given.
    assert!(app.nifti_state.b0_from_orientation);
    // One row of echo times for the one scan, then the field strength.
    app.nifti_state.focus = NiftiFocus::EchoTimes(0);
    app.handle_key(key(KeyCode::Enter));
    type_text(&mut app, "4, 8");
    app.handle_key(key(KeyCode::Enter));
    app.nifti_state.focus = NiftiFocus::FieldStrength;
    app.handle_key(key(KeyCode::Char('p')));
    assert_eq!(app.nifti_state.field_strength, "3");
    assert!(app.nifti_state.issues.is_empty(), "{:?}", app.nifti_state.issues);
    app.nifti_state.focus = NiftiFocus::ConvertButton;
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.input_mode, InputMode::Bids, "{:?}", app.error_message);
    for part in ["mag", "phase"] {
        for e in 1..=2 {
            let name = format!("sub-01/anat/sub-01_acq-nifti_echo-{e}_part-{part}_MEGRE");
            assert!(out.path().join(format!("{name}.nii")).is_file(), "{name}");
            let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(out.path().join(format!("{name}.json"))).unwrap()).unwrap();
            assert_eq!(json["MagneticFieldStrength"], 3.0);
            assert!(json.get("B0_dir").is_none());
        }
    }
}

#[test]
fn a_cell_is_edited_and_an_image_left_out() {
    let src = tempfile::tempdir().unwrap();
    let mut app = nifti_app(src.path());
    app.nifti_state.focus = NiftiFocus::File(0);
    // Subject column: a new label.
    app.handle_key(key(KeyCode::Right));
    assert_eq!(app.nifti_state.col, NiftiCol::Sub);
    app.handle_key(key(KeyCode::Enter));
    assert!(app.is_typing());
    for _ in 0..2 {
        app.handle_key(key(KeyCode::Backspace));
    }
    type_text(&mut app, "x1");
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.nifti_state.files()[0].sub, "x1");
    assert_eq!(app.nifti_state.files()[0].sources["sub"].from, "user");
    // A label that BIDS cannot hold is refused.
    app.handle_key(key(KeyCode::Enter));
    type_text(&mut app, "-");
    app.handle_key(key(KeyCode::Enter));
    assert!(app.error_message.take().is_some());
    assert_eq!(app.nifti_state.files()[0].sub, "x1");
    // Left out.
    app.handle_key(key(KeyCode::Char('d')));
    assert_eq!(app.nifti_state.files()[0].role, qsmxt_io::nifti::mapping::Role::Other);
    // Role column: Enter steps through the roles.
    app.handle_key(key(KeyCode::Left));
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.nifti_state.files()[0].role, qsmxt_io::nifti::mapping::Role::Magnitude);
    // B0 given: its row appears.
    app.nifti_state.focus = NiftiFocus::B0Mode;
    app.handle_key(key(KeyCode::Enter));
    assert!(app.nifti_state.focusable_items().contains(&NiftiFocus::B0Direction));
    assert_eq!(app.nifti_state.mapping.as_ref().unwrap().b0_dir, Some([0.0, 0.0, 1.0]));
}

#[test]
fn twenty_subjects_are_edited_together() {
    use qsmxt_io::testutils::{write_magnitude, write_phase};
    let src = tempfile::tempdir().unwrap();
    for s in 1..=20 {
        let dir = src.path().join(format!("subj{s:02}"));
        std::fs::create_dir_all(&dir).unwrap();
        let (protocol, tes) = if s > 17 { ("gre_fast", [0.004, 0.008]) } else { ("gre", [0.005, 0.011]) };
        for (e, te) in tes.iter().enumerate() {
            write_magnitude(&dir.join(format!("mag_e{}.nii", e + 1)));
            write_phase(&dir.join(format!("phase_e{}.nii", e + 1)));
            std::fs::write(dir.join(format!("mag_e{}.json", e + 1)), format!(r#"{{"EchoTime": {te}, "ProtocolName": "{protocol}", "ImageType": ["M"]}}"#)).unwrap();
        }
    }
    let out = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.active_tab = TAB_INPUT;
    app.input_mode = InputMode::NIfTI;
    app.nifti_state.input_dir = src.path().to_string_lossy().into_owned();
    app.nifti_state.output_dir = out.path().to_string_lossy().into_owned();
    app.nifti_state.scan_input_directory();
    app.active_field = App::INPUT_IO_FIELDS;
    let ns = &app.nifti_state;
    assert_eq!(ns.subjects().len(), 20);
    // Collapsed: one row per subject, and two echo-time groups (17 and 3 subjects).
    assert_eq!(ns.rows().len(), 20);
    assert_eq!(ns.echo_groups.iter().map(|g| g.subjects).collect::<Vec<_>>(), [17, 3]);
    assert_eq!(ns.echo_rows(), 3);
    // Renumbered in one step, from the table.
    app.nifti_state.focus = NiftiFocus::Subject(0);
    app.handle_key(key(KeyCode::Char('n')));
    assert_eq!(app.nifti_state.subjects().first().map(String::as_str), Some("01"));
    assert_eq!(app.nifti_state.subjects().last().map(String::as_str), Some("20"));
    // A subject opened, its images marked, and their session set at once.
    app.handle_key(key(KeyCode::Enter));
    app.nifti_state.focus = NiftiFocus::File(app.nifti_state.images_of(0)[0]);
    app.handle_key(key(KeyCode::Char('m')));
    assert_eq!(app.nifti_state.marked.len(), 4);
    app.nifti_state.col = NiftiCol::Ses;
    app.handle_key(key(KeyCode::Enter));
    type_text(&mut app, "a");
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.nifti_state.files().iter().filter(|f| f.ses.as_deref() == Some("a")).count(), 4);
    // Field strength once for all; the phase images take their magnitudes' echo times.
    app.nifti_state.focus = NiftiFocus::FieldStrength;
    app.handle_key(key(KeyCode::Char('p')));
    assert!(app.nifti_state.issues.is_empty(), "{:?}", app.nifti_state.issues);
    app.nifti_state.focus = NiftiFocus::ConvertButton;
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.input_mode, InputMode::Bids, "{:?}", app.error_message);
    let subjects = std::fs::read_dir(out.path()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("sub-")).count();
    assert_eq!(subjects, 20);
    assert!(out.path().join("sub-01/ses-a/anat/sub-01_ses-a_acq-nifti_echo-1_part-phase_MEGRE.nii").is_file());
}
