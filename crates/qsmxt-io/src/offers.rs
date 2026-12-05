//! `compose.offers`: the building-block pipelines ([`qsmxt_engine::compose::Block`]) a front end
//! can run on a dataset's existing results sets, each with its needs, the sets that can give them,
//! and why it cannot run when it cannot, in the words of the run's own checks. One call, so the
//! page's menus and the CLI's choices cannot disagree.

use std::path::Path;

use qsmxt_engine::compose::{Block, Need};
use qsmxt_engine::requirements::Output;
use qsmxt_engine::PipelineConfig;
use qsmxt_protocol::compose::{MethodChoice, NeedChoice, Offer, SourceCandidate};

use crate::bids::discovery::QsmRun;

/// The output a block makes, for the run's checks.
fn output(block: Block) -> Output {
    match block {
        Block::Segmentation => Output::Segmentation,
        Block::R2star => Output::R2star,
        Block::Swi => Output::Swi,
        Block::Smwi => Output::Smwi,
        Block::ChiSeparation => Output::ChiSeparation,
        Block::Analysis => Output::Analysis,
    }
}

/// Why `config` cannot make `block`'s output on `run` (the first problem), if it cannot.
fn problem(run: &QsmRun, config: &PipelineConfig, block: Block) -> Option<String> {
    let facts = crate::pipeline::requirements::scan_facts(run, config);
    let c = config.normalised_for(&facts).0;
    qsmxt_engine::requirements::problem(&facts, &c, output(block)).map(|why| format!("{} {why}", block.label()))
}

/// Every block's offer on the dataset at `base`, for the sets `selected` (slugs; empty: the
/// dataset as a whole).
pub fn offers(base: &Path, selected: &[String]) -> Vec<Offer> {
    let runs = crate::bids::discovery::discover_runs(base, &Default::default()).unwrap_or_default();
    let names: std::collections::BTreeMap<String, String> =
        crate::variants::list(base).into_iter().map(|r| (r.slug, r.name)).collect();
    Block::ALL.iter().map(|&block| offer(base, &runs, selected, &names, block)).collect()
}

fn offer(base: &Path, runs: &[QsmRun], selected: &[String], names: &std::collections::BTreeMap<String, String>, block: Block) -> Offer {
    let mut config = PipelineConfig::default();
    block.apply(&mut config);
    let mut reason = None;
    let mut needs = Vec::new();
    let mut gives_any = false;
    for (need, required) in block.needs() {
        let candidates = crate::sources::candidates(base, need);
        let from_selection: Vec<String> = candidates.iter().filter(|c| selected.contains(&c.slug)).map(|c| c.slug.clone()).collect();
        gives_any |= !from_selection.is_empty();
        let chosen: Vec<String> = if !from_selection.is_empty() {
            if need.many() { from_selection } else { from_selection.into_iter().take(1).collect() }
        } else if candidates.len() == 1 && required {
            vec![candidates[0].slug.clone()]
        } else {
            Vec::new()
        };
        if required && candidates.is_empty() && reason.is_none() {
            reason = Some(format!("{} needs {}, and no results set here has one yet", block.label(), need.label()));
        }
        if !chosen.is_empty() {
            config.sources.insert(need.id().into(), chosen.clone());
        }
        needs.push(NeedChoice {
            need: need.id().into(), label: need.short().into(), required, many: need.many(),
            candidates: candidates.into_iter().map(|c| SourceCandidate { slug: c.slug, name: c.name }).collect(),
            chosen,
        });
    }
    // On selected sets, a block that needs sets is offered only where a selected set gives one.
    if reason.is_none() && !selected.is_empty() && block.needs().iter().any(|(_, r)| *r) && !gives_any {
        let need = block.needs().into_iter().find(|(_, r)| *r).map(|(n, _)| n).unwrap_or(Need::Chi);
        reason = Some(format!("{} needs {}, which the selected results don't have", block.label(), need.label()));
    }
    let first = runs.first();
    if reason.is_none() {
        reason = match first {
            None => Some("This dataset has no runs to process".into()),
            Some(run) => problem(run, &config, block),
        };
    }
    let (method_flag, methods) = if block == Block::ChiSeparation {
        let setting = qsmxt_engine::schema::setting("separation.algorithm");
        let methods = setting.map(|s| s.value_type.options().into_iter().filter_map(|o| {
            let id = o.value.as_str()?.to_string();
            let mut c = config.clone();
            qsmxt_engine::schema::set(&mut c, "separation.algorithm", o.value.clone()).ok()?;
            let why = first.and_then(|run| problem(run, &c, block));
            Some(MethodChoice { id, label: o.name.clone(), available: why.is_none(), reason: why })
        }).collect()).unwrap_or_default();
        (Some("--chisep".to_string()), methods)
    } else {
        (None, Vec::new())
    };
    // χ-separation is offered when one of its methods can run.
    if block == Block::ChiSeparation && methods.iter().any(|m| m.available)
        && reason.as_deref().is_some_and(|r| !r.contains("no results set") && !r.contains("selected results"))
    {
        reason = None;
    }
    let on: Vec<String> = selected.iter().map(|s| names.get(s).cloned().unwrap_or_else(|| s.clone())).collect();
    let suggested_name = if on.is_empty() { block.label().to_string() } else { format!("{} on {}", block.label(), on.join(", ")) };
    Offer {
        pipeline: block.id().into(), label: block.label().into(), available: reason.is_none(), reason, needs,
        method_flag, methods, suggested_name,
    }
}
