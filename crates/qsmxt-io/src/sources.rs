//! Results sets that build on other results sets ([`qsmxt_engine::compose`]): each source named in
//! a configuration's `sources`, resolved for one run through the shared step store to the items its
//! steps wrote, where they are, and the step that made each (what a reading step is keyed on).
//!
//! A source is read from the source set's state file for the run (which store folder each of its
//! steps used) and that folder's `key.json` (each item and its file): never by searching for
//! files by name, so the items are exactly the ones the source's steps made, on the working grid.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use qsmxt_engine::compose::{self, Need};
use qsmxt_engine::store::Item;
use qsmxt_engine::PipelineConfig;
use serde::{Deserialize, Serialize};

use crate::bids::discovery::QsmRun;
use crate::pipeline::graph::PipelineState;

/// What one source set gives one run.
#[derive(Debug, Clone, Default)]
pub struct Sourced {
    /// Each item, its file in the store (empty for one kept in a step's record, the segmentation's
    /// volumes) and the hash of the chained key of the step that made it.
    pub items: Vec<(Item, PathBuf, String)>,
    /// The source's load-step key: the run's grid and inputs, which a set building on it must share.
    pub load_key: Option<String>,
    /// What the steps kept in their records (SynthSeg's per-label volumes), by step.
    pub metadata: BTreeMap<String, serde_json::Value>,
    /// The store folders the items are in (kept by `qsmxt variants gc` while a dependent names them).
    pub folders: Vec<PathBuf>,
    /// Each step's key hash, by step name: what staleness compares.
    pub producers: BTreeMap<String, String>,
    /// The sets these came from, for messages.
    pub sets: Vec<String>,
}

impl Sourced {
    /// The items alone.
    pub fn item_list(&self) -> Vec<Item> {
        self.items.iter().map(|(i, ..)| *i).collect()
    }
}

/// The BIDS directory a run belongs to: its first echo's path without `sub-X[/ses-Y]/anat/<file>`.
pub fn bids_root(run: &QsmRun) -> Option<PathBuf> {
    let anat = run.echoes.first()?.phase_nifti.parent()?;
    let sub_or_ses = anat.parent()?;
    let root = if run.key.session.is_some() { sub_or_ses.parent()?.parent()? } else { sub_or_ses.parent()? };
    Some(root.to_path_buf())
}

/// A set's state file for `run`, read.
pub fn state_of(set_dir: &Path, run: &qsmxt_engine::bids::entities::AcquisitionKey) -> Option<PipelineState> {
    let path = crate::bids::derivatives::DerivativeOutputs::new(set_dir).state_path(run);
    serde_json::from_str(&fs_err::read_to_string(path).ok()?).ok()
}

/// A set's state file for the run whose key reads `run`.
fn state_by_key(set_dir: &Path, run: &str) -> Option<PipelineState> {
    crate::variants::state_files(set_dir).into_iter()
        .filter_map(|p| serde_json::from_str::<PipelineState>(&fs_err::read_to_string(p).ok()?).ok())
        .find(|s| s.run_key == run)
}

/// What `need` takes from set `slug` (under `base`) for run `run`, or why it cannot.
pub fn resolve_one(base: &Path, slug: &str, need: Need, run: &qsmxt_engine::bids::entities::AcquisitionKey) -> Result<Sourced, String> {
    let dir = crate::variants::container(base).join(slug);
    let Some(record) = crate::variants::read(&dir) else {
        return Err(format!("there is no results set '{slug}' in {} to take {} from", crate::variants::container(base).display(), need.label()));
    };
    let Some(state) = state_of(&dir, run) else {
        return Err(format!("results set '{}' has no results for {run}", record.name));
    };
    let mut out = Sourced { load_key: state.completed_steps.get("load").and_then(|r| r.params_hash.clone()), sets: vec![slug.to_string()], ..Default::default() };
    for stage in need.stages() {
        let name = stage.name();
        let Some(rec) = state.completed_steps.get(&name) else { continue };
        let (Some(folder), Some(key)) = (rec.store.as_ref(), rec.params_hash.as_ref()) else { continue };
        let Ok(text) = fs_err::read_to_string(folder.join("key.json")) else {
            return Err(format!("results set '{}': the stored outputs of its {name} step for {run} are gone \
                (removed with `qsmxt variants gc` or by hand); run it again", record.name));
        };
        let k: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let producer = qsmxt_engine::cache::key_hash(key);
        for entry in k["outputs"].as_array().into_iter().flatten() {
            let (Some(ik), Some(file)) = (entry.get(0).and_then(|v| v.as_str()), entry.get(1).and_then(|v| v.as_str())) else { continue };
            let Some(item) = Item::from_key(ik) else { continue };
            let path = folder.join(file);
            if path.exists() {
                out.items.push((item, path, producer.clone()));
            }
        }
        if let Some(meta) = Some(&k["metadata"]).filter(|m| m.is_object()) {
            if stage == qsmxt_engine::plan::Stage::Segmentation && meta.get("volumes").is_some() {
                out.items.push((Item::SegmentationVolumes, PathBuf::new(), producer.clone()));
            }
            out.metadata.insert(name.clone(), meta.clone());
        }
        out.folders.push(folder.clone());
        out.producers.insert(name, producer);
    }
    if out.items.is_empty() {
        return Err(format!("results set '{}' has no {} for {run}", record.name, need.label().trim_start_matches("a ").trim_start_matches("an ")));
    }
    Ok(out)
}

/// Everything `config`'s sources give `run` (the first χ set of several: an analysis over several
/// is run once per χ set, [`one_chi`]), the later needs' items taking the place of the earlier's
/// (a mask source over the mask a χ source brings).
pub fn resolve(run: &QsmRun, config: &PipelineConfig) -> Result<Sourced, String> {
    let mut all = Sourced::default();
    if config.sources.is_empty() {
        return Ok(all);
    }
    let Some(base) = bids_root(run) else { return Err(format!("{}: cannot tell which dataset it belongs to", run.key)) };
    for need in Need::ALL {
        let Some(slug) = compose::sources(config, need).first() else { continue };
        let one = resolve_one(&base, slug, need, &run.key)?;
        if let (Some(a), Some(b)) = (&all.load_key, &one.load_key) {
            if a != b {
                return Err(format!("results sets '{}' and '{slug}' were made on different grids or inputs for {} \
                    (their geometry settings or input files differ), so they cannot be combined", all.sets.join("', '"), run.key));
            }
        }
        all.load_key = all.load_key.or(one.load_key);
        all.items.retain(|(i, ..)| !one.items.iter().any(|(j, ..)| j == i));
        all.items.extend(one.items);
        all.metadata.extend(one.metadata);
        all.folders.extend(one.folders);
        all.producers.extend(one.producers);
        all.sets.extend(one.sets);
    }
    Ok(all)
}

/// The items `config`'s sources give `run` ([`qsmxt_engine::scan::ScanFacts::sourced`]); none when
/// they cannot be resolved, which [`check`] refuses before the run.
pub fn sourced_items(run: &QsmRun, config: &PipelineConfig) -> Vec<Item> {
    resolve(run, config).map(|s| s.item_list()).unwrap_or_default()
}

/// Why `config`'s sources cannot be had for `run`, every χ set of several checked.
pub fn check(run: &QsmRun, config: &PipelineConfig) -> Option<String> {
    for c in chi_passes(config) {
        if let Err(e) = resolve(run, &c) {
            return Some(e);
        }
    }
    None
}

/// `config` once per χ source when it takes several (an analysis over several χ sets), each taking
/// only that one; `config` itself otherwise.
pub fn chi_passes(config: &PipelineConfig) -> Vec<PipelineConfig> {
    let chis = compose::sources(config, Need::Chi);
    if chis.len() <= 1 {
        return vec![config.clone()];
    }
    chis.iter().map(|c| one_chi(config, c)).collect()
}

/// `config` taking only χ set `slug`.
pub fn one_chi(config: &PipelineConfig, slug: &str) -> PipelineConfig {
    let mut c = config.clone();
    c.sources.insert(Need::Chi.id().into(), vec![slug.to_string()]);
    c
}

/// The geometry settings a set building on others takes from its first source, so they share the
/// working grid the store's items are on (the load step's key decides it): each one that differs
/// is set and logged. Nothing for a set that builds on nothing, or whose source cannot be read.
pub fn adopt_geometry(base: &Path, config: &mut PipelineConfig) {
    let Some(slug) = Need::ALL.iter().find_map(|n| compose::sources(config, *n).first().cloned()) else { return };
    let dir = crate::variants::container(base).join(&slug);
    let Ok(src) = crate::pipeline::config::load_config(&dir.join("pipeline_config.toml")) else { return };
    const GEOMETRY: [&str; 4] = ["pipeline.axial_resampling", "pipeline.obliquity_threshold", "pipeline.ignore_slice_gap", "pipeline.tukey_window"];
    for path in GEOMETRY {
        let (Some(theirs), Some(mine)) = (qsmxt_engine::schema::get(&src, path), qsmxt_engine::schema::get(config, path)) else { continue };
        if theirs != mine && qsmxt_engine::schema::set(config, path, theirs.clone()).is_ok() {
            log::info!("{path}: {mine} → {theirs}, as results set '{slug}' was made with (a set takes its sources' grid)");
        }
    }
    if config.motion_correction != src.motion_correction || config.registration != src.registration {
        config.motion_correction = src.motion_correction.clone();
        config.registration = src.registration.clone();
        log::info!("Motion correction settings taken from results set '{slug}' (a set takes its sources' grid)");
    }
}

/// One source of a set, as its `variant.json` records it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceRecord {
    pub need: String,
    pub set: String,
    /// Each run's source steps and their key hashes, when this set was made.
    pub producers: BTreeMap<String, BTreeMap<String, String>>,
    /// The store folders, kept by `qsmxt variants gc` while this set names them.
    pub folders: Vec<PathBuf>,
}

/// Where a source stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    Current,
    /// The source set was re-run with other results since.
    Stale,
    /// The source set is gone.
    Orphaned,
}

/// A source, checked against its set as it is now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceStatus {
    pub need: String,
    pub set: String,
    /// The set's name, when it is there.
    pub name: Option<String>,
    pub state: SourceState,
    /// What changed, in a sentence.
    pub detail: Option<String>,
}

/// The records of `config`'s sources for `runs`, as a set made from them keeps them.
pub fn records(runs: &[QsmRun], config: &PipelineConfig) -> Vec<SourceRecord> {
    let mut out = Vec::new();
    for need in Need::ALL {
        for slug in compose::sources(config, need) {
            let mut r = SourceRecord { need: need.id().into(), set: slug.clone(), ..Default::default() };
            for run in runs {
                let Some(base) = bids_root(run) else { continue };
                if let Ok(s) = resolve_one(&base, slug, need, &run.key) {
                    r.producers.insert(run.key.to_string(), s.producers);
                    r.folders.extend(s.folders);
                }
            }
            out.push(r);
        }
    }
    out
}

/// Each recorded source of set `record`, checked: orphaned when its set is gone, stale when any
/// run's source steps now have other keys (the set was re-run with other results), else current.
pub fn status(base: &Path, record: &crate::variants::Record) -> Vec<SourceStatus> {
    record.sources.iter().map(|s| {
        let dir = crate::variants::container(base).join(&s.set);
        let Some(src) = crate::variants::read(&dir) else {
            return SourceStatus { need: s.need.clone(), set: s.set.clone(), name: None, state: SourceState::Orphaned,
                detail: Some(format!("results set '{}' was removed", s.set)) };
        };
        let need = Need::from_id(&s.need);
        let changed = s.producers.iter().any(|(run, steps)| {
            let Some(state) = state_by_key(&dir, run) else { return true };
            let now: BTreeMap<String, String> = need.map(|n| n.stages()).unwrap_or_default().iter().filter_map(|st| {
                let rec = state.completed_steps.get(&st.name())?;
                Some((st.name(), qsmxt_engine::cache::key_hash(rec.params_hash.as_ref()?)))
            }).collect();
            &now != steps
        });
        let (state, detail) = if changed {
            (SourceState::Stale, Some(format!("results set '{}' was re-run with other results after this set was made", src.name)))
        } else {
            (SourceState::Current, None)
        };
        SourceStatus { need: s.need.clone(), set: s.set.clone(), name: Some(src.name), state, detail }
    }).collect()
}

/// The worst of `statuses`: orphaned, stale or current.
pub fn overall(statuses: &[SourceStatus]) -> SourceState {
    if statuses.iter().any(|s| s.state == SourceState::Orphaned) {
        SourceState::Orphaned
    } else if statuses.iter().any(|s| s.state == SourceState::Stale) {
        SourceState::Stale
    } else {
        SourceState::Current
    }
}

/// The sets under `base` that build on `slug`.
pub fn dependents(base: &Path, slug: &str) -> Vec<crate::variants::Record> {
    crate::variants::list(base).into_iter().filter(|r| r.sources.iter().any(|s| s.set == slug)).collect()
}

/// The statistics table the last pass of an analysis wrote for run `key` (in the step store).
pub fn pass_table(output: &crate::bids::derivatives::DerivativeOutputs, key: &qsmxt_engine::bids::entities::AcquisitionKey) -> Option<String> {
    let state = state_of(&output.output_dir, key)?;
    fs_err::read_to_string(state.completed_steps.get("analysis")?.outputs.first()?).ok()
}

/// Several χ sets' tables for run `key`, stacked ([`stack_tables`]) as its published table.
pub fn publish_stacked(
    output: &crate::bids::derivatives::DerivativeOutputs, key: &qsmxt_engine::bids::entities::AcquisitionKey, tables: &[(String, String)],
) -> crate::Result<()> {
    let space = state_of(&output.output_dir, key).and_then(|s| s.space);
    let published = output.in_space(space.as_deref()).segmentation_stats_path(key);
    if let Some(stacked) = stack_tables(tables) {
        // The published table is a link into the step store: replaced, never written through.
        if published.exists() {
            fs_err::remove_file(&published)?;
        }
        fs_err::write(&published, stacked)?;
    }
    Ok(())
}

/// Several χ sets' per-run statistics tables stacked under one header, with a leading `source`
/// column (as `qsmxt compare` stacks variants' tables).
pub fn stack_tables(tables: &[(String, String)]) -> Option<String> {
    let mut header: Option<String> = None;
    let mut body = String::new();
    for (source, text) in tables {
        let mut lines = text.lines();
        let Some(h) = lines.next() else { continue };
        header.get_or_insert_with(|| h.to_string());
        for line in lines.filter(|l| !l.is_empty()) {
            body.push_str(&format!("{source}\t{line}\n"));
        }
    }
    Some(format!("source\t{}\n{body}", header?))
}

/// A results set that can give `need`: its slug and name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candidate {
    pub slug: String,
    pub name: String,
    /// How far it is from the chain the pipeline builds on ([`chain`]): 0 for the chain's own set,
    /// 1 for a set built directly on it or that it was built from, …; `None` for another chain.
    pub chain: Option<usize>,
}

/// The sets under `base` whose own steps made `need` for `run` (found through the step store, so a
/// set that took it from another is not one), in slug order.
pub fn candidates(base: &Path, need: Need, run: &QsmRun) -> Vec<Candidate> {
    crate::variants::list(base).into_iter()
        .filter(|r| resolve_one(base, &r.slug, need, &run.key).is_ok())
        .map(|r| Candidate { slug: r.slug, name: r.name, chain: None }).collect()
}

/// The sets of `records` related to `anchors` by building on each other, each with its distance:
/// the anchors (0), the sets they were built from and the sets built on them (1), and so on up
/// and down. Siblings (another set built on the same source) are not related.
pub fn chain(records: &[crate::variants::Record], anchors: &[String]) -> std::collections::BTreeMap<String, usize> {
    let mut dist: std::collections::BTreeMap<String, usize> = anchors.iter().map(|a| (a.clone(), 0)).collect();
    let sources_of = |slug: &str| -> Vec<String> {
        records.iter().find(|r| r.slug == slug).map(|r| r.sources.iter().map(|s| s.set.clone()).collect()).unwrap_or_default()
    };
    let dependents_of = |slug: &str| -> Vec<String> {
        records.iter().filter(|r| r.sources.iter().any(|s| s.set == slug)).map(|r| r.slug.clone()).collect()
    };
    // Up (ancestors) and down (descendants) separately, so siblings stay out.
    for walk in [&sources_of as &dyn Fn(&str) -> Vec<String>, &dependents_of] {
        let mut frontier: Vec<(String, usize)> = anchors.iter().map(|a| (a.clone(), 0)).collect();
        while let Some((slug, d)) = frontier.pop() {
            for next in walk(&slug) {
                if dist.get(&next).is_none_or(|&old| old > d + 1) {
                    dist.insert(next.clone(), d + 1);
                    frontier.push((next, d + 1));
                }
            }
        }
    }
    dist
}

/// How one need of a pipeline is to be had ([`choices`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub need: Need,
    /// It must come from a set: the pipeline cannot make it.
    pub required: bool,
    /// The pipeline can make it itself ("compute in this set").
    pub computable: bool,
    pub candidates: Vec<Candidate>,
    /// The sets chosen, or [`compose::COMPUTE`]; empty when a required need has no single set.
    pub chosen: Vec<String>,
    /// Chosen by the configuration (`--from`), not by the default rule.
    pub given: bool,
    /// Why the default rule chose what it did, for the log.
    pub why: String,
}

/// Every need of `config` on `run`, each with its options and what is chosen, in [`Need::ALL`]'s
/// order. A need is what the plan's steps read that another set's steps can make (plus what the
/// configuration must read and cannot make: [`compose::needs`]), unless an earlier choice already
/// brings it: a χ source brings its local field and mask, and computing χ in the set computes
/// them with it. One rule for every need (the page's sheet, `compose.offers` and `qsmxt run`'s
/// defaults all come from here), when the configuration does not say:
/// 1. the sets in `prefer` (what the user right-clicked) that have it;
/// 2. else a set of the same chain as the χ chosen (or `prefer`): the χ set, the sets it was built
///    from and the sets built on it ([`chain`]), the closest when several;
/// 3. else, for a primary input of the block (what it must read: its χ, an analysis's
///    segmentation), the only set that has it; with several, nothing: the user chooses;
/// 4. else computed in this set, when the pipeline can make it;
/// 5. else the only set that has it; with several, nothing: the user chooses. A set of another
///    chain is otherwise used only when chosen.
pub fn choices(base: &Path, run: &QsmRun, config: &PipelineConfig, prefer: &[String]) -> Vec<Choice> {
    let mut c = config.clone();
    let mut out = Vec::new();
    let records = crate::variants::list(base);
    for need in Need::ALL {
        let facts = crate::pipeline::requirements::scan_facts(run, &c);
        let (reads, _) = reads_and_writes(&c, &facts);
        let read: Vec<Item> = need.items().into_iter().filter(|i| reads.contains(i)).collect();
        let must = compose::needs(&c).iter().any(|(n, required)| *n == need && *required);
        let given = compose::decided(&c, need);
        let brought = !read.is_empty() && read.iter().all(|i| facts.sourced.contains(i));
        let with_chi = matches!(need, Need::LocalField | Need::Mask) && compose::computes(&c, Need::Chi);
        if !given && (brought || with_chi || (read.is_empty() && !must)) {
            continue;
        }
        // Whether the set can make it when told to (`--from need=compute`, which may turn on the
        // output that makes it: χ for χ-separation): what it reads, or for a primary input it
        // does not read directly (χ-separation that reconstructs its own QSM), the need's items.
        let computable = {
            let mut t = c.clone();
            t.sources.insert(need.id().into(), vec![compose::COMPUTE.to_string()]);
            let (_, writes) = reads_and_writes(&t, &crate::pipeline::requirements::scan_facts(run, &t));
            let made = if read.is_empty() { need.items() } else { read.clone() };
            !made.is_empty() && made.iter().all(|i| writes.contains(i))
        };
        // The chain: the χ chosen so far, else what the user right-clicked.
        let chi = compose::sources(&c, Need::Chi);
        let anchors: Vec<String> = if chi.is_empty() { prefer.to_vec() } else { chi.to_vec() };
        let related = chain(&records, &anchors);
        let mut candidates = candidates(base, need, run);
        for x in &mut candidates {
            x.chain = related.get(&x.slug).copied();
        }
        let preferred: Vec<String> = candidates.iter().filter(|x| prefer.contains(&x.slug)).map(|x| x.slug.clone())
            .take(if need.many() { usize::MAX } else { 1 }).collect();
        let mut in_chain: Vec<&Candidate> = candidates.iter().filter(|x| x.chain.is_some()).collect();
        in_chain.sort_by_key(|x| (x.chain, x.slug.clone()));
        let names = |v: &[&Candidate]| v.iter().map(|x| format!("'{}'", x.slug)).collect::<Vec<_>>().join(", ");
        let on = if anchors.is_empty() { "what this set builds on".to_string() }
            else { format!("the chain of {}", anchors.iter().map(|a| format!("'{a}'")).collect::<Vec<_>>().join(", ")) };
        let (chosen, why) = if given {
            (c.sources.get(need.id()).cloned().unwrap_or_default(), String::new())
        } else if !preferred.is_empty() {
            (preferred, "the results set it was started from".into())
        } else if let Some(first) = in_chain.first() {
            let why = if in_chain.len() == 1 { format!("the one in {on}") }
                else { format!("the closest in {on}, of {}", names(&in_chain)) };
            (vec![first.slug.clone()], why)
        } else if must && candidates.len() == 1 {
            // A primary input of the block (its χ, an analysis's segmentation) has no chain of its
            // own to follow: its only set is taken, as for a need the block cannot make.
            (vec![candidates[0].slug.clone()], "the only one that has it".into())
        } else if must && candidates.len() > 1 {
            // Several sets could be what the block builds on: the user chooses.
            (Vec::new(), String::new())
        } else if computable {
            let others = candidates.iter().collect::<Vec<_>>();
            let why = if others.is_empty() { "no results set has it".to_string() }
                else { format!("no results set in {on} has it; {} from another chain can be chosen with --from {}=SET", names(&others), need.id()) };
            (vec![compose::COMPUTE.to_string()], why)
        } else if candidates.len() == 1 {
            (vec![candidates[0].slug.clone()], "the only one that has it".into())
        } else {
            (Vec::new(), String::new())
        };
        if !chosen.is_empty() {
            c.sources.insert(need.id().into(), chosen.clone());
        }
        out.push(Choice { need, required: !computable, computable, candidates, chosen, given, why });
    }
    out
}

/// What `config`'s planned steps read and write on the scan `facts`: not the load, nor the return
/// of the outputs to the acquired grid (it reads every output).
fn reads_and_writes(config: &PipelineConfig, facts: &qsmxt_engine::scan::ScanFacts) -> (Vec<Item>, Vec<Item>) {
    use qsmxt_engine::plan::Stage;
    let plan = qsmxt_engine::plan::plan(config, facts);
    plan.steps.iter().filter(|s| !matches!(s.stage, Stage::Load | Stage::OutputSpace))
        .fold((Vec::new(), Vec::new()), |(mut r, mut w), s| {
            r.extend(s.reads.iter().copied());
            w.extend(s.outputs.iter().copied());
            (r, w)
        })
}

/// What [`choices`] decides for `config` on the dataset at `base` (on its first run), set in
/// `config`'s sources and said in the log; refused for a need the pipeline must take from a set
/// when no set, or several, have it.
pub fn autopick(base: &Path, config: &mut PipelineConfig) -> Result<(), String> {
    let runs = crate::bids::discovery::discover_runs(base, &Default::default()).unwrap_or_default();
    let Some(run) = runs.first() else { return Ok(()) };
    for ch in choices(base, run, config, &[]) {
        let (need, n) = (ch.need, ch.candidates.len());
        if ch.chosen.is_empty() {
            return Err(if n == 0 {
                format!("This pipeline needs {}, and no results set in this dataset has one yet: run a pipeline that \
                    makes it first, or name a set with --from {}=SET", need.label(), need.id())
            } else {
                format!("This pipeline needs {}, and {n} results sets have one: {}. Choose with --from {}=<set>", need.label(),
                    ch.candidates.iter().map(|c| c.slug.as_str()).collect::<Vec<_>>().join(", "), need.id())
            });
        }
        if !ch.given {
            if ch.chosen == [compose::COMPUTE] {
                log::info!("{}: computed in this set ({})", need.short(), ch.why);
            } else {
                log::info!("{} from results set '{}', {} (--from {}=compute computes it instead)",
                    need.short(), ch.chosen.join("', '"), ch.why, need.id());
            }
        }
        config.sources.insert(need.id().into(), ch.chosen);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// A set's chain is what it was built from and what was built on it, not its siblings nor an
    /// unrelated set: χ-separation on `tkd` does not count `chisep on rts` (built on `rts`) as its
    /// own, so it computes R2* rather than taking it from there by default.
    #[test]
    fn a_chain_is_ancestors_and_descendants_only() {
        let rec = |slug: &str, on: &[&str]| crate::variants::Record {
            slug: slug.into(), name: slug.into(),
            sources: on.iter().map(|s| super::SourceRecord { need: "chi".into(), set: s.to_string(), ..Default::default() }).collect(),
            ..Default::default()
        };
        let records = [rec("rts", &[]), rec("tkd", &[]), rec("chisep-on-rts", &["rts"]), rec("ilsqr", &["chisep-on-rts"]),
                       rec("ana", &["tkd"])];
        let tkd = super::chain(&records, &["tkd".into()]);
        assert_eq!(tkd.keys().collect::<Vec<_>>(), ["ana", "tkd"], "another χ's chain is not tkd's");
        let rts = super::chain(&records, &["rts".into()]);
        assert_eq!((rts.get("rts"), rts.get("chisep-on-rts"), rts.get("ilsqr")), (Some(&0), Some(&1), Some(&2)));
        let mid = super::chain(&records, &["chisep-on-rts".into()]);
        assert_eq!(mid.get("rts"), Some(&1), "the set it was built from is in its chain");
        assert!(!mid.contains_key("tkd"));
    }

    /// Several χ sets' tables stack under one header with a leading `source` column.
    #[test]
    fn tables_stack_with_a_source_column() {
        let t = |v: &str| format!("map\tmean\nChimap\t{v}\n");
        let s = super::stack_tables(&[("a".into(), t("1")), ("b".into(), t("2"))]).unwrap();
        assert_eq!(s, "source\tmap\tmean\na\tChimap\t1\nb\tChimap\t2\n");
    }
}
