//! `compose.offers`: the building-block pipelines ([`qsmxt_engine::compose::Block`]) a front end
//! can run on a dataset's existing results sets, each with its needs, the sets that can give them,
//! and why it cannot run when it cannot, in the words of the run's own checks. One call, so the
//! page's menus and the CLI's choices cannot disagree.

use std::path::Path;

use qsmxt_engine::compose::Block;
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
    let choices = runs.first().map(|run| crate::sources::choices(base, run, &config, selected)).unwrap_or_default();
    for ch in &choices {
        if ch.required && ch.candidates.is_empty() && reason.is_none() {
            reason = Some(format!("{} needs {}, and no results set here has one yet", block.label(), ch.need.label()));
        }
        if !ch.chosen.is_empty() {
            config.sources.insert(ch.need.id().into(), ch.chosen.clone());
        }
    }
    // On selected sets, a block that must take something from a set is offered only where a
    // selected set gives one.
    let gives_any = choices.iter().any(|ch| ch.candidates.iter().any(|c| selected.contains(&c.slug)));
    if reason.is_none() && !selected.is_empty() && !gives_any {
        if let Some(ch) = choices.iter().find(|ch| ch.required) {
            reason = Some(format!("{} needs {}, which the selected results don't have", block.label(), ch.need.label()));
        }
    }
    let needs = need_choices(choices);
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
            // Each method reads its own maps: its needs from a configuration with only the χ chosen.
            let mut m = PipelineConfig::default();
            block.apply(&mut m);
            qsmxt_engine::schema::set(&mut m, "separation.algorithm", o.value.clone()).ok()?;
            if let Some(chi) = config.sources.get(qsmxt_engine::compose::Need::Chi.id()) {
                m.sources.insert(qsmxt_engine::compose::Need::Chi.id().into(), chi.clone());
            }
            let needs = first.map(|run| need_choices(crate::sources::choices(base, run, &m, selected))).unwrap_or_default();
            for n in &needs {
                m.sources.insert(n.need.clone(), n.chosen.clone());
            }
            let why = first.and_then(|run| problem(run, &m, block));
            Some(MethodChoice { id, label: o.name.clone(), available: why.is_none(), reason: why, needs })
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

/// [`crate::sources::choices`] as the protocol says them.
fn need_choices(choices: Vec<crate::sources::Choice>) -> Vec<NeedChoice> {
    choices.into_iter().map(|ch| NeedChoice {
        need: ch.need.id().into(), label: ch.need.short().into(), required: ch.required, computable: ch.computable,
        many: ch.need.many(), candidates: ch.candidates.into_iter().map(|c| SourceCandidate { same_chain: c.chain.is_some(), slug: c.slug, name: c.name }).collect(),
        chosen: ch.chosen,
    }).collect()
}
