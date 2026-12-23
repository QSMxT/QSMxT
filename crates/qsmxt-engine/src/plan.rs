//! What a run will do, decided before it starts: its steps in the order they run, the
//! deep-learning models they need, the memory it will take, and what its data cannot produce.
//!
//! [`plan`] reads only the configuration and the scan's [`ScanFacts`], so a front end can show all
//! of it before anything is computed (qsmbly: the weights to download, the memory estimate, the
//! requirement warnings). `qsmxt run` runs the steps in this order, so the plan a front end shows
//! is the run that happens.

use serde::Serialize;

use crate::bridge::{field_mapping_runs, skips_bgremove};
use crate::config::PipelineConfig;
use crate::enums::*;
use crate::requirements::{self, Check, Output};
use crate::memory::MemoryProfile;
use crate::scan::ScanFacts;
use crate::store::Item;

/// Which of a two-pass run's reconstructions a step belongs to. A single-pass run has only the
/// main one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Pass {
    /// The ordinary reconstruction, on the brain mask: the only one of a single-pass run, and the
    /// "filled mask" pass of a two-pass run.
    Main,
    /// The second pass of a two-pass run, on the reliable-phase mask.
    Reliable,
}

impl Pass {
    /// Appended to the pass's step names: nothing for the main pass, `-reliable` for the other.
    pub fn suffix(self) -> &'static str {
        match self {
            Pass::Main => "",
            Pass::Reliable => crate::cache::RELIABLE_SUFFIX,
        }
    }
}

/// A step of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Stage {
    /// The grid the run is processed on, from the first echo's header.
    Load,
    /// Every echo's magnitude and phase (radians) from the real and imaginary parts, on the
    /// acquired grid: planned for a scan given as those.
    ComplexToMagPhase,
    /// Every echo's phase (every coil's, for uncombined coils) rescaled to radians on the acquired
    /// grid: planned unless the phase is known to be in radians
    /// ([`crate::scan::ScanFacts::phase_in_radians`]), and doing anything only when the load step
    /// finds it is not. Never for real and imaginary parts, whose phase is made in radians.
    ScalePhase,
    /// Uncombined receive coils combined by MCPC-3D-S into every echo's phase and magnitude, on
    /// the acquired grid: planned for a scan of uncombined coils, after phase scaling.
    CoilCombination,
    /// The k-space Tukey window on every echo's complex image, on the acquired grid
    /// (`pipeline.tukey_window`, only when it is on).
    TukeyWindow,
    /// Every echo, phase and magnitude together, resampled to an axial grid: planned when the
    /// configuration can resample this scan ([`crate::scan::can_resample`]), and doing anything
    /// only when its grid ([`crate::scan::resolve_geometry`]) is resampled.
    ResampleAxial,
    /// Inhomogeneity correction of the magnitudes its consumers ask for
    /// ([`crate::stages::homogeneity::targets`]): the echoes masking reads, every echo for the
    /// combined magnitude, and QSMART's vessel magnitude. Planned only when one asks.
    InhomogeneityCorrection,
    /// The combined magnitude: the root sum of squares of every echo's magnitude (corrected, when
    /// the correction is on). Planned when it is published or a step reads it.
    Magnitude,
    /// The brain mask (main pass), or the reliable-phase mask of a two-pass run.
    Mask(Pass),
    /// Retrospective motion correction of the echoes (run, or its earlier output forgotten when
    /// it is off).
    Motion,
    Swi,
    Segmentation,
    /// T2* and R2* (`t2star_r2star`).
    Relaxometry,
    /// R2 and R2′ (`r2_r2prime`).
    R2,
    /// The total field (`unwrap`).
    FieldMap,
    /// Background-field removal, iQFM included (`bgremove`).
    BackgroundRemoval(Pass),
    /// The dipole inversion of the local field, or iQSM/iQSM+ from phase (`invert`).
    Inversion(Pass),
    /// TGV-QSM, from the total field or echo 1's phase (`tgv`).
    Tgv(Pass),
    /// QSMART, from the total field (`qsmart`).
    Qsmart(Pass),
    /// The two passes' maps combined into one (`twopass`).
    TwoPassCombination,
    /// The final susceptibility map: the raw map referenced over its support.
    Reference,
    /// A two-pass run's single-pass map, referenced over its own support.
    SinglePassReference,
    Smwi,
    ChiSeparation,
    /// Per-structure statistics over the segmentation.
    Analysis,
    /// The outputs returned to the acquired grid, after axial resampling.
    OutputSpace,
}

impl Stage {
    /// Every step a run can have, each pass of a two-pass step.
    pub const ALL: [Stage; 31] = [
        Stage::Load, Stage::ComplexToMagPhase, Stage::ScalePhase, Stage::CoilCombination, Stage::TukeyWindow, Stage::ResampleAxial, Stage::InhomogeneityCorrection,
        Stage::Magnitude, Stage::Mask(Pass::Main), Stage::Mask(Pass::Reliable), Stage::Motion, Stage::Swi,
        Stage::Segmentation, Stage::Relaxometry, Stage::R2, Stage::FieldMap, Stage::BackgroundRemoval(Pass::Main),
        Stage::BackgroundRemoval(Pass::Reliable), Stage::Inversion(Pass::Main), Stage::Inversion(Pass::Reliable),
        Stage::Tgv(Pass::Main), Stage::Tgv(Pass::Reliable), Stage::Qsmart(Pass::Main), Stage::Qsmart(Pass::Reliable),
        Stage::TwoPassCombination, Stage::Reference, Stage::SinglePassReference, Stage::Smwi, Stage::ChiSeparation,
        Stage::Analysis, Stage::OutputSpace,
    ];

    /// The step a name ([`Stage::name`]) is, as a store or provenance records it.
    pub fn from_name(name: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The step's name in a front end's cache and in provenance (`mask`, `invert-reliable`, ...).
    pub fn name(&self) -> String {
        let (base, pass) = match *self {
            Stage::Load => ("load", Pass::Main),
            Stage::ComplexToMagPhase => ("complex_to_mag_phase", Pass::Main),
            Stage::ScalePhase => ("scale_phase", Pass::Main),
            Stage::CoilCombination => ("combine_coils", Pass::Main),
            Stage::TukeyWindow => ("tukey_window", Pass::Main),
            Stage::ResampleAxial => ("resample_axial", Pass::Main),
            Stage::InhomogeneityCorrection => ("inhomog", Pass::Main),
            Stage::Magnitude => ("magnitude", Pass::Main),
            Stage::Mask(p) => ("mask", p),
            Stage::Motion => ("motion", Pass::Main),
            Stage::Swi => ("swi", Pass::Main),
            Stage::Segmentation => ("segmentation", Pass::Main),
            Stage::Relaxometry => ("t2star_r2star", Pass::Main),
            Stage::R2 => ("r2_r2prime", Pass::Main),
            Stage::FieldMap => ("unwrap", Pass::Main),
            Stage::BackgroundRemoval(p) => ("bgremove", p),
            Stage::Inversion(p) => ("invert", p),
            Stage::Tgv(p) => ("tgv", p),
            Stage::Qsmart(p) => ("qsmart", p),
            Stage::TwoPassCombination => ("twopass", Pass::Main),
            Stage::Reference => ("reference", Pass::Main),
            Stage::SinglePassReference => ("reference-singlepass", Pass::Main),
            Stage::Smwi => ("smwi", Pass::Main),
            Stage::ChiSeparation => ("chi_separation", Pass::Main),
            Stage::Analysis => ("analysis", Pass::Main),
            Stage::OutputSpace => ("output_space", Pass::Main),
        };
        format!("{base}{}", pass.suffix())
    }
}

impl Stage {
    /// One of the steps that make the echoes every later step reads ([`crate::stages::phase`]).
    pub fn makes_echoes(&self) -> bool {
        matches!(self, Stage::ComplexToMagPhase | Stage::ScalePhase | Stage::CoilCombination | Stage::TukeyWindow
            | Stage::ResampleAxial)
    }

    /// What the step is called where a front end lists the steps (qsmbly's plan view), the pass
    /// named for a two-pass run's second one.
    pub fn label(&self) -> String {
        let (base, pass) = match *self {
            Stage::Load => ("Load", Pass::Main),
            Stage::ComplexToMagPhase => ("Complex to magnitude/phase", Pass::Main),
            Stage::ScalePhase => ("Phase scaling", Pass::Main),
            Stage::CoilCombination => ("Coil combination", Pass::Main),
            Stage::TukeyWindow => ("Tukey window", Pass::Main),
            Stage::ResampleAxial => ("Resample to an axial grid", Pass::Main),
            Stage::InhomogeneityCorrection => ("Inhomogeneity correction", Pass::Main),
            Stage::Magnitude => ("Combined magnitude", Pass::Main),
            Stage::Mask(Pass::Main) => ("Brain mask", Pass::Main),
            Stage::Mask(Pass::Reliable) => ("Reliable-phase mask", Pass::Main),
            Stage::Motion => ("Motion correction", Pass::Main),
            Stage::Swi => ("SWI", Pass::Main),
            Stage::Segmentation => ("Segmentation", Pass::Main),
            Stage::Relaxometry => ("T2* and R2*", Pass::Main),
            Stage::R2 => ("R2 and R2′", Pass::Main),
            Stage::FieldMap => ("Field map", Pass::Main),
            Stage::BackgroundRemoval(p) => ("Background-field removal", p),
            Stage::Inversion(p) => ("Dipole inversion", p),
            Stage::Tgv(p) => ("TGV-QSM", p),
            Stage::Qsmart(p) => ("QSMART", p),
            Stage::TwoPassCombination => ("Two-pass combination", Pass::Main),
            Stage::Reference => ("Referencing", Pass::Main),
            Stage::SinglePassReference => ("Single-pass referencing", Pass::Main),
            Stage::Smwi => ("SMWI", Pass::Main),
            Stage::ChiSeparation => ("χ-separation", Pass::Main),
            Stage::Analysis => ("Region statistics", Pass::Main),
            Stage::OutputSpace => ("Return to the acquired grid", Pass::Main),
        };
        match pass {
            Pass::Main => base.to_string(),
            Pass::Reliable => format!("{base} (reliable pass)"),
        }
    }
}

impl Stage {
    /// The step's short names, where a front end has little room: a pill ("Inversion") and a
    /// narrow strip ("Inv"); a second pass is numbered ("Inversion 2", "In2").
    pub fn short(&self) -> (String, String) {
        let (name, abbrev, pass) = match *self {
            Stage::Load => ("Load", "Ld", Pass::Main),
            Stage::ComplexToMagPhase => ("Mag/Phase", "M/P", Pass::Main),
            Stage::ScalePhase => ("Scale", "Sc", Pass::Main),
            Stage::CoilCombination => ("Coils", "Co", Pass::Main),
            Stage::TukeyWindow => ("Tukey", "Tk", Pass::Main),
            Stage::ResampleAxial => ("Resample", "Rs", Pass::Main),
            Stage::InhomogeneityCorrection => ("Inhomog", "Ih", Pass::Main),
            Stage::Magnitude => ("Combine", "Cb", Pass::Main),
            Stage::Mask(p) => ("Mask", "Mk", p),
            Stage::Motion => ("Motion", "Mo", Pass::Main),
            Stage::Swi => ("SWI", "SWI", Pass::Main),
            Stage::Segmentation => ("Seg", "Sg", Pass::Main),
            Stage::Relaxometry => ("R2*", "R2*", Pass::Main),
            Stage::R2 => ("R2′", "R2′", Pass::Main),
            Stage::FieldMap => ("Field", "Fd", Pass::Main),
            Stage::BackgroundRemoval(p) => ("BFR", "BF", p),
            Stage::Inversion(p) => ("Inversion", "In", p),
            Stage::Tgv(p) => ("TGV", "TG", p),
            Stage::Qsmart(p) => ("QSMART", "QM", p),
            Stage::TwoPassCombination => ("Two-pass", "2P", Pass::Main),
            Stage::Reference => ("Ref", "Ref", Pass::Main),
            Stage::SinglePassReference => ("Ref 1", "Rf1", Pass::Main),
            Stage::Smwi => ("SMWI", "SM", Pass::Main),
            Stage::ChiSeparation => ("χ-sep", "χs", Pass::Main),
            Stage::Analysis => ("Stats", "St", Pass::Main),
            Stage::OutputSpace => ("Regrid", "Rg", Pass::Main),
        };
        match pass {
            Pass::Main if matches!(self, Stage::Inversion(_)) => (name.into(), "Inv".into()),
            Pass::Main if matches!(self, Stage::BackgroundRemoval(_)) => (name.into(), "BFR".into()),
            Pass::Main if matches!(self, Stage::Tgv(_)) => (name.into(), "TGV".into()),
            Pass::Main => (name.into(), abbrev.into()),
            Pass::Reliable => (format!("{name} 2"), format!("{abbrev}2")),
        }
    }
}

/// One step of a [`Plan`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub stage: Stage,
    /// The deep-learning models the step runs, by QSM.rs model id: the weights to have ready
    /// before it is computed.
    pub models: Vec<&'static str>,
    /// [`Stage::name`]: what the observer's events and the cache call the step.
    pub name: String,
    /// [`Stage::label`]: what a front end calls it.
    pub label: String,
    /// The algorithm it runs, as the observer reports it (`vsharp`, `rts`), for a step with a
    /// choice of one.
    pub algorithm: Option<String>,
    /// That algorithm's name as the methods text gives it ("V-SHARP", "RTS").
    pub algorithm_label: Option<String>,
    /// The items it reads ([`crate::pipeline_graph`] draws an edge from each one's writer).
    pub reads: Vec<Item>,
    /// The items it writes: its outputs, each described by [`Item::meta`].
    pub outputs: Vec<Item>,
    /// The memory it takes at its peak, in bytes, on the host and store the plan was made for
    /// ([`Plan::memory_profile`]; [`crate::memory::estimate`]).
    pub memory_bytes: u64,
}

impl Step {
    /// A step of `stage` running `models`, its name and label filled in; what it runs, reads
    /// and writes is filled in by [`plan`], which knows the rest of the run.
    pub fn new(stage: Stage, models: Vec<&'static str>) -> Self {
        Step {
            stage, models, name: stage.name(), label: stage.label(),
            algorithm: None, algorithm_label: None, reads: Vec::new(), outputs: Vec::new(), memory_bytes: 0,
        }
    }
}

/// What a run will do.
/// Serialises (as front ends pass it on, e.g. to JavaScript) with each step as its stage and
/// models.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    /// Every step, in the order the run takes them.
    pub steps: Vec<Step>,
    /// Every model any step needs, each once, in the order they are first needed.
    pub models: Vec<&'static str>,
    /// The run's estimated peak memory: the largest of its steps' [`Step::memory_bytes`].
    pub peak_memory_bytes: u64,
    /// The name of the step that sets [`Self::peak_memory_bytes`], when the run computes anything.
    pub peak_memory_step: Option<String>,
    /// The host and store the memory figures are for.
    pub memory_profile: MemoryProfile,
    /// The most the run can take on that host, when there is a hard limit (a browser's WASM heap).
    pub memory_budget_bytes: Option<u64>,
    /// The step whose estimate exceeds the budget first, when one does. The same is among
    /// [`Self::check`]'s warnings.
    pub over_budget: Option<OverBudget>,
    /// What the scan's data cannot produce of what was enabled ([`requirements::scan_check`]):
    /// errors for outputs asked for, warnings for outputs another option implied (the run goes
    /// ahead without those).
    pub check: Check,
    /// Where the run departs from the configuration for this scan, for the log: an option this
    /// scan's inputs rule out.
    pub notes: Vec<String>,
    /// What normalising the configuration changed ([`PipelineConfig::normalised`]): the outputs
    /// switched on because another output needs them, each with its reason.
    pub adjustments: Vec<crate::normalise::Adjustment>,
    /// The configuration the plan was made from, normalised: what the run takes.
    pub config: PipelineConfig,
    /// Two-pass artefact reduction runs.
    pub two_pass: bool,
    /// The echoes the stages after masking read are motion-corrected, and so is the mask they work
    /// in (the voxels every echo still covers).
    pub motion_corrected: bool,
    /// What the inhomogeneity correction step corrects ([`Stage::InhomogeneityCorrection`]; empty
    /// when the plan has none).
    pub homogeneity: crate::stages::magnitude::Targets,
    /// The scan's echo count, for the plan's methods text ([`crate::methods::methods_structured`]).
    #[serde(skip)]
    pub n_echoes: usize,
}

/// A step estimated to need more memory than the host has ([`Plan::over_budget`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OverBudget {
    /// The step's name ([`Stage::name`]).
    pub step: String,
    pub bytes: u64,
    pub budget_bytes: u64,
    /// The settings that bring its memory down, by config path
    /// ([`crate::memory::reducing_settings`]).
    pub settings: Vec<&'static str>,
}

impl Plan {
    /// Whether the run computes anything after loading the scan.
    pub fn processes(&self) -> bool {
        self.steps.iter().any(|s| s.stage != Stage::Load)
    }

    /// Whether the plan has `stage`.
    pub fn has(&self, stage: Stage) -> bool {
        self.steps.iter().any(|s| s.stage == stage)
    }
}

/// `id`, if it names a model in QSM.rs's registry (a deep-learning algorithm): every algorithm
/// option is named after its model, and the classical ones are not in the registry.
fn model(id: &str) -> Option<&'static str> {
    qsm_core::models::find_model(id).map(|m| m.id)
}

/// The steps of one reconstruction pass: background removal and dipole inversion, by whichever
/// route the chosen algorithm takes. Both passes of a two-pass run take the same route.
fn reconstruction(config: &PipelineConfig, pass: Pass) -> Vec<Step> {
    let inversion = &config.inversion.algorithm;
    let single = |stage: Stage, models: Vec<&'static str>| vec![Step::new(stage, models)];
    match inversion {
        QsmAlgorithm::Tgv => single(Stage::Tgv(pass), vec![]),
        QsmAlgorithm::Qsmart => single(Stage::Qsmart(pass), vec![]),
        QsmAlgorithm::Iqsm | QsmAlgorithm::IqsmPlus => single(
            Stage::Inversion(pass),
            crate::stages::inversion::iqsm_algorithm(config).and_then(model).into_iter().collect(),
        ),
        _ => {
            let mut steps = Vec::new();
            // The total-field methods (TFI, AutoQSM, NeXtQSM) remove or model the
            // background themselves, so there is no separate step for it.
            if !skips_bgremove(config) {
                let bf = config.bg_removal.algorithm;
                let id = if bf == BfAlgorithm::Iqfm { model("iqfm") } else { model(&bf.to_string()) };
                steps.push(Step::new(Stage::BackgroundRemoval(pass), id.into_iter().collect()));
            }
            steps.push(Step::new(Stage::Inversion(pass), model(&inversion.to_string()).into_iter().collect()));
            steps
        }
    }
}

/// Whether R2′ may come from R2PRIMEnet on this scan: computed rather than supplied, not
/// certain to be measured, and allowed at this field strength. Asked for by name it is predicted;
/// under `auto` it is when there is no R2 to subtract, and also when the R2 is to come from a MESE,
/// which can still prove unusable when it is read (an unreadable echo, a grid that shares no
/// space with the run's): the step then predicts R2′ instead, so its weights are listed.
fn may_predict_r2prime(facts: &ScanFacts, config: &PipelineConfig) -> bool {
    let s = &config.separation;
    if s.custom_r2prime_tool.is_some() || s.r2prime_strategy == R2PrimeStrategy::Mese {
        return false;
    }
    let certainly_measured = s.custom_r2_tool.is_some() && requirements::r2_problem(facts, config).is_none();
    let predicts = s.r2prime_strategy == R2PrimeStrategy::R2primenet || !certainly_measured;
    predicts && requirements::r2primenet_off_field(
        facts.field_strength, s.r2prime_strategy, s.r2primenet.ignore_field_mismatch).is_none()
}

/// Plan one run of `config` on the scan `facts` describes, as `qsmxt run` runs it: its memory
/// figures are native, with the volumes in files ([`MemoryProfile::NATIVE`]).
///
/// `config` is normalised first ([`PipelineConfig::normalised_for`]), so it may be given as the user
/// left it: the plan is that of the configuration `qsmxt run` would take, which it holds
/// ([`Plan::config`]), with what was changed ([`Plan::adjustments`]).
pub fn plan(config: &PipelineConfig, facts: &ScanFacts) -> Plan {
    plan_for(config, facts, &MemoryProfile::NATIVE)
}

/// [`plan`], with the memory figures for `profile`'s host and store (qsmbly:
/// [`MemoryProfile::browser`]). Where the host has a limit and a step's estimate exceeds it, the
/// plan names the step ([`Plan::over_budget`]) and warns of it in [`Plan::check`].
pub fn plan_for(config: &PipelineConfig, facts: &ScanFacts, profile: &MemoryProfile) -> Plan {
    let (normalised, adjustments) = config.normalised_for(facts);
    let config = &normalised;
    let p = &config.pipeline;
    let mut notes = Vec::new();
    // Two-pass derives its reliable mask from a mask recipe, so a supplied mask rules it out: a
    // mask read off disk has no recipe to leave unfilled, and two-pass would reconstruct twice
    // from the same mask and combine a map with itself. Without one found, the mask is computed
    // and two-pass is fine.
    let supplied_mask = config.masking.custom_mask_tool.is_some() && facts.custom_mask;
    let two_pass = p.do_qsm && config.masking.two_pass && !supplied_mask;
    if p.do_qsm && config.masking.two_pass && supplied_mask {
        notes.push(format!(
            "Ignoring two-pass artefact reduction: the mask is supplied (--use-custom-masks {}), \
             so there is no recipe to derive a reliable-phase mask from",
            config.masking.custom_mask_tool.as_deref().unwrap_or_default()));
    }
    if p.do_qsm && config.qsm.per_echo && facts.n_echoes == 1 {
        notes.push("A per-echo QSM of a single echo is the one QSM: the scan has one echo".to_string());
    }
    // Switched on for a scan it cannot correct, it is left out with a warning in the check.
    let motion_corrected = config.motion_correction.enabled
        && requirements::motion_correction_note(facts, config).is_none();

    let mut plan = Plan {
        steps: planned_steps(config, facts, supplied_mask, two_pass),
        models: Vec::new(),
        peak_memory_bytes: 0,
        peak_memory_step: None,
        memory_profile: *profile,
        memory_budget_bytes: profile.budget_bytes(),
        over_budget: None,
        check: requirements::scan_check(facts, config),
        notes,
        adjustments,
        config: config.clone(),
        two_pass,
        motion_corrected,
        homogeneity: Default::default(),
        n_echoes: facts.n_echoes,
    };
    // The steps nothing reads or publishes go first, so the inhomogeneity correction is planned
    // only for what the remaining steps ask of it.
    fill_details(&mut plan, config, facts);
    drop_sourced(&mut plan, config, facts);
    prune(&mut plan, config, facts);
    // The inhomogeneity correction, for what the planned steps ask of it, before the first of them.
    let has = |stage: Stage| plan.steps.iter().any(|s| s.stage == stage);
    let homogeneity = crate::stages::magnitude::targets(config, facts, has, motion_corrected, supplied_mask);
    if !homogeneity.is_empty() {
        let at = plan.steps.iter().rposition(|s| s.stage.makes_echoes())
            .map_or(1, |i| i + 1);
        plan.steps.insert(at, Step::new(Stage::InhomogeneityCorrection, vec![]));
        plan.homogeneity = homogeneity;
        fill_details(&mut plan, config, facts);
        prune(&mut plan, config, facts);
    }
    for id in plan.steps.iter().flat_map(|s| s.models.iter()) {
        if !plan.models.contains(id) {
            plan.models.push(id);
        }
    }
    estimate_memory(&mut plan, facts, profile);
    plan
}

/// The steps `config` runs on the scan `facts` describes, in run order, before the
/// inhomogeneity correction is placed among them.
fn planned_steps(config: &PipelineConfig, facts: &ScanFacts, supplied_mask: bool, two_pass: bool) -> Vec<Step> {
    let p = &config.pipeline;
    let wanted = |o: Output| requirements::wanted(facts, config, o);
    let relaxometry = wanted(Output::T2star) || wanted(Output::R2star);
    let needs_mask = p.do_qsm || p.do_swi || p.do_smwi || relaxometry
        || p.do_r2map || p.do_r2primemap || p.do_chi_separation;
    let needs_phase = needs_mask || p.do_qsm || p.do_segmentation || p.do_analysis;

    let mut steps = vec![Step::new(Stage::Load, vec![])];
    let mut add = |stage: Stage, models: Vec<&'static str>| steps.push(Step::new(stage, models));
    if needs_phase {
        // In the order the maths needs: real and imaginary parts give phase in radians; uncombined
        // coils are combined from phase in radians; the Tukey window works on the complex image
        // the phase in radians and the magnitude make, on the acquired grid; the resampling last.
        if facts.real_imaginary && facts.n_coils <= 1 {
            add(Stage::ComplexToMagPhase, vec![]);
        } else if facts.phase_in_radians != Some(true) {
            add(Stage::ScalePhase, vec![]);
        }
        if facts.n_coils > 1 {
            add(Stage::CoilCombination, vec![]);
        }
        // On the acquired grid, after the echoes are made and before resampling.
        if p.tukey_window > 0.0 {
            add(Stage::TukeyWindow, vec![]);
        }
        if crate::scan::can_resample(facts, config) {
            add(Stage::ResampleAxial, vec![]);
        }
        // Planned whenever there is a magnitude; [`prune`] drops it unless it is published
        // (`pipeline.do_magnitude`) or a later step reads it.
        if facts.has_magnitude {
            add(Stage::Magnitude, vec![]);
        }
        if needs_mask {
            let models = if supplied_mask {
                vec![]
            } else {
                crate::stages::mask::model_ids(&config.masking.sections, config)
            };
            add(Stage::Mask(Pass::Main), models);
            add(Stage::Motion, vec![]);
        }
        if wanted(Output::Swi) {
            add(Stage::Swi, vec![]);
        }
        // Before reconstruction: a region reference is measured on the parcellation.
        if wanted(Output::Segmentation) {
            let models = if facts.custom_dseg { vec![] } else {
                model(config.segmentation.version.weights_id()).into_iter().collect()
            };
            add(Stage::Segmentation, models);
        }
        if relaxometry {
            add(Stage::Relaxometry, vec![]);
        }
        if p.do_r2map || p.do_r2primemap {
            let predicts = p.do_r2primemap && may_predict_r2prime(facts, config);
            add(Stage::R2, if predicts { model("r2primenet").into_iter().collect() } else { vec![] });
        }
        if p.do_qsm {
            // The field map is computed once, on the brain mask, and shared by both passes.
            if field_mapping_runs(config, facts.n_echoes) {
                add(Stage::FieldMap, vec![]);
            }
            for step in reconstruction(config, Pass::Main) {
                add(step.stage, step.models);
            }
            if two_pass {
                let sections = config.masking.resolved_two_pass_sections();
                add(Stage::Mask(Pass::Reliable), crate::stages::mask::model_ids(&sections, config));
                for step in reconstruction(config, Pass::Reliable) {
                    add(step.stage, step.models);
                }
                add(Stage::TwoPassCombination, vec![]);
                add(Stage::SinglePassReference, vec![]);
            }
            add(Stage::Reference, vec![]);
        }
        // After referencing: SMWI weights by the final, referenced map.
        if wanted(Output::Smwi) {
            add(Stage::Smwi, vec![]);
        }
        if p.do_chi_separation {
            let mut models: Vec<&'static str> = model(&config.separation.algorithm.to_string()).into_iter().collect();
            // χ-sepnet's toolbox route makes its QSM channel with QSMnetME, and its R2' from R2*
            // with R2PRIMEnet unless it is given one. A supplied R2' it is always given. Whether
            // R2' is measured is decided at run time (a MESE can prove unusable when it is read),
            // so otherwise the weights are fetched with it.
            if config.separation.algorithm == crate::SeparationAlgorithm::ChiSepNet
                && config.separation.chi_sepnet.route == crate::ChiSepNetRoute::Toolbox
            {
                models.push("qsmnetme");
                if !(config.separation.custom_r2prime_tool.is_some() && facts.custom_r2prime) {
                    models.push("r2primenet");
                }
            }
            add(Stage::ChiSeparation, models);
        }
        // Last of the map-producing stages: it summarises every map the run made.
        if p.do_analysis {
            add(Stage::Analysis, vec![]);
        }
        add(Stage::OutputSpace, vec![]);
    }
    steps
}

/// Fill in what each step runs, reads and writes ([`crate::pipeline_graph::step_details`]).
fn fill_details(plan: &mut Plan, config: &PipelineConfig, facts: &ScanFacts) {
    let details = crate::pipeline_graph::step_details(plan, config, facts, None);
    for (step, d) in plan.steps.iter_mut().zip(details) {
        (step.algorithm, step.algorithm_label, step.reads, step.outputs) = (d.algorithm, d.algorithm_label, d.reads, d.writes);
    }
}

/// Drop every step that makes something the run takes from another results set
/// ([`ScanFacts::sourced`]): the load step writes it instead ([`crate::compose`]).
fn drop_sourced(plan: &mut Plan, config: &PipelineConfig, facts: &ScanFacts) {
    if facts.sourced.is_empty() {
        return;
    }
    let before = plan.steps.len();
    plan.steps.retain(|s| matches!(s.stage, Stage::Load | Stage::OutputSpace)
        || !s.outputs.iter().any(|o| facts.sourced.contains(o)));
    if plan.steps.len() != before {
        fill_details(plan, config, facts);
    }
}

/// Drop every step whose outputs no later step reads and the run does not publish
/// ([`Item::published_in`]), working back from the last step so a step read only by a dropped
/// one goes too. Loading, the return to the acquired grid, and a step that writes
/// nothing (motion correction when it is off, which forgets an earlier run's output) stay.
fn prune(plan: &mut Plan, config: &PipelineConfig, facts: &ScanFacts) {
    let mut read: Vec<Item> = Vec::new();
    let mut keep = vec![true; plan.steps.len()];
    for (i, step) in plan.steps.iter().enumerate().rev() {
        let used = matches!(step.stage, Stage::Load | Stage::OutputSpace) || step.outputs.is_empty()
            || step.outputs.iter().any(|o| read.contains(o) || o.published_in(config));
        keep[i] = used;
        if used {
            read.extend(step.reads.iter().copied());
        }
    }
    if keep.iter().all(|&k| k) {
        return;
    }
    let mut k = keep.into_iter();
    plan.steps.retain(|_| k.next().unwrap_or(true));
    fill_details(plan, config, facts);
}

/// Fill in the plan's memory figures, and warn of the first step that exceeds the host's budget.
fn estimate_memory(plan: &mut Plan, facts: &ScanFacts, profile: &MemoryProfile) {
    let estimate = crate::memory::estimate(plan, facts, profile);
    for (step, bytes) in plan.steps.iter_mut().zip(&estimate.steps) {
        step.memory_bytes = *bytes;
    }
    plan.peak_memory_bytes = estimate.peak_bytes;
    plan.peak_memory_step = estimate.peak_step.map(|i| plan.steps[i].name.clone());
    let Some(budget) = plan.memory_budget_bytes else { return };
    let Some(step) = plan.steps.iter().find(|s| s.memory_bytes > budget) else { return };
    let settings = crate::memory::reducing_settings(step, &plan.config);
    let fmt = crate::memory::format_bytes;
    let message = format!("{} is estimated to need {} of memory, more than the {} a browser run has",
                          step.label, fmt(step.memory_bytes), fmt(budget));
    plan.check.warnings.push(message.clone());
    // Not one setting's problem: the whole sentence is the reason, and the settings that bring
    // the step down are listed.
    plan.check.problems.push(requirements::Problem {
        severity: requirements::Severity::Warning, setting: None, implied_by: None,
        settings: settings.clone(), reason: message.clone(), message,
    });
    plan.over_budget = Some(OverBudget { step: step.name.clone(), bytes: step.memory_bytes, budget_bytes: budget, settings });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// [`Stage::ALL`] lists every step once, so [`Stage::from_name`] reads every name back. A new
    /// variant fails the match below until it is listed.
    #[test]
    fn every_stage_is_listed_once() {
        let passes = |s: Stage| match s {
            Stage::Load | Stage::ComplexToMagPhase | Stage::ScalePhase | Stage::CoilCombination | Stage::TukeyWindow
            | Stage::ResampleAxial | Stage::InhomogeneityCorrection | Stage::Magnitude | Stage::Motion | Stage::Swi | Stage::Segmentation | Stage::Relaxometry | Stage::R2
            | Stage::FieldMap | Stage::TwoPassCombination | Stage::Reference | Stage::SinglePassReference | Stage::Smwi
            | Stage::ChiSeparation | Stage::Analysis | Stage::OutputSpace => 1,
            Stage::Mask(_) | Stage::BackgroundRemoval(_) | Stage::Inversion(_) | Stage::Tgv(_) | Stage::Qsmart(_) => 2,
        };
        let mut names: Vec<String> = Stage::ALL.iter().map(Stage::name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), Stage::ALL.len(), "a stage is listed twice");
        // Each one-pass step once and each pass step twice: 21 and 5.
        assert_eq!(Stage::ALL.iter().map(|s| 2 / passes(*s)).sum::<usize>(), 21 * 2 + 5 * 2);
        for s in Stage::ALL {
            assert_eq!(Stage::from_name(&s.name()), Some(s));
        }
    }

    /// A 5-echo, 3 T scan with magnitude: what the example data looks like.
    pub(crate) fn facts() -> ScanFacts {
        ScanFacts {
            dims: (16, 16, 8),
            voxel_size: None,
            affine: None,
            n_echoes: 5,
            echo_times: vec![0.004, 0.008, 0.012, 0.016, 0.020],
            echo_numbers: Vec::new(),
            has_magnitude: true,
            magnitude_unused: None,
            n_coils: 1,
            real_imaginary: false,
            field_strength: 3.0,
            nominal_field_strength: None,
            imaging_frequency: None,
            b0_dir: None,
            mese_echo_times: None,
            custom_mask: false, custom_dseg: false, custom_qsm: false, custom_r2: false,
            custom_r2prime: false, sourced: Vec::new(),
            manufacturer: None,
            readout_polarity: None,
            phase_in_radians: None,
        }
    }

    fn names(plan: &Plan) -> Vec<String> {
        plan.steps.iter().map(|s| s.stage.name()).collect()
    }

    /// A per-echo QSM takes the same steps, each over every echo, and writes each echo's maps;
    /// on one echo it is that echo's QSM, with a note.
    #[test]
    fn a_per_echo_qsm_takes_the_same_steps_over_each_echo() {
        let mut config = PipelineConfig::default();
        config.qsm.per_echo = true;
        let p = plan(&config, &facts());
        assert_eq!(names(&p), names(&plan(&PipelineConfig::default(), &facts())));
        let outputs = |name: &str| p.steps.iter().find(|s| s.name == name).unwrap().outputs.clone();
        assert_eq!(outputs("unwrap"), (1..=5).map(Item::EchoField).collect::<Vec<_>>());
        assert_eq!(outputs("invert"), (1..=5).map(Item::EchoRawChi).collect::<Vec<_>>());
        assert!(outputs("reference").contains(&Item::EchoChi(5)) && outputs("reference").contains(&Item::Chi));
        assert!(p.notes.is_empty() && p.check.errors.is_empty(), "{:?} {:?}", p.notes, p.check.errors);
        let mut one = facts();
        one.n_echoes = 1;
        one.echo_times.truncate(1);
        let p = plan(&config, &one);
        assert_eq!(p.notes.len(), 1, "{:?}", p.notes);
        assert!(!p.steps.iter().any(|s| s.outputs.contains(&Item::EchoChi(1))));
    }

    /// The inhomogeneity correction is one step, run for what reads it: the echoes the mask
    /// reads, every echo for the combined magnitude, QSMART's vessel magnitude. The combined
    /// magnitude is made when it is published or read; a step nothing reads or publishes is not
    /// planned.
    #[test]
    fn the_correction_is_planned_for_what_reads_it() {
        use crate::stages::magnitude::Targets;
        let f = facts();
        let mut published = PipelineConfig::default();
        published.pipeline.do_magnitude = true;
        let qsmart = crate::pipelines::target(&published, "qsmart",
                                              &crate::schema::ViewFacts::of_example(&f)).unwrap();
        // QSMART with the magnitude published: N4 on echo 1 for its first-echo mask, every echo
        // for the published magnitude, and the echo mean for vessel detection, all in one step
        // before the mask.
        let p = plan(&qsmart, &f);
        assert_eq!(p.homogeneity, Targets { echoes: vec![1, 2, 3, 4, 5], vessel: true });
        assert_eq!(names(&p)[..5], ["load", "scale_phase", "inhomog", "magnitude", "mask"]);
        let qsmart_step = p.steps.iter().find(|s| s.stage == Stage::Qsmart(Pass::Main)).unwrap();
        assert!(qsmart_step.reads.contains(&Item::VesselMagnitude), "{:?}", qsmart_step.reads);
        let mask = p.steps.iter().find(|s| s.stage == Stage::Mask(Pass::Main)).unwrap();
        assert!(mask.reads.contains(&Item::HomogeneousMagnitude(1)) && !mask.reads.contains(&Item::HomogeneousMagnitude(2)),
                "{:?}", mask.reads);
        // Without the magnitude output, only echo 1 and the vessel magnitude; no combined magnitude.
        let mut no_mag = qsmart.clone();
        no_mag.pipeline.do_magnitude = false;
        let p = plan(&no_mag, &f);
        assert_eq!(p.homogeneity, Targets { echoes: vec![1], vessel: true });
        assert!(!p.has(Stage::Magnitude));

        // The defaults: phase quality reads every echo.
        let mut c = PipelineConfig::default();
        assert_eq!(plan(&c, &f).homogeneity.echoes, vec![1, 2, 3, 4, 5]);
        // Nothing corrected and nothing published: neither step.
        c.masking.inhomogeneity_correction = false;
        let p = plan(&c, &f);
        assert!(!p.has(Stage::InhomogeneityCorrection) && !p.has(Stage::Magnitude), "{:?}", names(&p));
        // SMWI reads the combined magnitude: made, but not published.
        c.pipeline.do_smwi = true;
        let p = plan(&c, &f);
        assert!(p.has(Stage::Magnitude));
        assert!(!Item::CombinedMagnitude.published_in(&p.config));
        // A scan without magnitude: neither.
        let mut phase_only = facts();
        phase_only.has_magnitude = false;
        let p = plan(&published, &phase_only);
        assert!(!p.has(Stage::InhomogeneityCorrection) && !p.has(Stage::Magnitude));
    }

    /// A step nothing reads and the run does not publish is not planned. In the MEDI toolbox
    /// pipeline nothing reads the combined magnitude (BET masks the magnitude as acquired, and
    /// the field fit and MEDI weight by every echo's), so it is made only as a published output;
    /// with the magnitude output off there is no step, and a step that reads it brings it back.
    #[test]
    fn the_combined_magnitude_is_planned_only_when_read_or_published() {
        let f = facts();
        let mut published = PipelineConfig::default();
        published.pipeline.do_magnitude = true;
        let medi = crate::pipelines::target(&published, "medi-toolbox",
                                            &crate::schema::ViewFacts::of_example(&f)).unwrap();
        // The return to the acquired grid reads what is published, not what is made of it.
        let reads_it = |p: &Plan| p.steps.iter()
            .filter(|s| s.stage != Stage::OutputSpace && s.reads.contains(&Item::CombinedMagnitude))
            .map(|s| s.stage.name()).collect::<Vec<_>>();
        let graph_has_it = |p: &Plan| crate::pipeline_graph::pipeline_graph(p, &p.config, &f, None)
            .node("magnitude").is_some();

        // Published: planned, and drawn as an output although nothing reads it.
        let p = plan(&medi, &f);
        assert!(p.has(Stage::Magnitude) && reads_it(&p).is_empty(), "{:?}", reads_it(&p));
        let g = crate::pipeline_graph::pipeline_graph(&p, &p.config, &f, None);
        assert_eq!(g.node("magnitude").unwrap().publishes, ["CombinedMagnitude"]);

        // Not published (the default) and not read: no step, in the plan or its graph.
        let unpublished = crate::pipelines::target(&PipelineConfig::default(), "medi-toolbox",
                                                   &crate::schema::ViewFacts::of_example(&f)).unwrap();
        assert!(!unpublished.pipeline.do_magnitude);
        let published = names(&plan(&medi, &f));
        let p = plan(&unpublished, &f);
        assert_eq!(names(&p), published.iter().filter(|n| *n != "magnitude").cloned().collect::<Vec<_>>());
        assert!(!p.steps.iter().any(|s| s.outputs.contains(&Item::CombinedMagnitude)));
        assert!(!graph_has_it(&p));

        // A step that reads it brings it back, unpublished.
        type Edit = fn(&mut PipelineConfig);
        let readers: [(Edit, &str); 4] = [
            (|c| c.pipeline.do_smwi = true, "smwi"),
            (|c| c.pipeline.do_segmentation = true, "segmentation"),
            (|c| c.inversion.algorithm = QsmAlgorithm::Nltv, "invert"),
            (|c| { c.inversion.algorithm = QsmAlgorithm::Qsmart;
                   c.inversion.qsmart.vessel_magnitude = QsmartVesselMagnitude::Combined; }, "qsmart"),
        ];
        for (edit, reader) in readers {
            let mut c = unpublished.clone();
            edit(&mut c);
            let p = plan(&c, &f);
            assert!(p.has(Stage::Magnitude) && graph_has_it(&p), "{reader}: {:?}", names(&p));
            assert_eq!(reads_it(&p), [reader], "{reader}");
            assert!(!Item::CombinedMagnitude.published_in(&p.config), "{reader}");
        }
    }

    #[test]
    fn the_default_run_maps_the_field_removes_the_background_and_inverts() {
        let plan = plan(&PipelineConfig::default(), &facts());
        assert_eq!(names(&plan), ["load", "scale_phase", "inhomog", "mask", "motion", "unwrap",
                                  "bgremove", "invert", "reference", "output_space"]);
        assert!(plan.models.is_empty(), "the defaults are classical: {:?}", plan.models);
        assert!(plan.check.errors.is_empty() && plan.check.warnings.is_empty());
        assert!(plan.peak_memory_bytes > 0);
        assert!(!plan.two_pass && !plan.motion_corrected);
    }

    /// The Tukey window is planned only when it is on, and the resampling to an axial grid only
    /// where the configuration can resample the scan, both after phase scaling and before
    /// anything reads the echoes.
    #[test]
    fn the_phase_steps_are_planned_where_they_apply() {
        let phase_steps = |c: &PipelineConfig, f: &ScanFacts| names(&plan(c, f))[1..].iter()
            .take_while(|n| *n != "inhomog" && *n != "magnitude").cloned().collect::<Vec<_>>();
        let mut c = PipelineConfig::default();
        assert_eq!(phase_steps(&c, &facts()), ["scale_phase"]);
        c.pipeline.tukey_window = 0.2;
        assert_eq!(phase_steps(&c, &facts()), ["scale_phase", "tukey_window"]);
        c.pipeline.axial_resampling = true;
        assert_eq!(phase_steps(&c, &facts()), ["scale_phase", "tukey_window", "resample_axial"]);
        c.pipeline.tukey_window = 0.0;
        assert_eq!(phase_steps(&c, &facts()), ["scale_phase", "resample_axial"]);
        // A sidecar's B0 direction is used instead of resampling.
        let mut with_b0 = facts();
        with_b0.b0_dir = Some((0.0, 0.1, 0.99));
        assert_eq!(phase_steps(&c, &with_b0), ["scale_phase"]);
        // An inversion that only understands axial data may need it, whatever the setting.
        let mut c = PipelineConfig::default();
        c.inversion.algorithm = QsmAlgorithm::Xqsm;
        assert_eq!(phase_steps(&c, &with_b0), ["scale_phase"], "xQSM on a B0-aligned grid");
        c.inversion.dl_b0_aligned = crate::config::DlB0Aligned::Off;
        assert_eq!(phase_steps(&c, &with_b0), ["scale_phase", "resample_axial"]);
        // Nothing reads the echoes: no phase steps at all.
        let mut c = PipelineConfig::default();
        c.pipeline.do_qsm = false;
        c.pipeline.tukey_window = 0.2;
        assert!(!plan(&c, &facts()).has(Stage::TukeyWindow));
    }

    /// MEDI runs the background removal it is given: the general default unless another is set.
    #[test]
    fn medi_runs_the_background_removal_it_is_given() {
        use crate::enums::BfAlgorithm;
        let bfr = |c: &PipelineConfig| {
            let p = plan(c, &facts());
            p.steps.iter().find(|s| s.name == "bgremove").and_then(|s| s.algorithm.clone())
        };
        let mut config = PipelineConfig::default();
        config.inversion.algorithm = QsmAlgorithm::Medi;
        assert_eq!(bfr(&config).as_deref(), Some("vsharp"));
        config.bg_removal.algorithm = BfAlgorithm::Pdf;
        assert_eq!(bfr(&config).as_deref(), Some("pdf"));
        config.bg_removal.algorithm = BfAlgorithm::Lbv;
        assert_eq!(bfr(&config).as_deref(), Some("lbv"));
        // Other inversions keep the general default.
        assert_eq!(bfr(&PipelineConfig::default()).as_deref(), Some("vsharp"));
    }

    #[test]
    fn two_pass_repeats_the_reconstruction_and_references_both_maps() {
        let mut config = PipelineConfig::default();
        config.masking.two_pass = true;
        config.inversion.algorithm = QsmAlgorithm::Tgv;
        let p = plan(&config, &facts());
        assert_eq!(p.steps[8].stage.label(), "TGV-QSM (reliable pass)");
        assert_eq!(names(&p)[5..], ["unwrap", "tgv", "mask-reliable", "tgv-reliable", "twopass",
                                    "reference-singlepass", "reference", "output_space"]);
        // Every step name is one the invalidation table knows.
        for step in &p.steps {
            let name = step.stage.name();
            let base = name.strip_suffix(crate::cache::RELIABLE_SUFFIX).unwrap_or(&name);
            assert!(crate::graph::downstream_steps(base).is_some() || base == "twopass", "{name}");
        }

        // A supplied mask has no recipe for the reliable pass.
        config.masking.custom_mask_tool = Some("bet".into());
        let mut f = facts();
        f.custom_mask = true;
        let p = plan(&config, &f);
        assert!(!p.two_pass && !p.has(Stage::Mask(Pass::Reliable)));
        assert_eq!(p.notes.len(), 1, "{:?}", p.notes);
        // ...unless none was found, when the mask is computed after all.
        f.custom_mask = false;
        assert!(plan(&config, &f).two_pass);
    }

    /// A `local` two-pass run (the default) selects its holes inside the main pass's local-field
    /// mask, fills its reliable pass's rim inside it and weighs the merge by the reliable mask:
    /// each step reads those, so a new main-pass field recomputes them. `original` reads as before.
    #[test]
    fn a_local_two_pass_reads_the_main_pass_support() {
        let mut config = PipelineConfig::default();
        config.masking.two_pass = true;
        let reads = |config: &PipelineConfig, stage: Stage| {
            plan(config, &facts()).steps.iter().find(|s| s.stage == stage).unwrap().reads.clone()
        };
        let main_support = Item::LocalFieldMask(Pass::Main);
        assert!(reads(&config, Stage::Mask(Pass::Reliable)).contains(&main_support));
        assert!(reads(&config, Stage::BackgroundRemoval(Pass::Reliable)).contains(&main_support));
        let merge = reads(&config, Stage::TwoPassCombination);
        assert!(merge.contains(&main_support) && merge.contains(&Item::ReliableMask), "{merge:?}");
        config.masking.two_pass_mode = crate::enums::TwoPassMode::Original;
        assert!(!reads(&config, Stage::Mask(Pass::Reliable)).contains(&main_support));
        assert!(!reads(&config, Stage::BackgroundRemoval(Pass::Reliable)).contains(&main_support));
        assert!(!reads(&config, Stage::TwoPassCombination).contains(&main_support));
    }

    #[test]
    fn deep_learning_steps_name_their_models() {
        let mut config = PipelineConfig::default();
        config.bg_removal.algorithm = BfAlgorithm::Iqfm;
        config.inversion.algorithm = QsmAlgorithm::Rts;
        let p = plan(&config, &facts());
        let bfr = p.steps.iter().find(|s| s.stage == Stage::BackgroundRemoval(Pass::Main)).unwrap();
        assert_eq!(bfr.models, ["iqfm"]);
        assert_eq!(p.models, ["iqfm"]);

        config.inversion.algorithm = QsmAlgorithm::Iqsm;
        let p = plan(&config, &facts());
        assert!(!p.has(Stage::BackgroundRemoval(Pass::Main)) && !p.has(Stage::FieldMap));
        assert_eq!(p.models, ["iqsm"]);

        config.inversion.algorithm = QsmAlgorithm::Xqsm;
        config.bg_removal.algorithm = BfAlgorithm::Vsharp;
        config.pipeline.do_segmentation = true;
        let p = plan(&config, &facts());
        assert_eq!(p.models, [config.segmentation.version.weights_id(), "xqsm"],
                   "in the order the run needs them");
    }

    /// A requested output the scan cannot produce is the plan's error, worded as `qsmxt run`
    /// words it; nothing about it reaches the steps.
    #[test]
    fn what_the_data_cannot_produce_is_reported_not_planned() {
        let mut config = PipelineConfig::default();
        config.pipeline.do_swi = true;
        let mut f = facts();
        f.has_magnitude = false;
        let p = plan(&config, &f);
        assert!(!p.has(Stage::Swi) && !p.has(Stage::Magnitude));
        assert_eq!(p.check.errors, ["--do-swi needs magnitude images, and this run has none"]);
        // The same problem as data, naming the setting rather than the flag.
        assert_eq!(p.check.problems, [requirements::Problem {
            severity: requirements::Severity::Error, setting: Some("pipeline.do_swi"), implied_by: None,
            settings: vec!["pipeline.do_swi"],
            reason: "needs magnitude images, and this run has none".into(),
            message: "Compute SWI needs magnitude images, and this run has none".into(),
        }]);
    }

    /// A χ-sepnet patch that isn't a multiple of 16 is an error in the plan, against the setting
    /// its route uses, so a front end refuses it before downloading the weights.
    #[test]
    fn a_bad_chi_sepnet_patch_is_refused_by_the_plan() {
        let mut c = PipelineConfig::default();
        c.pipeline.do_chi_separation = true;
        c.separation.algorithm = crate::enums::SeparationAlgorithm::ChiSepNet;
        let on = |c: &PipelineConfig, path: &str| plan(c, &facts()).check.problems.iter()
            .find(|p| p.setting == Some(path)).map(|p| (p.severity, p.message.clone()));
        c.separation.chi_sepnet.frame_patch = Some([100, 128, 64]);
        let message = "χ-sepnet frame patch D = 100 must be a positive multiple of 16 (four pooling levels)";
        assert_eq!(on(&c, "separation.chi_sepnet.frame_patch"), Some((requirements::Severity::Error, message.to_string())));
        assert!(plan(&c, &facts()).check.errors.iter().any(|e| e == message));

        c.separation.chi_sepnet.frame_patch = Some([128, 128, 64]);
        assert_eq!(on(&c, "separation.chi_sepnet.frame_patch"), None);

        // The network-only route's patch: its own setting, and the toolbox's value is not checked.
        c.separation.chi_sepnet.route = crate::ChiSepNetRoute::Native;
        c.separation.chi_sepnet.frame_patch = Some([100, 128, 64]);
        assert_eq!(on(&c, "separation.chi_sepnet.frame_patch"), None);
        c.separation.chi_sepnet.patch = [128, 120, 64];
        assert_eq!(on(&c, "separation.chi_sepnet.patch").unwrap().0, requirements::Severity::Error);

        // Not asked for, nothing is refused.
        c.pipeline.do_chi_separation = false;
        assert_eq!(on(&c, "separation.chi_sepnet.patch"), None);
    }

    /// R2PRIMEnet is listed wherever the R2 step may run it: R2′ asked for with no R2 to subtract,
    /// or with R2 to come from a MESE that may prove unusable, but not when R2 is supplied or the
    /// strategy only measures.
    #[test]
    fn r2primenet_is_listed_wherever_r2prime_may_be_predicted() {
        let mut config = PipelineConfig::default();
        config.pipeline.do_r2primemap = true;
        let r2_models = |config: &PipelineConfig, f: &ScanFacts| {
            plan(config, f).steps.iter().find(|s| s.stage == Stage::R2).unwrap().models.clone()
        };
        let mut f = facts();
        assert_eq!(r2_models(&config, &f), ["r2primenet"], "no R2 to subtract");
        f.mese_echo_times = Some(vec![0.01, 0.02, 0.03, 0.04]);
        assert_eq!(r2_models(&config, &f), ["r2primenet"], "the MESE may yet give no R2");
        config.separation.custom_r2_tool = Some("mine".into());
        f.custom_r2 = true;
        assert!(r2_models(&config, &f).is_empty(), "a supplied R2 is there to subtract");
        config.separation.custom_r2_tool = None;
        config.separation.r2prime_strategy = R2PrimeStrategy::Mese;
        assert!(r2_models(&config, &f).is_empty(), "measured or nothing");
        config.separation.r2prime_strategy = R2PrimeStrategy::Auto;
        f.field_strength = 7.0;
        assert!(r2_models(&config, &f).is_empty(), "not run off its training field strength");
    }

    /// χ-sepnet's toolbox route lists R2PRIMEnet unless it is sure to be given an R2′: a supplied
    /// one, as the run passes it. A named tool whose map was not found supplies nothing.
    #[test]
    fn the_toolbox_route_lists_r2primenet_unless_an_r2prime_is_supplied() {
        let mut config = PipelineConfig::default();
        config.pipeline.do_chi_separation = true;
        config.separation.algorithm = crate::SeparationAlgorithm::ChiSepNet;
        config.separation.chi_sepnet.route = crate::ChiSepNetRoute::Toolbox;
        let models = |config: &PipelineConfig, f: &ScanFacts| {
            plan(config, f).steps.iter().find(|s| s.stage == Stage::ChiSeparation).unwrap().models.clone()
        };
        let mut f = facts();
        assert_eq!(models(&config, &f), ["chi-sepnet", "qsmnetme", "r2primenet"], "nothing supplied");
        f.mese_echo_times = Some(vec![0.01, 0.02, 0.03, 0.04]);
        assert_eq!(models(&config, &f), ["chi-sepnet", "qsmnetme", "r2primenet"], "the MESE may yet give no R2");
        config.separation.custom_r2prime_tool = Some("mine".into());
        assert_eq!(models(&config, &f), ["chi-sepnet", "qsmnetme", "r2primenet"], "named, but not found");
        f.custom_r2prime = true;
        assert_eq!(models(&config, &f), ["chi-sepnet", "qsmnetme"]);
        assert!(!plan(&config, &f).models.contains(&"r2primenet"), "nor does any other step need it");
    }

    /// A configuration as a front end holds it (only the outputs asked for) is planned as `qsmxt
    /// run` plans it: the outputs those need are switched on, the plan says so, and it holds the
    /// configuration it planned. Planning that configuration again plans the same run.
    #[test]
    fn the_outputs_an_output_needs_are_planned_and_said() {
        let step = |p: &Plan, name: &str| p.steps.iter().find(|s| s.name == name).cloned();
        let planned = |edit: fn(&mut PipelineConfig)| {
            let mut c = PipelineConfig::default();
            edit(&mut c);
            let p = plan(&c, &facts());
            let again = plan(&p.config, &facts());
            assert_eq!(again.steps, p.steps, "the plan's own configuration plans the same run");
            assert_eq!(again.config, p.config);
            assert!(again.adjustments.is_empty(), "{:?}", again.adjustments);
            p
        };

        // R2′ alone: R2* is fitted for it and R2′ is written and returned to the acquired grid.
        let p = planned(|c| c.pipeline.do_r2primemap = true);
        assert!(p.has(Stage::Relaxometry), "{:?}", names(&p));
        assert!(step(&p, "r2_r2prime").unwrap().outputs.contains(&Item::R2prime));
        assert!(step(&p, "r2_r2prime").unwrap().reads.contains(&Item::R2star));
        assert!(step(&p, "output_space").unwrap().reads.contains(&Item::R2prime));
        assert!(p.config.pipeline.do_r2starmap && p.config.pipeline.do_r2map);
        assert_eq!(p.adjustments.iter().map(|a| a.setting).collect::<Vec<_>>(),
                   ["pipeline.do_r2starmap", "pipeline.do_r2map"]);

        // The statistics alone: a segmentation to measure them over.
        let p = planned(|c| c.pipeline.do_analysis = true);
        assert!(p.has(Stage::Segmentation) && p.has(Stage::Analysis), "{:?}", names(&p));
        assert_eq!(p.adjustments[0].because, "pipeline.do_analysis");

        // ...and, with QSM off and nothing else to summarise, QSM.
        let p = planned(|c| { c.pipeline.do_qsm = false; c.pipeline.do_analysis = true; });
        assert!(p.has(Stage::Inversion(Pass::Main)) && p.has(Stage::Segmentation), "{:?}", names(&p));

        // SMWI with QSM off: the susceptibility map it weights by is reconstructed.
        let p = planned(|c| { c.pipeline.do_qsm = false; c.pipeline.do_smwi = true; });
        assert!(p.has(Stage::Inversion(Pass::Main)) && p.has(Stage::Reference) && p.has(Stage::Smwi),
                "{:?}", names(&p));
        assert_eq!(p.adjustments[0].setting, "pipeline.do_qsm");

        // χ-separation: the maps its method reads.
        let p = planned(|c| { c.pipeline.do_chi_separation = true; c.separation.algorithm = SeparationAlgorithm::R2starQsm; });
        assert!(p.has(Stage::Relaxometry) && !p.has(Stage::R2), "{:?}", names(&p));
        let p = planned(|c| { c.pipeline.do_chi_separation = true; c.separation.algorithm = SeparationAlgorithm::ChiSepIlsqr; });
        assert!(p.has(Stage::Relaxometry) && p.has(Stage::R2) && p.has(Stage::ChiSeparation), "{:?}", names(&p));
        assert!(step(&p, "chi_separation").unwrap().reads.contains(&Item::R2prime));
        // χ-sep iLSQR and χ-sep MEDI reconstruct their own iLSQR QSM from the local field, as the
        // χ-separation toolbox does: they read the field's mask, not the run's (referenced) QSM.
        let ilsqr = planned(|c| { c.pipeline.do_chi_separation = true; c.separation.algorithm = SeparationAlgorithm::ChiSepIlsqr; });
        let medi = planned(|c| { c.pipeline.do_chi_separation = true; c.separation.algorithm = SeparationAlgorithm::ChiSepMedi; });
        for p in [ilsqr, medi] {
            let reads = &step(&p, "chi_separation").unwrap().reads;
            assert!(reads.contains(&Item::LocalFieldMask(Pass::Main)) && !reads.contains(&Item::Chi), "{reads:?}");
        }

        // A region reference: the segmentation it is measured on, before the reference.
        let p = planned(|c| { c.qsm.reference = QsmReference::Region; c.qsm.reference_region = Some("thalamus".into()); });
        let at = |name: &str| p.steps.iter().position(|s| s.name == name).unwrap();
        assert!(at("segmentation") < at("reference"), "{:?}", names(&p));
        assert_eq!(p.adjustments[0].because, "qsm.reference");
    }

    #[test]
    fn nothing_enabled_loads_the_scan_and_stops() {
        let mut config = PipelineConfig::default();
        config.pipeline.do_qsm = false;
        let p = plan(&config, &facts());
        assert!(!p.processes());
        assert_eq!(names(&p), ["load"]);
    }
    /// χ-sepnet's toolbox route with nothing to measure from runs no R2 step, whose memory leaves
    /// the plan, and still fetches R2PRIMEnet; its step's own estimate covers the route's networks.
    #[test]
    fn the_toolbox_route_plans_no_r2_step_of_its_own() {
        let mut config = PipelineConfig::default();
        config.pipeline.do_chi_separation = true;
        config.separation.algorithm = crate::SeparationAlgorithm::ChiSepNet;
        let chi_sep_bytes = |p: &Plan| p.steps.iter().find(|s| s.stage == Stage::ChiSeparation).unwrap().memory_bytes;

        let route = plan(&config, &facts());
        assert!(!route.has(Stage::R2), "{:?}", names(&route));
        assert!(route.has(Stage::Relaxometry), "{:?}", names(&route));
        assert_eq!(route.models.iter().filter(|m| **m == "r2primenet").count(), 1, "{:?}", route.models);
        assert!(!route.config.pipeline.do_r2primemap && !route.adjustments.iter().any(|a| a.setting == "pipeline.do_r2primemap"));

        let mut asked = config.clone();
        asked.pipeline.do_r2primemap = true;
        let asked = plan(&asked, &facts());
        assert_eq!(asked.steps.iter().find(|s| s.stage == Stage::R2).unwrap().models, ["r2primenet"]);
        assert_eq!(chi_sep_bytes(&asked), chi_sep_bytes(&route), "the route's own networks either way");
    }
}
