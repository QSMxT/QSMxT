//! `qsmxt pipelines show --methods / --graph / --json`: a pipeline's methods text and pipeline
//! graph without a run, for a front end to show beside its settings.
//!
//! With no run named they are what the TUI's Methods tab shows with no run chosen: the methods
//! text from the configuration ([`qsmxt_engine::methods::generate_methods`]) and the graph of its
//! plan on a typical scan ([`qsmxt_engine::scan::typical_scan`],
//! [`qsmxt_engine::pipeline_graph::planned_graph`]), what only the data says drawn as conditional.
//! With `--bids` and `--run` they are what `qsmxt run` writes for that run before its steps run
//! ([`qsmxt_io::pipeline::runner::planned`]), on the grid its load step will decide
//! ([`qsmxt_io::dataset::planned_grid`]).

use std::path::Path;

use qsmxt_engine::pipeline_graph::PipelineGraph;
use qsmxt_engine::saved_pipeline::differences;
use qsmxt_engine::PipelineConfig;
use qsmxt_io::bids::discovery;
use qsmxt_io::error::QsmxtError;
use qsmxt_io::library::{self, Found, Place};
use serde_json::{json, Value};

use crate::cli::GraphFormat;

/// A pipeline's methods text and graph, planned on a typical scan or on a run.
pub(crate) struct Details {
    pub methods: String,
    pub graph: PipelineGraph,
    /// The run planned on, when one was named.
    pub run: Option<String>,
}

/// [`Details`] of `config`: on the run `run` of the dataset `bids` when one is named.
pub(crate) fn details(config: &PipelineConfig, bids: Option<&Path>, run: Option<&str>) -> qsmxt_io::Result<Details> {
    let (Some(bids), Some(key)) = (bids, run) else {
        let facts = qsmxt_engine::scan::typical_scan();
        let (_, graph) = qsmxt_engine::pipeline_graph::planned_graph(config, &facts);
        return Ok(Details { methods: qsmxt_engine::methods::generate_methods(config), graph, run: None });
    };
    let run = find_run(bids, key)?;
    let (completed, facts, plan) = qsmxt_io::pipeline::runner::planned(&run, config, false)?;
    let grid = qsmxt_io::dataset::planned_grid(&run, &completed, &facts)?;
    let graph = qsmxt_engine::pipeline_graph::pipeline_graph(&plan, &completed, &facts, Some(&grid));
    Ok(Details { methods: qsmxt_engine::methods::generate_methods(&completed), graph, run: Some(run.key.to_string()) })
}

/// The run `key` of the BIDS dataset `bids`.
fn find_run(bids: &Path, key: &str) -> qsmxt_io::Result<discovery::QsmRun> {
    let filter = discovery::DiscoveryFilter { include: Some(vec![key.to_string()]), exclude: None, num_echoes: None };
    discovery::discover_runs(bids, &filter)?.into_iter()
        .find(|r| r.key.to_string() == key)
        .ok_or_else(|| QsmxtError::Config(format!(
            "No run {key} in {}: `qsmxt run {} --dry` lists its runs", bids.display(), bids.display())))
}

/// The graph in `format`.
pub(crate) fn graph_text(graph: &PipelineGraph, format: GraphFormat) -> String {
    match format {
        GraphFormat::Svg => graph.to_svg(),
        GraphFormat::Mermaid => graph.to_mermaid(),
        GraphFormat::Json => serde_json::to_string_pretty(graph).unwrap_or_default() + "\n",
        GraphFormat::Text => graph.to_text(),
    }
}

/// Which kind of pipeline `found` is: `builtin` (QSMxT's defaults), `toolbox`, `saved` (the
/// library's, or a file) or `dataset`.
fn kind(found: &Found) -> &'static str {
    match found {
        Found::BuiltIn(id) => match qsmxt_engine::pipelines::pipeline(id) {
            Some(p) if p.is_toolbox() => "toolbox",
            _ => "builtin",
        },
        Found::Saved(s) if s.place == Place::Dataset => "dataset",
        Found::Saved(_) => "saved",
    }
}

/// `qsmxt pipelines show --json`: one object with the pipeline's name, kind and description, the
/// settings it changes from QSMxT's defaults, and its methods text and graph (as SVG and as data).
pub(crate) fn json_text(name: &str, bids: Option<&Path>, run: Option<&str>) -> qsmxt_io::Result<String> {
    let found = library::find(name, bids)?;
    let config = library::config_of(&found)?;
    let d = details(&config, bids, run)?;
    let (id, description, toolbox, source, note, path) = match &found {
        Found::BuiltIn(id) => {
            let p = qsmxt_engine::pipelines::pipeline(id);
            (id.to_string(), String::new(), p.as_ref().and_then(|p| p.toolbox), p.as_ref().and_then(|p| p.source),
             p.as_ref().and_then(|p| p.note), None)
        }
        Found::Saved(s) => (s.slug.clone(), s.header.description.clone(), None, None, None, Some(s.path.display().to_string())),
    };
    let settings: Vec<Value> = differences(&PipelineConfig::default(), &config).into_iter()
        .map(|x| json!({ "path": x.path, "label": x.label, "from": x.from, "to": x.to }))
        .collect();
    let value = json!({
        "name": super::name_of(&found),
        "id": id,
        "kind": kind(&found),
        "description": description,
        "toolbox": toolbox,
        "source": source,
        "note": note,
        "path": path,
        "settings_differing_from_defaults": settings,
        "planned_on": match &d.run { Some(k) => json!({ "run": k }), None => json!("typical scan") },
        "methods": d.methods,
        "graph_svg": d.graph.to_svg(),
        "graph": d.graph,
    });
    Ok(serde_json::to_string_pretty(&value).map_err(|e| QsmxtError::Config(e.to_string()))? + "\n")
}
