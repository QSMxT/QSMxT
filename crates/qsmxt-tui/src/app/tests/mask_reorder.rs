//! Moving and inserting mask steps and masks by keys (dragging is in `mouse`'s tests).

use super::*;

fn ctrl(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::CONTROL)
}

/// `i` on a step opens the step list; the step chosen goes in after the focused one, not at the
/// end, and gets focus.
#[test]
fn i_inserts_a_step_after_the_focused_one() {
    let mut app = App::new();
    goto_page(&mut app, Page::Masking);
    let before = app.mask().sections[0].refinements.clone();
    assert!(before.len() >= 2, "the default recipe has steps to insert between");
    app.focus_row(&PipelineRow::MaskOpEntry { section: 0, index: 0 });
    app.handle_key(key(KeyCode::Char('i')));
    assert!(matches!(app.algo_modal.as_ref().map(|m| &m.target), Some(AlgoModalTarget::MaskInsertStep { section: 0, at: 1 })));
    let kinds = MaskRecipe::available_op_types();
    let erode = kinds.iter().position(|k| *k == "erode").expect("erode is a step");
    app.algo_modal.as_mut().unwrap().cursor = erode;
    app.handle_key(key(KeyCode::Enter));
    let after = app.mask().sections[0].refinements.clone();
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!((&after[0], &after[2..]), (&before[0], &before[1..]), "inserted at 1, the rest unchanged");
    assert_eq!(app.focused_row(), Some(PipelineRow::MaskOpEntry { section: 0, index: 1 }));
    // `i` elsewhere does nothing.
    app.focus_row(&PipelineRow::MaskOpAddStep { section: 0 });
    app.handle_key(key(KeyCode::Char('i')));
    assert!(app.algo_modal.is_none());
}

/// Ctrl+↑/↓ move a step and focus follows it; on a mask's input they move the whole mask.
#[test]
fn ctrl_arrows_move_a_step_or_a_mask() {
    let mut app = App::new();
    goto_page(&mut app, Page::Masking);
    let before = app.mask().sections[0].refinements.clone();
    app.focus_row(&PipelineRow::MaskOpEntry { section: 0, index: 0 });
    app.handle_key(ctrl(KeyCode::Down));
    let after = app.mask().sections[0].refinements.clone();
    assert_eq!((&after[0], &after[1]), (&before[1], &before[0]));
    assert_eq!(app.focused_row(), Some(PipelineRow::MaskOpEntry { section: 0, index: 1 }));

    app.add_mask_section(false);
    let sections = app.mask().sections.clone();
    assert_eq!(sections.len(), 2);
    app.focus_row(&PipelineRow::MaskOpInput { section: 1 });
    app.handle_key(ctrl(KeyCode::Up));
    let moved = app.mask().sections.clone();
    assert_eq!((&moved[0], &moved[1]), (&sections[1], &sections[0]));
    assert_eq!(app.focused_row(), Some(PipelineRow::MaskOpInput { section: 0 }));
    assert_eq!(app.pipeline_state.mask_preset, *MASK_PRESET_CUSTOM, "a hand edit of the recipe");
}
