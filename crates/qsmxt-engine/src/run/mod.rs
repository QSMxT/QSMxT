//! Running a plan: every step in order, each computed only when its earlier output is no longer
//! valid, its inputs read from the store as it starts and its outputs handed back as they are
//! produced.
//!
//! A plan is one run. Reconstructions from several runs (multi-orientation COSMOS and STI) are
//! not steps of any plan: `qsmxt run` makes them after every run's plan has run, from those runs'
//! outputs. They join the engine as a plan over several runs' [`ScanFacts`], whose steps read the
//! single-run plans' outputs through the same store.

use log::Level;
use serde_json::{json, Value};

use crate::cache::step_cache_key;
use crate::config::PipelineConfig;
use crate::observe::{Observer, StageEvent};
use crate::plan::{Pass, Plan, Stage, Step};
use crate::record::{Choice, Decision, RunRecord, StepRecord, StepState, Topic};
use crate::scan::{RunMetadata, ScanFacts};
use crate::stages;
use crate::store::{Completed, Data, Item, StageStore, Supplied};

/// Run `plan` (made by [`crate::plan::plan`] from `config` and `facts`) on the scan in `store`,
/// reporting to `observer`.
///
/// `config` is normalised as [`crate::plan::plan`] normalises it ([`PipelineConfig::normalised`]),
/// so the configuration the plan was made from can be passed as it is, and the steps run with,
/// and are cached under, what `qsmxt run` gives them.
///
/// What the plan says the data cannot produce ([`Plan::check`]) is the front end's to refuse
/// before calling this: `qsmxt` checks every run before the first starts.
///
/// Returns what the run did ([`RunRecord`]): every step of the plan, computed, reused or skipped,
/// with what was decided in it.
pub fn run<S: StageStore + ?Sized>(
    plan: &Plan, config: &PipelineConfig, facts: &ScanFacts, store: &mut S, observer: &mut dyn Observer,
) -> Result<RunRecord, S::Error> {
    run_until(plan, config, facts, store, observer, None)
}

/// [`run`], stopping after the step named `until` ([`crate::plan::Stage::name`]) when one is
/// given: the steps a scheduler runs once for several variants that share them, before each
/// variant's own steps. The plan is the whole run's, so every step is keyed as in a full run; the
/// record lists the steps taken. A name the plan does not have runs the whole plan.
pub fn run_until<S: StageStore + ?Sized>(
    plan: &Plan, config: &PipelineConfig, facts: &ScanFacts, store: &mut S, observer: &mut dyn Observer,
    until: Option<&str>,
) -> Result<RunRecord, S::Error> {
    let config = &config.normalised_as_planned(plan);
    // Every front end's config is held to the settings' ranges (qsmxt checks them earlier too).
    crate::schema::check_ranges(config)?;
    let (meta, load_record, load_key) = load(config, facts, store, observer)?;
    check_supplied_grids(plan, &meta, store)?;
    store.begin(&meta)?;
    let mut record = RunRecord {
        steps: vec![load_record],
        resampled: Some(meta.source_geometry.is_some()),
        recommendations: crate::recommendations::recorded(
            config, &crate::recommendations::Facts::of_run(&meta).with_manufacturer(facts.manufacturer.clone())),
        dicom_exported: false,
    };
    if !plan.processes() {
        observer.log(Level::Info, "No outputs enabled — nothing to process");
        store.finish()?;
        return Ok(record);
    }
    if !config.pipeline.do_qsm {
        observer.log(Level::Info, "QSM processing disabled — skipping reconstruction");
    }
    let mut r = Run::new(plan, config, facts, meta, store, observer);
    r.load_key = crate::cache::key_hash(&load_key);
    r.take_sourced();
    for step in plan.steps.iter().filter(|s| s.stage != Stage::Load) {
        record.steps.push(r.take(step)?);
        if until == Some(step.name.as_str()) {
            break;
        }
    }
    r.store.finish()?;
    Ok(record)
}

/// What a run of a plan would do with one of its steps, found before running it ([`dry_run`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Expected {
    /// The step's name ([`crate::plan::Stage::name`]).
    pub id: String,
    pub state: ExpectedState,
    /// The key it would be cached under ([`crate::cache::step_cache_key`]); none for a step that
    /// would do nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// What a run would do with a step, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpectedState {
    /// Its earlier output is still valid: reused.
    Cached,
    /// Computed: it has not been computed before.
    WillRun,
    /// Computed: it was computed under another key, so its own parameters or the configuration it
    /// reads have changed.
    Changed,
    /// Computed with the parameters it was computed with before: a step it reads is computed
    /// again (or its outputs are no longer held).
    Stale,
    /// It would do nothing (motion correction off, an unresampled run's resampling to an axial
    /// grid and return to the acquired grid).
    Skipped,
}

impl ExpectedState {
    /// Whether the step would be computed.
    pub fn computes(self) -> bool {
        matches!(self, Self::WillRun | Self::Changed | Self::Stale)
    }
}

/// What [`run`] would do with each step of `plan` on the scan in `store`, in the plan's order,
/// computing nothing and leaving `store` as it is: the run is taken on a [`crate::store::MemoryStore::shadow`]
/// of it, by the same code, with each step that would be computed recorded there under its key
/// instead. The steps it says are cached are exactly those `run` then reuses.
///
/// What the plan says the data cannot produce ([`Plan::check`]) is not looked at, as for [`run`].
pub fn dry_run<V: crate::store::Volumes>(
    plan: &Plan, config: &PipelineConfig, facts: &ScanFacts, store: &crate::store::MemoryStore<V>,
) -> Result<Vec<Expected>, crate::EngineError> {
    let config = &config.normalised_as_planned(plan);
    crate::schema::check_ranges(config)?;
    let before = store.recorded_keys();
    let mut shadow = store.shadow();
    let records = dry_steps(plan, config, facts, &mut shadow)?;
    let after = shadow.recorded_keys();
    Ok(records.into_iter().map(|record| {
        let key = after.get(&record.id).cloned();
        let state = match record.state {
            StepState::Cached => ExpectedState::Cached,
            StepState::Skipped => ExpectedState::Skipped,
            StepState::Computed => match before.get(&record.id) {
                None => ExpectedState::WillRun,
                Some(k) if Some(k) == key.as_ref() => ExpectedState::Stale,
                Some(_) => ExpectedState::Changed,
            },
        };
        let key = if state == ExpectedState::Skipped { None } else { key };
        Expected { id: record.id, state, key }
    }).collect())
}

/// [`dry_run`]'s run, on `store` (a shadow of the scan's): what it did with each step, each that
/// would be computed recorded there under its key, with what it reads and writes, instead.
fn dry_steps<S: StageStore + ?Sized>(
    plan: &Plan, config: &PipelineConfig, facts: &ScanFacts, store: &mut S,
) -> Result<Vec<StepRecord>, S::Error> {
    let mut quiet = ();
    let (meta, load_record, _) = load(config, facts, store, &mut quiet)?;
    check_supplied_grids(plan, &meta, store)?;
    store.begin(&meta)?;
    let mut records = vec![load_record];
    if plan.processes() {
        let mut r = Run::new(plan, config, facts, meta, store, &mut quiet);
        r.dry = true;
        r.take_sourced();
        for step in plan.steps.iter().filter(|s| s.stage != Stage::Load) {
            records.push(r.take(step)?);
        }
    }
    Ok(records)
}

/// Run one of `plan`'s engine steps on its own, on a run whose grid (from its load step) is
/// `meta`: what a front end re-running a single step uses (a mask preview, say), and tests.
/// Returns what the step did.
pub fn run_step<S: StageStore + ?Sized>(
    plan: &Plan, config: &PipelineConfig, facts: &ScanFacts, meta: &RunMetadata, step: &Step, store: &mut S,
    observer: &mut dyn Observer,
) -> Result<StepRecord, S::Error> {
    Run::new(plan, &config.normalised_as_planned(plan), facts, meta.clone(), store, observer).take(step)
}

/// A mask `sections` make (folded with `combine`, then `config`'s refinements after combining), or
/// part of it (`upto`), on the scan in `store`, as the run's mask step would make it: what a front end
/// shows while the recipe is edited ([`stages::mask::preview`]).
///
/// The steps the plan's mask step reads from are taken first, each only computed when its earlier
/// output is no longer valid, as a run takes them (so the run that follows reuses them). Nothing
/// else is written to the store: not the brain mask, and nothing downstream of it goes stale.
/// The images the sections work from are kept in `inputs` between previews, and built again only
/// when what they were built from changes ([`stages::mask::MaskInputs::key`]): a threshold or
/// morphology change reuses them. The weights of any deep-learning method in `sections` must be
/// ready ([`StageStore::models`]).
#[allow(clippy::too_many_arguments)]
pub fn preview_mask<S: StageStore + ?Sized>(
    plan: &Plan, config: &PipelineConfig, facts: &ScanFacts, store: &mut S, observer: &mut dyn Observer,
    inputs: &mut stages::mask::MaskInputs, sections: &[crate::masking::MaskSection],
    combine: crate::masking::MaskCombine, upto: stages::mask::Upto,
) -> Result<stages::mask::MaskPreview, S::Error> {
    let config = &config.normalised_as_planned(plan);
    crate::schema::check_ranges(config)?;
    let Some(at) = plan.steps.iter().position(|s| s.stage == Stage::Mask(Pass::Main)) else {
        return Err(crate::EngineError::Config("this run makes no brain mask to preview".into()).into());
    };
    let (meta, _, load_key) = load(config, facts, store, observer)?;
    store.begin(&meta)?;
    let mut upstream = vec![load_key];
    let mut r = Run::new(plan, config, facts, meta, store, observer);
    for step in mask_reads_from(plan, at) {
        r.take(step)?;
        upstream.push(format!("{}={}", step.name, r.store.recorded_key(&step.name).unwrap_or_default()));
    }
    let key = stages::mask::MaskInputs::key(config, &upstream.join(";"));
    let meta = r.meta.clone();
    inputs.fill(sections, config, key, &meta, || -> Result<_, S::Error> {
        let (phases, magnitudes) = r.echoes()?;
        Ok((phases, stages::magnitude::masking_magnitudes(sections, config, magnitudes, &meta)?))
    })?;
    r.store.models(&stages::mask::model_ids(sections, config))?;
    let preview = stages::mask::preview(sections, combine, config, inputs, &meta, upto)?;
    r.store.finish()?;
    Ok(preview)
}

/// The steps before the plan's step `at` whose outputs it reads, directly or through another of
/// them, in plan order. The inhomogeneity correction is not among them: a preview corrects the
/// echoes the recipe it shows reads itself ([`stages::magnitude::masking_magnitudes`]), from
/// the echoes the correction would read.
fn mask_reads_from(plan: &Plan, at: usize) -> Vec<&Step> {
    let mut wanted: Vec<Item> = plan.steps[at].reads.clone();
    let mut taken = vec![false; at];
    for i in (0..at).rev() {
        let step = &plan.steps[i];
        if step.stage != Stage::Load && step.outputs.iter().any(|o| wanted.contains(o)) {
            taken[i] = step.stage != Stage::InhomogeneityCorrection;
            wanted.extend(step.reads.iter().copied());
        }
    }
    (0..at).filter(|&i| taken[i]).map(|i| &plan.steps[i]).collect()
}

/// The grid the run is processed on: the cached load step's, or decided from the first echo's
/// header ([`crate::scan::resolve_geometry`]) and recorded; what the load step did; and its cache
/// key (which a mask preview keys the images it keeps on).
fn load<S: StageStore + ?Sized>(
    config: &PipelineConfig, facts: &ScanFacts, store: &mut S, observer: &mut dyn Observer,
) -> Result<(RunMetadata, StepRecord, String), S::Error> {
    // The algorithms that assume B0 along the slice normal decide the grid only when this scan's
    // B0 is tilted from it: on axial data they change nothing, and switching to or from one leaves
    // the cache alone. The header is read for that only when there are any.
    let mut header = None;
    let mut axial_only = crate::bridge::axial_only_algorithms(config, crate::scan::orientation_facts(facts, config));
    if !axial_only.is_empty() {
        let h = store.header()?;
        if !crate::scan::tilted_for_axial_only(&h.affine) {
            axial_only.clear();
        }
        header = Some(h);
    }
    // The grid every other step works on is decided here, so a setting that changes it leaves
    // nothing cached valid.
    let mut geometry = json!({
        "axial_resampling": config.pipeline.axial_resampling,
        "obliquity_threshold": config.pipeline.obliquity_threshold,
        "ignore_slice_gap": config.pipeline.ignore_slice_gap,
        // Everything after masking reads the motion-corrected echoes, and no later step's cache
        // key says so; changing these recomputes the run, as a geometry change does.
        "motion_correction": config.motion_correction,
        "registration": if config.motion_correction.enabled { Some(&config.registration) } else { None },
        // Empty unless they force resampling, so a cache from before this rule stays valid for
        // every run they did not resample.
        "axial_only": axial_only,
        // Replacing an input in place (a re-export, a corrected sidecar) changes everything
        // computed from it; nothing else would notice.
        "inputs": store.input_identity(),
        // The load step decides whether the phase is in radians ([`phase_in_radians`]), as the
        // front end said or from the phase itself.
        "phase_units": facts.phase_in_radians.map_or(json!("checked"), |r| json!(r)),
    });
    // The field strength is resolved here too. In the key only where the setting changes it, so
    // every other run's cache stays valid.
    let field_strength = crate::scan::run_field_strength(facts, config);
    if field_strength != facts.field_strength {
        geometry["field_strength"] = json!(field_strength);
    }
    let key = crate::cache::step_params_hash(None, &geometry);
    let done = |meta: &RunMetadata, state: StepState, mut decisions: Vec<Decision>| {
        decisions.extend(crate::scan::grid_decision(meta, facts, config));
        decisions.extend(magnitude_decision(facts));
        StepRecord { id: Stage::Load.name(), label: Stage::Load.label(), state, decisions }
    };
    if let Some(meta) = store.cached_scan(&key) {
        observer.log(Level::Info, "Skipping load (cached)");
        observer.stage("load", None, StageEvent::Cached);
        let record = done(&meta, StepState::Cached, store.decisions("load"));
        return Ok((meta, record, key));
    }
    observer.stage("load", None, StageEvent::Started("Loading NIfTI metadata"));
    store.start("load");
    let header = match header {
        Some(h) => h,
        None => store.header()?,
    };
    let mut meta = crate::scan::resolve_geometry(header.dims, header.voxel_size, header.affine, facts, config);
    if meta.source_geometry.is_none() {
        meta.orientation = header.orientation;
    }
    let mut decisions = Vec::new();
    if let Some(radians) = phase_in_radians(facts, meta.n_echoes, store)? {
        meta.phase_in_radians = radians;
        decisions.push(if radians {
            Decision::new(Topic::PhaseUnits, Choice::Kept, "The phase was given in radians, so it is used as it is.")
        } else {
            Decision::new(Topic::PhaseUnits, Choice::Rescaled, "The phase was not in radians, so phase scaling rescales it.")
        });
    }
    meta.slice_geometry = match &header.sidecar {
        Some(sc) => {
            let (geometry, gap) = crate::scan::check_slice_gap(sc, header.dims, header.voxel_size, &meta, config)?;
            decisions.extend(gap);
            geometry
        }
        None => None,
    };
    let (d, v) = (header.dims, header.voxel_size);
    observer.log(Level::Info, &format!(
        "Volume: {}x{}x{}, {:.2}x{:.2}x{:.2}mm, {} echoes{}, B0={:.1}T, TEs={:?}s",
        d.0, d.1, d.2, v.0, v.1, v.2, meta.n_echoes,
        if facts.n_coils > 1 { format!(" x {} uncombined coils", facts.n_coils) } else { String::new() },
        meta.field_strength, meta.echo_times,
    ));
    store.record_scan(&key, &meta, &decisions)?;
    observer.stage("load", None, StageEvent::Finished("Load"));
    let record = done(&meta, StepState::Computed, decisions);
    Ok((meta, record, key))
}

/// Whether the scan's phase (every coil's, for uncombined coils) is already in radians, so that
/// phase scaling would leave it as it is ([`stages::phase::RadiansCheck`]): as the front end said
/// ([`ScanFacts::phase_in_radians`]), or read from the phase, each echo in turn until one says it
/// is not. `None` for a scan given as real and imaginary parts, whose phase is made in radians.
/// A dry run reads it too (from the scan its shadow is of), so that it says what the run does.
fn phase_in_radians<S: StageStore + ?Sized>(
    facts: &ScanFacts, n_echoes: usize, store: &mut S,
) -> Result<Option<bool>, S::Error> {
    if facts.real_imaginary && facts.n_coils <= 1 {
        return Ok(None);
    }
    if let Some(radians) = facts.phase_in_radians {
        return Ok(Some(radians));
    }
    let items: Vec<Item> = if facts.n_coils > 1 {
        let coils = store.coils().len();
        (1..=coils).flat_map(|c| (1..=n_echoes).map(move |e| Item::CoilPhase(c, e))).collect()
    } else {
        (1..=n_echoes).map(Item::AcquiredPhase).collect()
    };
    let mut check = stages::phase::RadiansCheck::default();
    for item in items {
        if !store.has(&item) {
            continue;
        }
        if !check.add(&store.real(&item)?) {
            return Ok(Some(false));
        }
    }
    Ok(Some(check.in_radians()))
}

/// Refuse a map supplied with the scan that the run reads and that cannot be brought onto its
/// grid ([`stages::supplied::grid_problem`]), once the load step has decided the grid and before
/// anything is computed from the scan (#384). A segmentation the segmentation step reads is left
/// to it: like a mask that cannot be used, it segments the scan instead.
fn check_supplied_grids<S: StageStore + ?Sized>(plan: &Plan, meta: &RunMetadata, store: &mut S) -> Result<(), S::Error> {
    let mut problems = Vec::new();
    for item in SUPPLIED_MAPS {
        let read = plan.steps.iter().any(|s| {
            s.reads.contains(&item) && !(item == Item::SuppliedSegmentation && s.stage == Stage::Segmentation)
        });
        if let Some(g) = read.then(|| store.supplied_grid(&item)).flatten() {
            problems.extend(stages::supplied::grid_problem(&item, &g.origin, g.dims, &g.affine, meta));
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    Err(crate::EngineError::DimensionMismatch(problems.join(" ")).into())
}

/// The maps a scan can be supplied with, which the steps read onto the working grid
/// ([`Run::map`]).
const SUPPLIED_MAPS: [Item; 4] = [Item::SuppliedChi, Item::SuppliedR2, Item::SuppliedR2prime, Item::SuppliedSegmentation];

/// Every echo's phase, and every echo's magnitude (or none).
pub(crate) type Echoes = (Vec<Vec<f64>>, Vec<Vec<f64>>);

/// One run of a plan, between its steps.
pub(crate) struct Run<'r, S: StageStore + ?Sized> {
    pub(crate) plan: &'r Plan,
    pub(crate) config: &'r PipelineConfig,
    pub(crate) facts: &'r ScanFacts,
    pub(crate) meta: RunMetadata,
    pub(crate) store: &'r mut S,
    pub(crate) observer: &'r mut dyn Observer,
    /// What became of the step being taken: `None` until it is computed or found cached, and
    /// skipped if neither.
    pub(crate) state: Option<StepState>,
    /// What it decided so far.
    pub(crate) decisions: Vec<Decision>,
    /// Where the decisions made while computing it start: those are kept with it in the store,
    /// for a run that reuses it. The ones before are made every run.
    pub(crate) computing_from: usize,
    /// A dry run ([`dry_run`]): a step that would be computed is recorded under its key, its
    /// outputs held, instead.
    pub(crate) dry: bool,
    /// What the steps taken so far decided.
    pub(crate) decided: Vec<Decision>,
    /// For a store with chained keys ([`StageStore::chained_keys`]): the hash of the load step's
    /// key, and of the chained key of the step that wrote each item so far, by [`Item::key`].
    pub(crate) load_key: String,
    pub(crate) produced: std::collections::HashMap<String, String>,
}

/// A computed step, as a step of the run hands it to [`Run::record`]: [`Completed`] without what
/// it read, which the run takes from the plan ([`Run::reads`]), and without its decisions, which
/// the run kept as it made them.
pub(crate) struct Done<'a> {
    pub(crate) stage: Stage,
    pub(crate) algorithm: Option<&'a str>,
    pub(crate) params: &'a Value,
    pub(crate) outcome: Option<(&'static str, Value)>,
    pub(crate) key: &'a str,
    pub(crate) outputs: &'a [Item],
}

impl<'r, S: StageStore + ?Sized> Run<'r, S> {
    fn new(
        plan: &'r Plan, config: &'r PipelineConfig, facts: &'r ScanFacts, meta: RunMetadata, store: &'r mut S,
        observer: &'r mut dyn Observer,
    ) -> Self {
        Run { plan, config, facts, meta, store, observer, state: None, decisions: Vec::new(), computing_from: 0, dry: false,
              decided: Vec::new(), load_key: String::new(), produced: Default::default() }
    }

    /// The items taken from other results sets are keyed on the steps that made them there.
    fn take_sourced(&mut self) {
        if self.store.chained_keys() {
            for (item, producer) in self.store.sourced_producers() {
                self.produced.insert(item.key(), producer);
            }
        }
    }

    /// Take `step`, and say what it did.
    fn take(&mut self, step: &Step) -> Result<StepRecord, S::Error> {
        (self.state, self.computing_from) = (None, 0);
        self.decisions.clear();
        self.step(step)?;
        self.decided.extend(self.decisions.iter().cloned());
        Ok(StepRecord {
            id: step.name.clone(),
            label: step.label.clone(),
            state: self.state.take().unwrap_or(StepState::Skipped),
            decisions: std::mem::take(&mut self.decisions),
        })
    }

    /// Note a decision of the step being taken.
    pub(crate) fn decide(&mut self, decision: Decision) {
        self.decisions.push(decision);
    }

    /// Note that the step did nothing, and why.
    pub(crate) fn skip(&mut self, reason: &str) {
        self.decide(Decision::new(Topic::Step, Choice::Skipped, reason));
    }

    /// The step's earlier output is reused: what it decided when it was computed holds.
    pub(crate) fn reuse(&mut self, stage: Stage) {
        self.state = Some(StepState::Cached);
        let earlier = self.store.decisions(&stage.name());
        self.decisions.extend(earlier);
    }

    fn step(&mut self, step: &Step) -> Result<(), S::Error> {
        match step.stage {
            Stage::Load => Ok(()),
            Stage::ComplexToMagPhase => self.complex_to_mag_phase(),
            Stage::ScalePhase => self.scale_phase(),
            Stage::CoilCombination => self.combine_coils(),
            Stage::TukeyWindow => self.tukey_window(),
            Stage::ResampleAxial => self.resample_axial(),
            Stage::InhomogeneityCorrection => self.homogeneity(),
            Stage::Magnitude => self.magnitude(),
            Stage::Mask(Pass::Main) => self.mask(step),
            Stage::Mask(Pass::Reliable) => self.reliable_mask(step),
            Stage::FieldMap => self.field_map(),
            Stage::BackgroundRemoval(pass) => self.background_removal(step, pass),
            Stage::Inversion(pass) if stages::inversion::iqsm_algorithm(self.config).is_some() => self.iqsm(step, pass),
            Stage::Inversion(pass) => self.inversion(step, pass),
            Stage::Tgv(pass) => self.tgv(pass),
            Stage::Qsmart(pass) => self.qsmart(pass),
            Stage::TwoPassCombination => self.two_pass_combination(),
            Stage::Reference => self.reference(false),
            Stage::SinglePassReference => self.reference(true),
            Stage::Swi => self.swi(),
            Stage::Smwi => self.smwi(),
            Stage::Relaxometry => self.relaxometry(),
            Stage::R2 => self.r2(step),
            Stage::ChiSeparation => self.chi_separation(step),
            Stage::Motion => self.motion(),
            Stage::Segmentation => self.segmentation(step),
            Stage::Analysis => self.analysis(),
            Stage::OutputSpace => self.output_space(),
        }
    }

    /// `params` with the fingerprint ([`StageStore::fingerprint`]) of each file supplied with the scan
    /// that the step reads, under `supplied`: replacing one of those files recomputes the steps
    /// that read it and nothing else (#383). `params` is returned as it is when the step reads none.
    pub(crate) fn with_supplied(&mut self, mut params: Value, items: &[Item]) -> Value {
        if !items.is_empty() {
            let identities: serde_json::Map<String, Value> =
                items.iter().map(|item| (item.key(), self.store.fingerprint(item))).collect();
            params["supplied"] = Value::Object(identities);
        }
        params
    }

    /// `item` as a step reads it: a map supplied with the scan on the working grid
    /// ([`stages::supplied::conform`]), anything else as the store holds it.
    pub(crate) fn map(&mut self, item: &Item) -> Result<Vec<f64>, S::Error> {
        if SUPPLIED_MAPS.contains(item) {
            if let Supplied::Found { origin, data, dims, affine } = self.store.supplied(item) {
                return Ok(stages::supplied::conform(item, &origin, data, dims, &affine, &self.meta)?);
            }
        }
        self.store.real(item)
    }

    /// The key `step` is cached under, unless its earlier output is still valid (then `None`, with
    /// `skipping` logged). Otherwise the step starts, `doing` being what it does.
    pub(crate) fn begin(&mut self, stage: Stage, algorithm: Option<&str>, params: &Value, skipping: &str, doing: &str) -> Option<String> {
        let key = self.cache_key(stage, algorithm, params);
        // The store and the observer know a step by its name.
        let step = &stage.name();
        if self.store.cached(step, &key) {
            self.produced_by(stage, &key);
            self.observer.log(Level::Info, skipping);
            self.observer.stage(step, algorithm, StageEvent::Cached);
            self.reuse(stage);
            return None;
        }
        if self.dry {
            self.pretend(stage, algorithm, params, &key);
            return None;
        }
        self.observer.stage(step, algorithm, StageEvent::Started(doing));
        self.store.start(step);
        self.computing_from = self.decisions.len();
        Some(key)
    }

    /// The key `stage` is cached under: [`step_cache_key`], chained to what it reads when the store
    /// is shared ([`StageStore::chained_keys`]).
    pub(crate) fn cache_key(&mut self, stage: Stage, algorithm: Option<&str>, params: &Value) -> String {
        let key = step_cache_key(stage, algorithm, params, self.config);
        if !self.store.chained_keys() {
            return key;
        }
        let inputs: Vec<(String, String)> = self.reads(stage).iter().map(|i| {
            let k = i.key();
            let producer = self.produced.get(&k).cloned().unwrap_or_else(|| self.load_key.clone());
            (k, producer)
        }).collect();
        crate::cache::chained_key(&key, &inputs)
    }

    /// `stage`, cached or computed under `key`, wrote what the plan says it writes: what reads
    /// them is keyed on it.
    pub(crate) fn produced_by(&mut self, stage: Stage, key: &str) {
        if !self.store.chained_keys() {
            return;
        }
        let hash = crate::cache::key_hash(key);
        for item in self.details(stage).map(|d| d.writes).unwrap_or_default() {
            self.produced.insert(item.key(), hash.clone());
        }
    }

    /// In a dry run, record `step` as computed under `key`, with the outputs the plan says it
    /// writes, so the steps after it see what they would.
    pub(crate) fn pretend(&mut self, stage: Stage, algorithm: Option<&str>, params: &Value, key: &str) {
        let outputs = self.details(stage).map(|d| d.writes).unwrap_or_default();
        // A dry run's store is a shadow ([`crate::store::MemoryStore::shadow`]), which takes these without fail.
        for item in &outputs {
            let _ = self.store.put(*item, Data::Mask(&[]));
        }
        let _ = self.record(Done { stage, algorithm, params, outcome: None, key, outputs: &outputs });
    }

    /// Keep an output, and show it. A volume on a grid of its own (a projection) is kept but not
    /// shown: the observer's volumes are on the run's grid.
    pub(crate) fn put(&mut self, item: Item, data: Data<'_>) -> Result<(), S::Error> {
        self.store.put(item, data)?;
        match data {
            Data::Real(v) => self.observer.output(&item, qsm_core::pipeline::VolumeRef::Real(v)),
            Data::Mask(m) => self.observer.output(&item, qsm_core::pipeline::VolumeRef::Mask(m)),
            Data::OnGrid(..) | Data::Json(_) | Data::Text(_) | Data::Same(_) => {}
        }
        Ok(())
    }

    /// Record a computed step, with what it decided while computed. It is named by its stage
    /// ([`Stage::label`]) in the log and the events, as in the run record and the plan, so a
    /// front end shows one name for a step however it learnt of it.
    pub(crate) fn complete(&mut self, c: Done<'_>) -> Result<(), S::Error> {
        let (step, algorithm, label) = (c.stage.name(), c.algorithm, c.stage.label());
        self.record(c)?;
        self.observer.stage(&step, algorithm, StageEvent::Finished(&label));
        Ok(())
    }

    /// Keep a computed step in the store, with what it decided while computed and what it read:
    /// the plan's [`Step::reads`] for it, as this run's decisions so far left them
    /// ([`Self::reads`]), never a list of its own.
    pub(crate) fn record(&mut self, c: Done<'_>) -> Result<(), S::Error> {
        let decisions = self.decisions[self.computing_from.min(self.decisions.len())..].to_vec();
        let inputs = self.reads(c.stage);
        let Done { stage, algorithm, params, outcome, key, outputs } = c;
        let step = &stage.name();
        self.store.record(&Completed { step, algorithm, params, outcome, key, inputs: &inputs, outputs, decisions: &decisions })?;
        if self.store.chained_keys() {
            let hash = crate::cache::key_hash(key);
            for item in outputs {
                self.produced.insert(item.key(), hash.clone());
            }
        }
        self.state = Some(StepState::Computed);
        Ok(())
    }

    /// What `step` reads: the plan's [`Step::reads`], drawn again from the facts as the run's
    /// decisions so far left them ([`crate::pipeline_graph::as_decided`]) — a supplied mask that
    /// could not be used is computed from the echoes, and reads them. The same items the graph
    /// after the run ([`crate::pipeline_graph::pipeline_graph_after`]) draws the step reading.
    fn reads(&self, stage: Stage) -> Vec<Item> {
        self.details(stage).map(|d| d.reads).unwrap_or_default()
    }

    /// What `step` reads and writes in this run: the plan's, drawn again from the facts as the
    /// run's decisions so far left them, and knowing whether the run is resampled (a run that is
    /// not writes its working echoes before the resampling step, which it skips) and whether its
    /// phase is in radians (then phase scaling is skipped, and the steps after it read the phase
    /// as given).
    fn details(&self, stage: Stage) -> Option<crate::pipeline_graph::StepDetails> {
        let decided = self.decided.iter().chain(&self.decisions);
        let ran = crate::pipeline_graph::with_phase_units(&crate::pipeline_graph::as_decided(self.facts, decided), &self.meta);
        let resampled = Some(self.meta.source_geometry.is_some());
        crate::pipeline_graph::step_details(self.plan, self.config, &ran, resampled).into_iter().zip(&self.plan.steps)
            .find(|(_, s)| s.stage == stage).map(|(d, _)| d)
    }

    pub(crate) fn log(&mut self, level: Level, message: &str) {
        self.observer.log(level, message);
    }
}

/// Whether the field-mapping step writes [`Item::FieldMask`]: when it maps one total field from
/// every echo (not a per-echo QSM's echo fields, nor a route without a field map).
pub(crate) fn field_mask_written(plan: &Plan, config: &PipelineConfig, n_echoes: usize) -> bool {
    plan.has(Stage::FieldMap) && !crate::bridge::per_echo(config, n_echoes)
}

/// How a pass is named in progress messages and the log: nothing for a single-pass run's (only)
/// pass, so its log reads as it always has.
pub(crate) fn pass_label(pass: Pass) -> &'static str {
    match pass {
        Pass::Main => "",
        Pass::Reliable => " (reliable pass)",
    }
}

/// Whether motion correction, switched on, was applied to the run ([`Topic::MotionCorrection`]):
/// the plan decides it per run ([`crate::plan::Plan::motion_corrected`]), so the methods text can
/// say which runs it was applied to.
pub(crate) fn motion_decision(applied: bool) -> Decision {
    if applied {
        Decision::new(Topic::MotionCorrection, Choice::Applied, "Motion correction was applied.")
    } else {
        Decision::new(Topic::MotionCorrection, Choice::NotApplied,
            "Motion correction was not applied: it needs at least two echoes with magnitude images.")
    }
}

/// What the run takes in place of magnitude images it has none of ([`Topic::Magnitude`]): the
/// phase alone. `None` for a run with magnitude images (or real and imaginary parts).
pub(crate) fn magnitude_decision(facts: &ScanFacts) -> Option<Decision> {
    if facts.has_magnitude {
        return None;
    }
    Some(match &facts.magnitude_unused {
        Some(why) => Decision::new(Topic::Magnitude, Choice::NotApplied,
            "The magnitude images were not used: they are not on the phase images' grid, so the run used the phase alone.")
            .with_detail(why.clone()),
        None => Decision::new(Topic::Magnitude, Choice::Unavailable,
            "The scan has no magnitude images, so the run used the phase alone."),
    })
}

/// The χ bound DECOMPOSE's search takes from the field strength `b0` (T) and `echo_times` (s),
/// when it takes it from the echo spacing ([`Topic::ChiBound`]), in ppm, so the methods text can
/// give it. `None` for another method, a fixed bound, or echo times that give no bound (qsm-core
/// refuses the run).
pub(crate) fn chi_bound_decision(config: &PipelineConfig, b0: f64, echo_times: &[f64]) -> Option<Decision> {
    let s = &config.separation;
    if s.algorithm != crate::SeparationAlgorithm::Decompose || s.decompose.chi_bound != crate::ChiBoundChoice::EchoSpacing {
        return None;
    }
    let bound = s.decompose.chi_bound.resolve(b0, echo_times)?;
    Some(Decision::new(Topic::ChiBound, Choice::Computed, format!(
        "The χ search was bounded at {bound:.2} ppm, from the field strength and echo spacing.")))
}

/// The run's phase is converted to ppm with the scanner's `ImagingFrequency` when the scan gives
/// one (decided 2026-11-10: every run, as the MEDI and χ-separation toolboxes do), else with γ̄
/// times the nominal field strength. Only the fallback is recorded ([`Topic::CentreFrequency`]),
/// so the methods text can say it.
pub(crate) fn centre_frequency_decision(facts: &ScanFacts, config: &PipelineConfig) -> Option<Decision> {
    // The nominal field by choice is the setting's, which the methods text names itself.
    let by_choice = config.field_mapping.field_strength_source == crate::enums::FieldStrengthSource::Nominal;
    (facts.imaging_frequency.is_none() && !by_choice).then(|| {
        Decision::new(Topic::CentreFrequency, Choice::Unavailable,
            "Phase was converted to ppm with the nominal field strength: the data gave no centre \
             frequency (ImagingFrequency).")
            .with_detail(format!("{} T", facts.field_strength))
    })
}

/// The complex-fit field map on unevenly spaced echoes runs MEDI's `Fit_ppm_complex_TE`
/// ([`crate::stages::field::complex_fit`]); only that is recorded ([`Topic::ComplexFit`]), so the
/// methods text can name the fit that ran.
pub(crate) fn complex_fit_decision(config: &PipelineConfig, meta: &RunMetadata) -> Option<Decision> {
    (stages::field::complex_fit(config, meta) == Some(stages::field::ComplexFit::Te)).then(|| {
        Decision::new(Topic::ComplexFit, Choice::Uneven,
            "The echoes were unevenly spaced, so the complex fit was MEDI's Fit_ppm_complex_TE.")
    })
}

/// What the field map did with `n_echoes` echoes ([`Topic::EchoCombination`],
/// [`Topic::BipolarCorrection`]), so the methods text says it only of the runs that did it.
/// Nothing for a complex fit, which fits the echoes itself.
pub(crate) fn echo_decisions(config: &PipelineConfig, n_echoes: usize) -> Vec<Decision> {
    use crate::stages::field::{corrects_bipolar, removes_phase_offsets};
    if config.field_mapping.b0_estimation == crate::enums::B0Estimation::ComplexFit {
        return Vec::new();
    }
    let mut out = Vec::new();
    if n_echoes == 1 {
        out.push(Decision::new(Topic::EchoCombination, Choice::NotApplied,
            "The scan has one echo: no phase offsets were removed and no echoes were combined."));
    }
    if config.field_mapping.bipolar_correction && removes_phase_offsets(config, n_echoes) {
        out.push(if corrects_bipolar(config, n_echoes) {
            Decision::new(Topic::BipolarCorrection, Choice::Applied, "Bipolar correction was applied.")
        } else {
            Decision::new(Topic::BipolarCorrection, Choice::NotApplied,
                "Bipolar correction was not applied: it needs at least three echoes.")
        });
    }
    out
}

/// Whether MEDI+0's CSF term is applied to a MEDI run of `n_echoes` echoes ([`Topic::MediCsf`]):
/// QSM.rs applies it on three or more and runs MEDI without it on fewer (the plan warns), so the
/// methods text can say what was done. `None` for another inversion or with the term off.
pub(crate) fn medi_csf_decision(config: &PipelineConfig, n_echoes: usize) -> Option<Decision> {
    (config.inversion.algorithm == crate::QsmAlgorithm::Medi && config.inversion.medi.csf).then(|| {
        if n_echoes >= 3 {
            Decision::new(Topic::MediCsf, Choice::Applied,
                "MEDI's zero reference to the ventricular CSF (MEDI+0) was applied.")
        } else {
            Decision::new(Topic::MediCsf, Choice::NotApplied,
                "MEDI's zero reference to the ventricular CSF (MEDI+0) was not applied: it needs at least three echoes.")
        }
    })
}

mod volumes;

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod reads_tests;

#[cfg(test)]
mod dry_tests;

#[cfg(test)]
mod stage_tests;

#[cfg(test)]
mod rerun_tests;

#[cfg(test)]
mod record_tests;

#[cfg(test)]
mod preview_tests;
