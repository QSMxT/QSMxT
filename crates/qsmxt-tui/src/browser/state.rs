//! What the TUI tells its page it is and has chosen (`tui_state`, `tui_pipelines`), and the
//! messages it takes ([`CAPABILITIES`], by task).

use serde_json::{json, Value};

use super::mode_name;
use crate::app::{App, TAB_NAMES};

/// The page's messages this TUI takes, said in `tui_state`.
pub(crate) const CAPABILITIES: [&str; 21] = [
    "set", "input_mode", "load_config", "save_config", "flags", "set_mask", "tab", "section", "run", "theme", "viewer", "mask_stats",
    "mask_error", "page_runs", "previews", "convert", "load_pipeline", "new_pipeline", "save_draft", "discard_draft", "include",
];

/// The messages a task's TUI takes: `qsmxt tui` every one; a Design task none that need the
/// Input, Variants or Execution tabs or a draft; a Convert task only its look, its tabs, its
/// previews and `run` (each task's `run` is its F5: Run, Save and exit, Convert and exit).
pub(crate) fn capabilities(task: &crate::task::Task) -> Vec<&'static str> {
    const NOT_DESIGN: [&str; 7] = ["input_mode", "convert", "include", "page_runs", "new_pipeline", "save_draft", "discard_draft"];
    const CONVERT: [&str; 4] = ["theme", "tab", "run", "previews"];
    CAPABILITIES.iter().copied().filter(|c| match task.finish {
        crate::task::Finish::Run => true,
        crate::task::Finish::SavePipeline => !NOT_DESIGN.contains(c),
        crate::task::Finish::Convert => CONVERT.contains(c),
    }).collect()
}

/// The saved pipelines, as `tui_pipelines` gives them: the library's, then the BIDS directory's.
pub(crate) fn pipelines(app: &App) -> Value {
    use qsmxt_io::library::{self, Place};
    let bids = Some(app.form.bids_dir.trim()).filter(|b| !b.is_empty()).map(std::path::PathBuf::from);
    let dir = library::library_dir().ok();
    let mut saved = dir.as_deref().map(|d| library::list(d, Place::Library)).unwrap_or_default();
    if let Some(b) = &bids {
        saved.extend(library::list(&library::dataset_dir(b), Place::Dataset));
    }
    let list: Vec<Value> = saved.iter().map(|s| json!({
        "slug": s.slug, "name": s.name(), "description": s.header.description, "modified": s.header.modified,
        "place": if s.place == Place::Dataset { "dataset" } else { "library" },
    })).collect();
    json!({ "event": "tui_pipelines", "library": dir, "pipelines": list })
}

/// The pipeline the form has open, for `tui_state`: `builtin:<id>`, `draft`, `saved:<slug>`
/// (`place` saying whose), or null.
fn open_pipeline(app: &App) -> Value {
    use crate::custom_pipelines::Opened;
    let lib = &app.pipelines.library;
    match &lib.open {
        Some(Opened::BuiltIn(id)) => json!({ "kind": "builtin", "id": id }),
        Some(Opened::Draft) => json!({ "kind": "draft" }),
        Some(Opened::Saved(path)) => match lib.saved.iter().find(|s| s.path == *path) {
            Some(s) => json!({ "kind": "saved", "slug": s.slug, "name": s.name(),
                "place": if s.place == qsmxt_io::library::Place::Dataset { "dataset" } else { "library" } }),
            None => Value::Null,
        },
        None => Value::Null,
    }
}

/// What the page is told the TUI has chosen (`tui_state`).
pub(crate) fn state(app: &App) -> Value {
    let draft = app.pipelines.library.draft.as_ref().map(|d| json!({
        "from": d.from,
        "from_name": qsmxt_engine::pipelines::pipeline(d.from).map_or(d.from, |p| p.name),
    }));
    json!({
        "pipeline_open": open_pipeline(app),
        "draft": draft,
        "event": "tui_state",
        "capabilities": capabilities(&app.task),
        "task": app.task.id,
        "tabs": app.task.tabs.iter().map(|&t| TAB_NAMES[t].to_lowercase()).collect::<Vec<_>>(),
        "tab": TAB_NAMES[app.active_tab].to_lowercase(),
        "input_mode": mode_name(app.input_mode),
        "bids_dir": app.form.bids_dir,
        "output_dir": app.form.output_dir,
        "config_file": app.form.config_file,
    })
}

