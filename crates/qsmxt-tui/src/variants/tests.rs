//! The Variants tab's wiring: `v` adds an axis, the listing, `Space`, `!` on a variant, saving,
//! and the command F5 runs.

use super::*;
use crate::app::{Choice, VRow, TAB_RECONSTRUCTION, TAB_VARIANTS};
use crossterm::event::{KeyCode, KeyEvent};

fn key(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::from(code));
}

/// A fresh form on a dataset folder, its sweeps saved in `dir`.
fn app_in(dir: &std::path::Path) -> App {
    let mut app = App::new_for_trial();
    app.form.bids_dir = dir.join("bids").display().to_string();
    app.variants.dir = Some(dir.join("sweeps"));
    app
}

/// Sweep the QSM inversion over RTS and TV, as `v` on its row and the ticks do.
fn sweep_inversion(app: &mut App) {
    assert!(app.goto_field("inversion.algorithm"));
    key(app, KeyCode::Char('v'));
    let m = app.axis_modal.as_mut().expect("v opens the values pop-up");
    for c in m.choices.iter_mut() {
        c.2 = matches!(c.1.as_str(), Some("rts" | "tv"));
    }
    key(app, KeyCode::Enter);
    assert!(app.axis_modal.is_none(), "{:?}", app.error_message);
}

fn focus(app: &mut App, row: VRow) {
    let listing = app.variant_listing();
    app.variants.focus = app.variant_rows(&listing).iter().position(|r| *r == row).expect("the row is listed");
}

#[test]
fn v_on_a_reconstruction_row_adds_an_axis_of_its_setting() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    sweep_inversion(&mut app);
    assert_eq!(app.active_tab, TAB_RECONSTRUCTION, "the form stays where it was");
    let axis = app.variants.axis("inversion.algorithm").expect("an axis of the row's setting");
    assert_eq!(axis.values, [Value::from("rts"), Value::from("tv")]);
    let listing = app.variant_listing();
    assert_eq!(listing.running().count(), 2, "{:?}", listing.variants.iter().map(|v| &v.slug).collect::<Vec<_>>());
    // The base is unchanged: only the variants differ.
    assert_eq!(crate::command::config_from_app(&app).unwrap(), PipelineConfig::default());
    let algos: Vec<Value> = listing.variants.iter().map(|v| schema::get(&v.config, "inversion.algorithm").unwrap()).collect();
    assert_eq!(algos, [Value::from("rts"), Value::from("tv")]);
}

#[test]
fn f5_runs_the_sweep_after_its_summary() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    sweep_inversion(&mut app);
    app.variants.name = "inv".into();
    let cmd = crate::command::build_command_string(&app);
    assert!(cmd.contains("--sweep qsm-algorithm=rts,tv --sweep-name inv"), "{cmd}");
    assert!(!cmd.contains("--variant "), "{cmd}");
    app.active_tab = TAB_VARIANTS;
    key(&mut app, KeyCode::F(5));
    let m = app.choice_modal.as_ref().expect("F5 shows the summary first");
    assert_eq!(m.choice, Choice::RunSweep);
    assert!(m.text.contains("Sweep 'inv': 2 variant(s)"), "{}", m.text);
    assert!(!app.should_run);
    key(&mut app, KeyCode::Enter);
    assert!(app.should_run, "{:?}", app.error_message);
    let o = crate::command::build_run_args(&app).unwrap();
    assert_eq!(o.sweep.sweep, ["qsm-algorithm=rts,tv"]);
    assert_eq!(o.sweep.sweep_name.as_deref(), Some("inv"));
    assert_eq!(o.variant, None);
}

#[test]
fn a_pipeline_also_run_or_a_variant_left_out_runs_from_the_saved_sweep_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    sweep_inversion(&mut app);
    app.variants.name = "inv".into();
    app.add_also_run("medi-toolbox".into());
    app.active_tab = TAB_VARIANTS;
    // Space on the first combination leaves it out.
    focus(&mut app, VRow::Variant(0));
    key(&mut app, KeyCode::Char(' '));
    let listing = app.variant_listing();
    assert_eq!(listing.variants[0].state, Listed::Excluded);
    assert_eq!(app.variants.exclude.len(), 1);
    let file = dir.path().join("sweeps/inv.toml");
    let cmd = crate::command::build_command_string(&app);
    assert!(cmd.contains(&format!("--sweep-file {}", file.display())), "{cmd}");
    key(&mut app, KeyCode::F(5));
    key(&mut app, KeyCode::Enter);
    assert!(app.should_run, "{:?}", app.error_message);
    let spec = SweepSpec::parse(&fs_err::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(spec.name, "inv");
    assert_eq!(spec.variants[0].pipeline.as_deref(), Some("medi-toolbox"));
    assert_eq!(spec.exclude, app.variants.exclude);
    assert_eq!(crate::command::build_run_args(&app).unwrap().sweep.sweep_file, Some(file));
}

#[test]
fn s_saves_the_sweep_as_a_sweep_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    sweep_inversion(&mut app);
    app.active_tab = TAB_VARIANTS;
    key(&mut app, KeyCode::Char('s'));
    let spec = SweepSpec::parse(&fs_err::read_to_string(dir.path().join("sweeps/sweep.toml")).unwrap()).unwrap();
    assert_eq!(spec.axes.len(), 1);
    assert_eq!(spec.axes[0].key, "inversion.algorithm");
}

#[test]
fn bang_on_a_variant_opens_the_advice_for_that_variants_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    let options = qsmxt_engine::schema::setting("inversion.algorithm").unwrap().value_type.options().iter().map(|o| o.value.clone()).collect();
    app.variants.set_axis("inversion.algorithm", options);
    app.active_tab = TAB_VARIANTS;
    let listing = app.variant_listing();
    let facts = app.rule_facts();
    let departs = |c: &PipelineConfig| qsmxt_engine::recommendations::reference_values(c, &facts).into_iter()
        .filter(|r| r.departs && !r.dismissed).map(|r| r.rule.to_string()).collect::<std::collections::BTreeSet<_>>();
    let base = departs(&crate::command::config_from_app(&app).unwrap());
    let (i, v) = listing.variants.iter().enumerate().find(|(_, v)| !departs(&v.config).is_empty() && departs(&v.config) != base)
        .expect("some inversion has advice of its own");
    focus(&mut app, VRow::Variant(i));
    key(&mut app, KeyCode::Char('!'));
    let modal = app.rec_modal.as_ref().expect("! opens the advice pop-up");
    assert_eq!(modal.variant.as_deref(), Some(v.slug.as_str()));
    let shown: std::collections::BTreeSet<String> = modal.offer.rows.iter().map(|r| r.finding.rule.to_string()).collect();
    assert_eq!(shown, departs(&v.config), "the variant's own findings, not the base's");
    // Keep mine changes nothing anywhere.
    key(&mut app, KeyCode::Char('k'));
    assert!(app.rec_modal.is_none() && app.variants.overrides.is_empty());
}

#[test]
fn a_variant_named_without_axes_runs_as_that_variant() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    app.variants.name = "mine".into();
    let cmd = crate::command::build_command_string(&app);
    assert!(cmd.contains("--variant mine") && !cmd.contains("--sweep"), "{cmd}");
}

#[test]
fn the_tab_state_serialises() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    sweep_inversion(&mut app);
    app.variants.also_run.push("medi-toolbox".into());
    let json = serde_json::to_string(&app.variants).unwrap();
    let back: VariantsState = serde_json::from_str(&json).unwrap();
    assert_eq!((back.axes, back.also_run), (app.variants.axes.clone(), app.variants.also_run.clone()));
}
