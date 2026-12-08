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
/// dataset as a whole, or a run's inputs alone) on the runs `runs` (keys; empty: every run). The
/// needs and checks are worked out on the first of `runs` (a tile's run), else the dataset's
/// first run. With no set selected and none that has a need for that run, every need the block
/// can make is computed in the new set.
pub fn offers(base: &Path, selected: &[String], runs: &[String]) -> Vec<Offer> {
    let all = crate::bids::discovery::discover_runs(base, &Default::default()).unwrap_or_default();
    let run = runs.iter().find_map(|r| all.iter().find(|x| x.key.to_string() == *r)).or(all.first());
    let names: std::collections::BTreeMap<String, String> =
        crate::variants::list(base).into_iter().map(|r| (r.slug, r.name)).collect();
    Block::ALL.iter().map(|&block| offer(base, run, selected, &names, block)).collect()
}

fn offer(base: &Path, first: Option<&QsmRun>, selected: &[String], names: &std::collections::BTreeMap<String, String>, block: Block) -> Offer {
    let mut config = PipelineConfig::default();
    block.apply(&mut config);
    let mut reason = None;
    let choices = first.map(|run| crate::sources::choices(base, run, &config, selected)).unwrap_or_default();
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
        many: ch.need.many(), computes: ch.computable.then(|| ch.need.computes().to_string()), candidates: ch.candidates.into_iter().map(|c| SourceCandidate { same_chain: c.chain.is_some(), slug: c.slug, name: c.name }).collect(),
        chosen: ch.chosen,
    }).collect()
}

#[cfg(test)]
mod tests {
    use qsmxt_engine::compose::COMPUTE;
    use qsmxt_protocol::compose::Offer;

    fn of<'a>(offers: &'a [Offer], id: &str) -> &'a Offer {
        offers.iter().find(|o| o.pipeline == id).unwrap()
    }

    /// On a run's inputs alone (no results set yet), every building block is offered, and every
    /// need is computed in the new set, with what that computes said.
    #[test]
    fn a_run_with_inputs_only_is_offered_every_block_computing_its_needs() {
        let tmp = tempfile::tempdir().unwrap();
        let bids = crate::testutils::create_multi_echo_bids(tmp.path());
        let offers = super::offers(&bids, &[], &["sub-1".into()]);
        let ids: Vec<&str> = offers.iter().map(|o| o.pipeline.as_str()).collect();
        assert_eq!(ids, ["segmentation", "r2star", "swi", "smwi", "chi-separation", "analysis"]);
        for o in &offers {
            assert!(o.available, "{}: {:?}", o.pipeline, o.reason);
            for n in o.needs.iter().chain(o.methods.iter().flat_map(|m| &m.needs)) {
                assert!(n.candidates.is_empty() && n.computable && !n.required, "{}: {n:?}", o.pipeline);
                assert_eq!(n.chosen, [COMPUTE], "{}: {}", o.pipeline, n.need);
                assert!(n.computes.is_some(), "{}: {}", o.pipeline, n.need);
            }
        }
        let needs = |id: &str| of(&offers, id).needs.iter().map(|n| n.need.clone()).collect::<Vec<_>>();
        assert_eq!(needs("smwi"), ["chi"]);
        assert_eq!(needs("analysis"), ["chi", "segmentation"]);
        assert_eq!(of(&offers, "smwi").needs[0].computes.as_deref(), Some("χ with the default QSM settings"));
        assert_eq!(of(&offers, "smwi").suggested_name, "SMWI");
    }

    /// A block the data cannot make is offered greyed, saying why: R2*/T2* on a single echo.
    #[test]
    fn a_block_the_inputs_cannot_make_says_why() {
        let tmp = tempfile::tempdir().unwrap();
        let bids = crate::testutils::create_single_echo_bids(tmp.path());
        let offers = super::offers(&bids, &[], &[]);
        let r2star = of(&offers, "r2star");
        assert!(!r2star.available);
        assert!(r2star.reason.as_deref().is_some_and(|r| r.starts_with("R2*/T2*") && r.contains("echo")), "{:?}", r2star.reason);
        assert!(of(&offers, "smwi").available, "{:?}", of(&offers, "smwi").reason);
    }
}
