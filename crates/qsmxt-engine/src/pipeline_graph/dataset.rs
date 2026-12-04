//! A dataset's graph: its runs' graphs merged, each box saying what the runs did in it.

use super::*;

/// A dataset's graph as its runs took it: the graphs after its runs ([`pipeline_graph_after`]),
/// merged ([`PipelineGraph::merged`]), each box carrying what the runs did in it
/// ([`Node::dataset`]), from their merged record ([`crate::record::merge`]). `None` for no runs.
///
/// Where the runs set a step up differently, its box lists each way with how many runs took it
/// ([`NodeDataset::alternatives`]) in place of its settings, and leaves out the decisions about
/// where its input came from, which those lines already say.
pub fn pipeline_graph_dataset(after: &[PipelineGraph], record: &DatasetRecord) -> Option<PipelineGraph> {
    let bare: Vec<PipelineGraph> = after.iter().map(PipelineGraph::without_runs).collect();
    let mut graph = PipelineGraph::merged(&bare)?;
    for node in &mut graph.nodes {
        // Each way the runs set the step up, in the order first seen.
        let mut ways: Vec<(Vec<String>, usize)> = Vec::new();
        for g in &bare {
            let Some(n) = g.node(&node.id) else { continue };
            match ways.iter_mut().find(|(s, _)| *s == n.settings) {
                Some((_, k)) => *k += 1,
                None => ways.push((n.settings.clone(), 1)),
            }
        }
        let alternatives: Vec<Alternative> = if ways.len() > 1 {
            ways.into_iter().map(|(settings, runs)| Alternative { runs, text: setup_text(&settings, node) }).collect()
        } else {
            Vec::new()
        };
        if !alternatives.is_empty() {
            node.settings.clear();
        }
        node.dataset = record.step(&node.id).map(|s| NodeDataset {
            of: record.runs, runs: s.runs, computed: s.computed, cached: s.cached, skipped: s.skipped,
            decisions: s.decisions.iter()
                .filter(|d| alternatives.is_empty() || !matches!(d.topic,
                    Topic::MaskSource | Topic::SegmentationSource | Topic::R2Source | Topic::R2primeSource | Topic::QsmSource))
                .cloned().collect(),
            alternatives,
        });
    }
    Some(graph)
}

/// A step's settings on one line: "phase quality: Otsu threshold, erosion" as "phase quality
/// (Otsu threshold, erosion)", several joined by "; ". With none, its algorithm, else "computed".
fn setup_text(settings: &[String], node: &Node) -> String {
    if settings.is_empty() {
        return node.algorithm_label.clone().unwrap_or_else(|| "computed".into());
    }
    settings.iter().map(|s| match s.split_once(": ") {
        Some((what, how)) => format!("{what} ({how})"),
        None => s.clone(),
    }).collect::<Vec<_>>().join("; ")
}
