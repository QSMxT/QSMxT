//! The TUI's page link against the page protocol's types (`qsmxt-protocol`): every key a
//! `PageMessage` can carry is one the TUI takes, and every event the TUI sends is a `TuiEvent`.

use qsmxt_protocol::tui::*;

use crate::app::App;
use crate::browser::{parse, pipelines, state, CAPABILITIES};
use serde_json::json;

/// A message with every key set to a usable value.
fn every_key() -> PageMessage {
    PageMessage {
        theme: Some(Theme {
            background: "#000000".into(), surface: "#111111".into(), border: "#222222".into(), text: "#ffffff".into(), muted: "#888888".into(),
            accent: "#9d6bff".into(), success: "#4cc38a".into(), warning: "#f5c46b".into(), danger: "#ff8fa3".into(),
        }),
        page_runs: Some(true),
        viewer: Some(ViewerState::Set { live: Some(true), busy: Some(false), preview: None }),
        set: Some(SetFields { bids_dir: Some(Some("/data/x".into())), output_dir: Some(None), config_file: None }),
        input_mode: Some("bids".into()),
        load_config: Some("/data/c.toml".into()),
        save_config: Some("/data/d.toml".into()),
        load_pipeline: Some("sti-suite-star".into()),
        include: Some(Some(vec!["sub-1_MEGRE".into()])),
        flags: Some(vec!["--qsm-algorithm".into(), "rts".into()]),
        set_mask: Some(MaskRecipe::Full { sections: Some(vec!["phase-quality,threshold:otsu".into()]), combine: Some("or".into()), refine: Some(vec!["erode:1".into()]) }),
        tab: Some("input".into()),
        section: Some("masking".into()),
        run: Some(true),
        new_pipeline: Some(true),
        save_draft: Some("Mine".into()),
        discard_draft: Some(true),
        convert: Some(ConvertRequest { from: qsmxt_protocol::results::ConvertFrom::Nifti, inputs: vec!["/data/a.nii".into()], output: Some("/data/b".into()) }),
        mask_stats: Some(qsmxt_protocol::tui::MaskStats { voxels: 10, volume_ml: 1.0, pieces: Some(1), holes: Some(0), threshold: None, key: "k".into(), edited: None, run: None }),
        mask_error: Some("no".into()),
        previews: Some(true),
    }
}

#[test]
fn every_key_of_a_page_message_is_one_the_tui_takes() {
    let text = serde_json::to_string(&every_key()).unwrap();
    let m = parse(&text).unwrap();
    assert!(m.unknown.is_empty(), "{:?}", m.unknown);
    assert!(m.errors.is_empty(), "{:?}", m.errors);
    let keys: Vec<String> = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&text).unwrap().keys().cloned().collect();
    let mut taken: Vec<&str> = CAPABILITIES.to_vec();
    taken.sort();
    let mut keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, taken, "PageMessage's keys and the TUI's CAPABILITIES differ");
    // The other forms of a mask recipe and the viewer.
    for v in [r#"{"set_mask": "phase-quality"}"#, r#"{"set_mask": ["a", "b"]}"#, r#"{"viewer": false}"#] {
        let typed: PageMessage = serde_json::from_str(v).unwrap();
        assert!(parse(&serde_json::to_string(&typed).unwrap()).unwrap().errors.is_empty(), "{v}");
    }
}

#[test]
fn every_event_the_tui_sends_is_a_tui_event() {
    let app = App::new_for_trial();
    for event in [state(&app), pipelines(&app), crate::mask_viewer::event(&app, &Ok(qsmxt_engine::PipelineConfig::default())),
                  crate::mask_viewer::event(&app, &Err("no dataset".into()))] {
        let typed: TuiEvent = serde_json::from_value(event.clone()).unwrap_or_else(|e| panic!("{event}: {e}"));
        let back = serde_json::to_value(&typed).unwrap();
        assert_eq!(back["event"], event["event"]);
    }
    let preview = json!({ "event": "tui_preview", "magnitude": "/data/m.nii", "phase": null, "label": "echo 1" });
    assert!(serde_json::from_value::<TuiEvent>(preview).is_ok());
    assert!(serde_json::from_value::<TuiEvent>(json!({ "event": "tui_cursor", "cursor": "pointer" })).is_ok());
    assert!(serde_json::from_value::<TuiEvent>(json!({ "event": "tui_run_started", "bids_dir": "/data/x", "output_dir": "", "command": "qsmxt run /data/x",
        "args": ["run", "/data/x"], "in_page": true })).is_ok());
}
