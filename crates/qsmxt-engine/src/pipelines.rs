//! Pipelines to start from: QSMxT's defaults and the original toolboxes' pipelines
//! (`qsm_core::pipeline::reference_pipelines`), in QSMxT's settings.
//!
//! A front end lists [`pipelines`]; choosing one ([`choose`]) sets the stages it covers to it, and
//! [`changes`] says beforehand what that changes. [`status`] says which pipeline a config follows
//! and where it departs from it. Every front end gets the same answers from here: the TUI's
//! Pipeline tab, qsmbly, and `qsmxt run --pipeline`.
//!
//! - **A toolbox pipeline is QSM.rs's**: its starting choices, then every original authors'
//!   setting (`reference` rule) those choices trigger, followed through ([`target`]). QSMxT adds
//!   no settings of its own to a pipeline.
//! - **Every pipeline starts from QSMxT's defaults** ([`STAGES`]): every reconstruction setting
//!   (preprocessing, QSM, χ-separation) goes back to its default before the pipeline's settings
//!   apply, whichever stages the pipeline itself sets, so nothing carries over from a pipeline
//!   chosen before (DECOMPOSE under the MEDI toolbox's name) or from a value changed earlier
//!   (MEDI's λ). The Input page, the Outputs tab and the execution settings stay as they are.
//! - **Reasoned recommendations are not part of a pipeline**, unless the authors ran them
//!   (QSM.rs's `ReferencePipeline::reasoned`: QSMART's Laplacian unwrapping, echo fit and
//!   unreduced mask). A pipeline is what the authors ran; a recommendation its choices trigger
//!   (PDF's measured iteration count) is still offered by [`crate::recommendations`] as usual.
//! - **Nothing changes unasked.** [`changes`] lists every change before [`choose`] makes them.
//! - **The chosen pipeline is remembered** in [`PipelineConfig::reference_pipeline`], a label
//!   that changes nothing a run computes: the status of a config that departs from it names it
//!   ("MEDI toolbox, 1 departure") as long as its choices still hold. Without a label, a config
//!   that matches a pipeline exactly follows it; any other is custom.
//! - **The command line** of a config that follows a pipeline is `--pipeline <id>` plus the flags
//!   it departs by ([`crate::command`]).
//! - **A pipeline that cannot run on a config is not offered** ([`unavailable`]): HEIDI's while
//!   orientations are grouped (decision 194). A front end shows it greyed out with the reason, and
//!   [`choose`] refuses it with that reason. Grouping switched on after choosing it is refused by
//!   the run's checks instead (`requirements::heidi_problem`).

use serde::Serialize;
use serde_json::Value;

use qsm_core::pipeline::reference_pipelines::{ReferencePipeline, REFERENCE_PIPELINES};

use crate::config::PipelineConfig;
use crate::recommendations::{self as rec, Facts, Strength};
use crate::schema::{self, Section, ViewFacts};

/// The id of QSMxT's own defaults, listed first.
pub const QSMXT_DEFAULTS: &str = "qsmxt-defaults";

/// The reconstruction stages: every one goes back to QSMxT's defaults when a pipeline is chosen,
/// before the pipeline's own settings apply. The Input page and the Outputs tab are not among
/// them.
pub const STAGES: [Section; 9] = [
    Section::Geometry, Section::Masking, Section::Motion, Section::FieldMap, Section::Background,
    Section::Inversion, Section::MultiOrientation, Section::Reference, Section::Separation,
];

/// A pipeline a front end lists.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pipeline {
    pub id: &'static str,
    /// "MEDI toolbox".
    pub name: &'static str,
    /// The toolbox and version the pipeline is taken from ("MEDI toolbox 2024.11.26"); none for
    /// QSMxT's defaults.
    pub toolbox: Option<&'static str>,
    /// Where the pipeline is written down.
    pub source: Option<&'static str>,
    /// A known gap between it and the toolbox's own pipeline, as a front end shows it with the
    /// pipeline's details (QSM.rs's [`ReferencePipeline::note`]).
    pub note: Option<&'static str>,
}

impl Pipeline {
    fn defaults() -> Self {
        Pipeline { id: QSMXT_DEFAULTS, name: "QSMxT defaults", toolbox: None, source: None, note: None }
    }

    fn of(p: &'static ReferencePipeline) -> Self {
        Pipeline { id: p.id, name: p.name, toolbox: Some(p.toolbox), source: Some(p.source), note: p.note }
    }

    /// Whether this is one of the original toolboxes' pipelines (not QSMxT's defaults).
    pub fn is_toolbox(&self) -> bool {
        self.id != QSMXT_DEFAULTS
    }
}

/// Every pipeline, QSMxT's defaults first, then the toolboxes' in QSM.rs's order.
pub fn pipelines() -> Vec<Pipeline> {
    std::iter::once(Pipeline::defaults()).chain(REFERENCE_PIPELINES.iter().map(Pipeline::of)).collect()
}

/// The pipeline with this id.
pub fn pipeline(id: &str) -> Option<Pipeline> {
    pipelines().into_iter().find(|p| p.id == id)
}

/// The id of the pipeline `name` stands for: its id, or its display name ("STI Suite · STAR-QSM"),
/// in any case. A display name's slug is not always the id (`sti-suite-star`), so a front end
/// stores and passes ids, and this reads a name a person typed.
pub fn id_of(name: &str) -> Option<&'static str> {
    let name = name.trim();
    pipelines().into_iter().find(|p| p.id.eq_ignore_ascii_case(name) || p.name.to_lowercase() == name.to_lowercase())
        .map(|p| p.id)
}

/// The ids of every pipeline, for a CLI's choices.
pub fn ids() -> Vec<&'static str> {
    pipelines().iter().map(|p| p.id).collect()
}

/// Why the HEIDI package's pipeline is not offered while orientations are grouped, as every front
/// end says it.
pub const HEIDI_MULTI_ORIENTATION: &str = "HEIDI doesn't run on multi-orientation data";

/// Why a pipeline that runs a deep-learning model (UK Biobank's HD-BET mask, χ-sepnet) is not
/// offered by a build without deep learning, as every front end says it.
pub const NEEDS_DEEP_LEARNING: &str = "it runs a deep-learning model, which this build of QSMxT does not include";

/// Why pipeline `id` cannot be chosen for `config`, if it cannot.
///
/// - A pipeline that runs a deep-learning model ([`ReferencePipeline::models`]) in a build
///   without them ([`NEEDS_DEEP_LEARNING`]): refused before it is chosen, rather than failing
///   inside a run, and never quietly run with another method.
/// - A pipeline that turns HEIDI on, while orientations are grouped. HEIDI fills the cone of one
///   orientation's field, and a grouped reconstruction inverts several together (COSMOS, STI), so
///   there is no single field for it to follow; the run refuses it too.
///
/// An unknown id is not unavailable: [`choose`] names the choices.
pub fn unavailable(config: &PipelineConfig, id: &str) -> Option<&'static str> {
    let p = REFERENCE_PIPELINES.iter().find(|p| p.id == id)?;
    if !cfg!(feature = "onnx") && !p.models().is_empty() {
        return Some(NEEDS_DEEP_LEARNING);
    }
    let heidi = p.choose.iter().any(|(path, value)| {
        rec::qsmxt_path(path) == Some("inversion.heidi.enabled") && rec::core_json(value) == Value::Bool(true)
    });
    (heidi && config.multi_orientation.enabled()).then_some(HEIDI_MULTI_ORIENTATION)
}

/// One setting a pipeline sets differently from a config.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    /// The setting's config path.
    pub path: &'static str,
    /// Its display name ("Background removal").
    pub label: &'static str,
    /// The sub-tab it is on.
    pub section: Section,
    /// The config's value, and how it reads ("V-SHARP").
    pub from: Value,
    pub from_text: String,
    /// The pipeline's value, and how it reads ("PDF").
    pub to: Value,
    pub to_text: String,
}

/// A pipeline as it applies to a config: its settings, and the settings the config must reset.
struct Applied {
    config: PipelineConfig,
    /// The stages it covers.
    stages: Vec<Section>,
    /// Settings it sets outside those stages.
    extra: Vec<&'static str>,
}

fn unknown(id: &str) -> String {
    format!("no pipeline {id}: choose one of {}", ids().join(", "))
}

/// The config path and section of a rule setting.
fn section_of(path: &str) -> Option<(&'static str, Section)> {
    schema::setting(path).map(|s| (s.path, s.section))
}

/// The value at `path` in a serialised config (`null` for an unset optional value).
fn json_get(v: &Value, path: &str) -> Value {
    path.split('.').try_fold(v, |v, k| v.get(k)).cloned().unwrap_or(Value::Null)
}

/// `config` with every setting of `stages` back to its default, in one pass over the serialised
/// config ([`schema::set`] serialises the whole config for each setting).
fn reset(config: &mut PipelineConfig, stages: &[Section]) -> Result<(), String> {
    let d = serde_json::to_value(PipelineConfig::default()).map_err(|e| e.to_string())?;
    let mut v = serde_json::to_value(&*config).map_err(|e| e.to_string())?;
    for s in schema::settings().iter().filter(|s| stages.contains(&s.section)) {
        let (parent, key) = s.path.rsplit_once('.').unwrap_or(("", s.path));
        let Some(map) = parent.split('.').filter(|k| !k.is_empty())
            .try_fold(&mut v, |v, k| v.get_mut(k)).and_then(Value::as_object_mut) else { continue };
        match json_get(&d, s.path) {
            // An unset optional value is left out of the serialised config.
            Value::Null => { map.remove(key); }
            x => { map.insert(key.to_string(), x); }
        }
    }
    *config = serde_json::from_value(v).map_err(|e| e.to_string())?;
    Ok(())
}

/// Set a pipeline's choices and follow the reference rules they trigger, and the reasoned rules
/// the authors also ran ([`ReferencePipeline::reasoned`], QSMART's Laplacian unwrapping, echo fit
/// and unreduced mask): each rule whose trigger the pipeline set, on a setting it has not set yet,
/// until nothing changes. Returns the config paths it set, in order.
fn follow(config: &mut PipelineConfig, p: &ReferencePipeline, facts: &Facts) -> Result<Vec<&'static str>, String> {
    let mut set: Vec<&'static str> = Vec::new();
    for (core_path, value) in p.choose {
        rec::set(config, core_path, &rec::core_json(value))?;
        let path = rec::qsmxt_path(core_path).ok_or_else(|| format!("QSMxT has no setting for {core_path}"))?;
        set.push(path);
        // A χ-separation method is chosen with χ-separation on.
        if path == "separation.algorithm" && !config.pipeline.do_chi_separation {
            config.pipeline.do_chi_separation = true;
            set.push("pipeline.do_chi_separation");
        }
    }
    // The rule settings followed so far, by QSM.rs path: several are parts of one QSMxT setting
    // (the mask recipe's generator, input, BET f and erosion are all `masking.sections`), and each
    // is followed on its own.
    let mut followed: Vec<&'static str> = Vec::new();
    loop {
        let view = rec::reference_values(config, facts);
        let next: Vec<_> = view.iter()
            .filter(|r| (r.strength == Strength::Reference || p.reasoned.contains(&r.rule.as_str()))
                && set.contains(&r.trigger.setting.as_str()))
            .filter(|r| rec::core_setting(&r.rule).is_some_and(|c| !followed.contains(&c)))
            .collect();
        let Some(first) = next.first() else { break };
        // One setting at a time, the first rule on it in QSM.rs's order: what it sets can change
        // which rules apply next.
        let path = section_of(&first.setting).map(|(p, _)| p).ok_or_else(|| format!("no setting {}", first.setting))?;
        // A pipeline's own settings apply whole, shown or not: not a rule offered on a config.
        if first.departs {
            rec::apply_rule(config, &first.rule, None)?;
        }
        followed.extend(rec::core_setting(&first.rule));
        if !set.contains(&path) {
            set.push(path);
        }
    }
    Ok(set)
}

/// What choosing `id` makes of `config`, on a scan with `facts`: every stage back to its
/// defaults, then the pipeline's settings.
fn applied(config: &PipelineConfig, id: &str, facts: &ViewFacts) -> Result<Applied, String> {
    let facts = Facts::of_view(facts);
    let mut c = config.clone();
    reset(&mut c, &STAGES)?;
    let mut extra: Vec<&'static str> = Vec::new();
    if id != QSMXT_DEFAULTS {
        let p = REFERENCE_PIPELINES.iter().find(|p| p.id == id).ok_or_else(|| unknown(id))?;
        for path in follow(&mut c, p, &facts)? {
            match section_of(path) {
                Some((p, s)) if !STAGES.contains(&s) && !extra.contains(&p) => extra.push(p),
                _ => {}
            }
        }
    }
    // The toolboxes do not remove a single echo's phase offset: their pipelines turn QSMxT's
    // `auto` off where it could apply (decided 2026-12-18).
    if id != QSMXT_DEFAULTS {
        use crate::enums::BfAlgorithm as B;
        if matches!(c.bg_removal.algorithm, B::Pdf | B::Ismv | B::Lbv) {
            c.bg_removal.offset_order = Some(0);
        }
        if c.inversion.algorithm == crate::enums::QsmAlgorithm::Tfi {
            c.inversion.tfi.offset_order = Some(0);
        }
    }
    // The χ-separation toolbox takes a measured R2′, so its iterative pipelines measure R2′
    // and never predict it (decided 2026-11-10). A scan without one gets QSMxT's offer to
    // predict it instead (`qsmxt.chi-sep-predict-r2prime`, a recommendation), never a silent switch.
    c.separation.r2prime_strategy = if matches!(id, "chi-sep-ilsqr" | "chi-sep-medi") {
        crate::enums::R2PrimeStrategy::Mese
    } else {
        PipelineConfig::default().separation.r2prime_strategy
    };
    if !extra.contains(&"separation.r2prime_strategy") {
        extra.push("separation.r2prime_strategy");
    }
    Ok(Applied { config: c, stages: STAGES.to_vec(), extra })
}

/// The stages choosing `id` resets to the defaults ([`STAGES`]), and the settings outside them
/// it sets: what a front end resets before it sets the [`changes`].
pub fn covers(config: &PipelineConfig, id: &str, facts: &ViewFacts) -> Result<(Vec<Section>, Vec<&'static str>), String> {
    let a = applied(config, id, facts)?;
    Ok((a.stages, a.extra))
}

/// `config` with pipeline `id` chosen, on a scan with `facts`: what [`choose`] sets.
pub fn target(config: &PipelineConfig, id: &str, facts: &ViewFacts) -> Result<PipelineConfig, String> {
    let mut c = applied(config, id, facts)?.config;
    c.reference_pipeline = (id != QSMXT_DEFAULTS).then(|| id.to_string());
    Ok(c)
}

/// How a setting's value reads ("PDF", "BET", "1000").
pub fn value_text(path: &str, value: &Value) -> String {
    if path == "masking.sections" {
        let names: Vec<String> = value.as_array().into_iter().flatten().filter_map(|s| {
            let op: crate::masking::MaskOp = serde_json::from_value(s.get("generator")?.clone()).ok()?;
            schema::mask::step(schema::mask::step_kind(&op)).map(|st| st.name.to_string())
        }).collect();
        if !names.is_empty() {
            return names.join(" + ");
        }
    }
    if let Some(s) = schema::setting(path) {
        if let Some(o) = s.value_type.options().into_iter().find(|o| o.value == *value) {
            return o.name.clone();
        }
    }
    match value {
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        Value::Null => "auto".into(),
        Value::String(s) => s.clone(),
        Value::Array(xs) if !xs.is_empty() && xs.iter().all(|x| Some(x) == xs.first()) => value_text("", &xs[0]),
        Value::Array(xs) => xs.iter().map(|x| value_text("", x)).collect::<Vec<_>>().join(" "),
        other => other.to_string(),
    }
}

/// The settings `a` and `b` differ in, among those `applied` covers, that apply in either.
fn differences(a: &PipelineConfig, b: &PipelineConfig, applied: &Applied, facts: &ViewFacts) -> Vec<Change> {
    let shown = |c: &PipelineConfig| -> std::collections::HashSet<&'static str> {
        schema::settings_view(c, facts).into_iter().filter(|v| v.visible).map(|v| v.path).collect()
    };
    let (shown_a, shown_b) = (shown(a), shown(b));
    let (Ok(va), Ok(vb)) = (serde_json::to_value(a), serde_json::to_value(b)) else { return vec![] };
    schema::settings().iter()
        .filter(|s| applied.stages.contains(&s.section) || applied.extra.contains(&s.path))
        .filter(|s| shown_a.contains(s.path) || shown_b.contains(s.path))
        .filter_map(|s| {
            let (from, to) = (json_get(&va, s.path), json_get(&vb, s.path));
            (from != to).then(|| Change {
                path: s.path, label: s.label, section: s.section,
                from_text: value_text(s.path, &from), to_text: value_text(s.path, &to), from, to,
            })
        })
        .collect()
}

/// What choosing `id` would change in `config`, on a scan with `facts`, in settings order.
pub fn changes(config: &PipelineConfig, id: &str, facts: &ViewFacts) -> Result<Vec<Change>, String> {
    let a = applied(config, id, facts)?;
    Ok(differences(config, &a.config, &a, facts))
}

/// Choose pipeline `id`: set every setting [`changes`] lists, and remember the choice. A pipeline
/// [`unavailable`] for `config` is refused with the reason, and nothing changes.
pub fn choose(config: &mut PipelineConfig, id: &str, facts: &ViewFacts) -> Result<(), String> {
    if let Some(why) = unavailable(config, id) {
        return Err(format!("{} is not available: {why}", pipeline(id).map_or(id, |p| p.name)));
    }
    *config = target(config, id, facts)?;
    Ok(())
}

/// A pipeline chosen before the scan was known (the command line's `--pipeline`), completed on
/// the scan with `facts`: what its reference rules set on this scan that they did not set without
/// one (MEDI's multi-echo choices, the χ-separation toolbox's echo weights and its vendor's Tukey
/// window), on each setting still as the pipeline left it. A setting changed since (a command-line
/// flag after `--pipeline`) is kept. Applying a pipeline resets every reconstruction stage first,
/// so what it sets depends only on the pipeline and the scan, and what it set without a scan can be
/// recomputed here. Returns the completed config and its changes, for the log; nothing for a config
/// that follows no chosen pipeline.
pub fn on_scan(config: &PipelineConfig, facts: &ViewFacts) -> Result<(PipelineConfig, Vec<Change>), String> {
    let Some(id) = config.reference_pipeline.as_deref().filter(|id| chosen(config, id)) else {
        return Ok((config.clone(), vec![]));
    };
    let blind = applied(config, id, &ViewFacts::default())?;
    let seen = applied(config, id, facts)?;
    let mut completed = config.clone();
    let mut done = Vec::new();
    for change in differences(&blind.config, &seen.config, &seen, facts) {
        if schema::get(config, change.path) == schema::get(&blind.config, change.path) {
            schema::set(&mut completed, change.path, change.to.clone())?;
            done.push(change);
        }
    }
    Ok((completed, done))
}

/// Which pipeline a config follows, and where it departs from it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    /// The pipeline, or none: custom.
    pub pipeline: Option<Pipeline>,
    /// Where the config departs from it ([`Change::from`] is the config's value, [`Change::to`]
    /// the pipeline's).
    pub departures: Vec<Change>,
}

impl Status {
    /// How a front end shows it: "MEDI toolbox", "MEDI toolbox · 1 departure", "Custom".
    pub fn text(&self) -> String {
        match (&self.pipeline, self.departures.len()) {
            (None, _) => "Custom".into(),
            (Some(p), 0) => p.name.into(),
            (Some(p), 1) => format!("{} · 1 departure", p.name),
            (Some(p), n) => format!("{} · {n} departures", p.name),
        }
    }
}

/// Whether `config` still makes the choices that start toolbox pipeline `id`.
pub fn chosen(config: &PipelineConfig, id: &str) -> bool {
    let Some(p) = REFERENCE_PIPELINES.iter().find(|p| p.id == id) else { return false };
    let mut probe = config.clone();
    p.choose.iter().all(|(core_path, value)| {
        let Some(path) = rec::qsmxt_path(core_path) else { return false };
        let before = schema::get(config, path);
        rec::set(&mut probe, core_path, &rec::core_json(value)).is_ok() && schema::get(&probe, path) == before
    }) && (!p.choose.iter().any(|(s, _)| *s == "separation.algorithm") || config.pipeline.do_chi_separation)
}

/// Which pipeline `config` follows on a scan with `facts`: the one it remembers while its choices
/// hold, with its departures; else the first that it matches exactly; else none.
pub fn status(config: &PipelineConfig, facts: &ViewFacts) -> Status {
    let follows = |id: &str| -> Option<Status> {
        let a = applied(config, id, facts).ok()?;
        Some(Status { pipeline: pipeline(id), departures: differences(config, &a.config, &a, facts) })
    };
    if let Some(id) = config.reference_pipeline.as_deref().filter(|id| chosen(config, id)) {
        if let Some(s) = follows(id) {
            return s;
        }
    }
    ids().into_iter()
        .filter(|id| *id == QSMXT_DEFAULTS || chosen(config, id))
        .filter_map(follows)
        .find(|s| s.departures.is_empty())
        .unwrap_or(Status { pipeline: None, departures: vec![] })
}

/// The toolbox pipeline `config` was chosen from, for its command line: the one it remembers,
/// while its choices hold. A cheap check, unlike [`status`], so a front end can render the
/// command on every change; a config that matches a pipeline without remembering it is written
/// out in full.
pub fn followed(config: &PipelineConfig, _facts: &ViewFacts) -> Option<&'static str> {
    let id = config.reference_pipeline.as_deref().filter(|id| chosen(config, id))?;
    REFERENCE_PIPELINES.iter().find(|p| p.id == id).map(|p| p.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recommendations::Recommendation;

    /// A pipeline that runs a deep-learning model (χ-sepnet) is refused, with the reason, by a
    /// build without deep learning, and offered by one with it. UK Biobank's runs none: HD-BET is
    /// only an option there.
    #[test]
    fn a_deep_learning_pipeline_needs_a_deep_learning_build() {
        let c = PipelineConfig::default();
        let want = (!cfg!(feature = "onnx")).then_some(NEEDS_DEEP_LEARNING);
        assert_eq!(unavailable(&c, "chi-sepnet"), want);
        assert_eq!(unavailable(&c, "uk-biobank"), None);
        assert_eq!(unavailable(&c, "medi-toolbox"), None);
    }

    /// UK Biobank's pipeline masks with its supplied T1 brain mask, cut at 0.6, and the methods
    /// text says χ is in ppm. HD-BET in its place stays an option, which the methods text names.
    #[test]
    fn uk_biobank_masks_with_its_supplied_mask_and_hd_bet_is_an_option() {
        let mut c = PipelineConfig::default();
        choose(&mut c, "uk-biobank", &ViewFacts::default()).unwrap();
        assert_eq!(c.masking.custom_mask_tool.as_deref(), Some("*"));
        assert_eq!(c.masking.supplied_threshold, crate::enums::SuppliedMaskThreshold::AtLeast0_6);
        let text = crate::methods::generate_methods(&c);
        assert!(text.contains("Susceptibility values are in ppm") && !text.contains("In place of"), "{text}");
        c.masking.custom_mask_tool = None;
        c.masking.sections = crate::masking::hd_bet_mask_sections();
        let text = crate::methods::generate_methods(&c);
        assert!(text.contains("In place of the UK Biobank pipeline's brain mask from its T1-weighted images, the HD-BET mask"), "{text}");
    }

    fn facts() -> ViewFacts {
        ViewFacts { num_echoes: Some(4), field_strength: Some(3.0), ..Default::default() }
    }

    #[test]
    fn the_defaults_follow_the_defaults() {
        let s = status(&PipelineConfig::default(), &facts());
        assert_eq!(s.pipeline.map(|p| p.id), Some(QSMXT_DEFAULTS));
        assert!(s.departures.is_empty());
        assert_eq!(pipelines()[0].id, QSMXT_DEFAULTS);
    }

    /// Choosing each pipeline gives a config that follows it with no departures, and choosing it
    /// again changes nothing.
    #[test]
    fn every_pipeline_is_followed_once_chosen() {
        for p in pipelines() {
            let mut c = PipelineConfig::default();
            choose(&mut c, p.id, &facts()).unwrap_or_else(|e| panic!("{}: {e}", p.id));
            let s = status(&c, &facts());
            assert_eq!(s.pipeline.as_ref().map(|x| x.id), Some(p.id), "{}: {}", p.id, s.text());
            assert!(s.departures.is_empty(), "{}: {:?}", p.id, s.departures);
            assert!(changes(&c, p.id, &facts()).unwrap().is_empty(), "{}", p.id);
        }
    }

    /// MEDI's pipeline: the toolbox's mask, field map, unwrapping and background removal, and λ
    /// back to its default.
    #[test]
    fn the_medi_toolbox_pipeline() {
        let mut c = PipelineConfig::default();
        c.inversion.medi.lambda = 500.0;
        let ch = changes(&c, "medi-toolbox", &facts()).unwrap();
        let to = |path: &str| ch.iter().find(|x| x.path == path).map(|x| x.to_text.clone());
        assert_eq!(to("inversion.algorithm").as_deref(), Some("MEDI"), "{ch:#?}");
        assert_eq!(to("bg_removal.algorithm").as_deref(), Some("PDF"));
        assert!(to("masking.sections").is_some_and(|t| t.contains("BET")), "{ch:#?}");
        assert!(to("field_mapping.b0_estimation").is_some());
        assert!(to("field_mapping.unwrapping_algorithm").is_some());
        // λ is not a MEDI setting while iLSQR is chosen, so it is not listed; choosing resets it.
        choose(&mut c, "medi-toolbox", &facts()).unwrap();
        assert_eq!(c.inversion.medi.lambda, PipelineConfig::default().inversion.medi.lambda);
        assert_eq!(c.reference_pipeline.as_deref(), Some("medi-toolbox"));
        // PDF's measured recommendation is not part of it.
        assert_eq!(c.bg_removal.pdf.n_cg, PipelineConfig::default().bg_removal.pdf.n_cg);
        // Nor is the single-echo offset correction: the toolbox pipeline turns `auto` off.
        assert_eq!((c.bg_removal.offset_order, c.inversion.tfi.offset_order), (Some(0), None));
        choose(&mut c, "qsmxt-defaults", &facts()).unwrap();
        assert_eq!((c.bg_removal.offset_order, c.inversion.tfi.offset_order), (None, None));
    }

    /// A departure keeps the pipeline's name while its choices hold; changing a choice makes it
    /// custom.
    #[test]
    fn departures_and_custom() {
        let mut c = PipelineConfig::default();
        choose(&mut c, "medi-toolbox", &facts()).unwrap();
        c.inversion.medi.lambda = 500.0;
        let s = status(&c, &facts());
        assert_eq!(s.text(), "MEDI toolbox · 1 departure");
        assert_eq!(s.departures[0].path, "inversion.medi.lambda");
        c.inversion.algorithm = crate::enums::QsmAlgorithm::Tkd;
        assert_eq!(status(&c, &facts()).text(), "Custom");
        assert_eq!(followed(&c, &facts()), None);
    }

    /// Nothing carries over from a pipeline chosen before: choosing one after another is the same
    /// as choosing it on QSMxT's defaults, and QSMxT's defaults are the defaults.
    #[test]
    fn nothing_carries_over_between_pipelines() {
        let fresh = |id: &str| { let mut c = PipelineConfig::default(); choose(&mut c, id, &facts()).unwrap(); c };
        let ids = ids();
        for order in [ids.clone(), ids.iter().rev().copied().collect()] {
            let mut c = PipelineConfig::default();
            c.inversion.medi.lambda = 500.0;
            for id in order {
                choose(&mut c, id, &facts()).unwrap();
                assert_eq!(serde_json::to_value(&c).unwrap(), serde_json::to_value(fresh(id)).unwrap(), "{id}");
            }
        }
        let mut c = fresh("decompose");
        choose(&mut c, QSMXT_DEFAULTS, &facts()).unwrap();
        assert_eq!(serde_json::to_value(&c).unwrap(), serde_json::to_value(PipelineConfig::default()).unwrap());
    }

    /// QSMART's pipeline masks as `brainmask.m` does (QSM.rs's rules): BET with f = 0.2 on the
    /// N4-corrected first echo, then the threshold at 100, the majority filter and a closing of
    /// radius 2, in that order, and no erosion. Its methods text says so.
    #[test]
    fn the_qsmart_pipeline_masks_as_brainmask_m() {
        use crate::masking::{MaskOp, MaskingInput};
        let mut c = PipelineConfig::default();
        choose(&mut c, "qsmart", &facts()).unwrap();
        let m = &c.masking;
        assert_eq!(m.sections.len(), 1);
        assert_eq!(m.sections[0].input, MaskingInput::MagnitudeFirst);
        assert!(matches!(m.sections[0].generator, MaskOp::Bet { fractional_intensity, .. } if fractional_intensity == 0.2),
                "{:?}", m.sections[0].generator);
        assert_eq!(m.sections[0].refinements,
                   [MaskOp::MinIntensity { value: 100.0 }, MaskOp::Majority, MaskOp::Close { radius: 2 }]);
        assert!(m.inhomogeneity_correction);
        assert_eq!(m.inhomogeneity_method, crate::enums::InhomogeneityMethod::N4);
        assert_eq!(c.bet.orientation, crate::enums::BetOrientation::Fsl);
        // QSMART's recommended group is what its authors ran, so the pipeline follows it too.
        assert_eq!(c.field_mapping.unwrapping_algorithm, crate::enums::UnwrappingAlgorithm::Laplacian);
        assert_eq!(c.field_mapping.b0_estimation, crate::enums::B0Estimation::QsmartEchofit);
        let text = crate::methods::generate_methods(&c);
        assert!(text.contains("removal of voxels with an intensity below 100, a 3×3×3 majority filter"), "{text}");
        assert!(text.contains("morphological closing (radius 2 voxels)"), "{text}");
    }

    /// QSMART hands N4 a file make_nii wrote, so its pipeline gives N4 make_nii's geometry; every
    /// other pipeline keeps the scan's header (QSM.rs's rules). The command line names the
    /// pipeline, not the setting.
    #[test]
    fn n4_runs_on_make_niis_geometry_only_for_qsmart() {
        use crate::enums::N4Geometry;
        for p in pipelines() {
            let mut c = PipelineConfig::default();
            choose(&mut c, p.id, &facts()).unwrap();
            let want = if p.id == "qsmart" { N4Geometry::MakeNii } else { N4Geometry::Scanner };
            assert_eq!(c.masking.n4_geometry, want, "{}", p.id);
        }
        let mut c = PipelineConfig::default();
        choose(&mut c, "qsmart", &facts()).unwrap();
        assert!(!crate::command::generate_command(&c).contains("--n4-geometry"));
    }

    /// The χ-separation toolbox's script finds χ-sep MEDI's CSF mask from its NNLS R2*, so that
    /// pipeline takes nnls; every other configuration keeps ARLO (QSM.rs's rule
    /// chi-sep-medi.csf-r2star-nnls). The command line names the pipeline, not the setting.
    #[test]
    fn chi_sep_medis_csf_r2star_is_the_toolboxs_nnls() {
        use crate::enums::ChiSepCsfR2star;
        for p in pipelines() {
            let mut c = PipelineConfig::default();
            choose(&mut c, p.id, &facts()).unwrap();
            let want = if p.id == "chi-sep-medi" { ChiSepCsfR2star::Nnls } else { ChiSepCsfR2star::Arlo };
            assert_eq!(c.separation.chi_sep_medi.csf_r2star, want, "{}", p.id);
        }
        let mut c = PipelineConfig::default();
        choose(&mut c, "chi-sep-medi", &facts()).unwrap();
        assert!(!crate::command::generate_command(&c).contains("--chi-sep-medi-csf-r2star"));
        let text = crate::methods::generate_methods(&c);
        assert!(text.contains("CSF mask from R2* from a non-negative least-squares"), "{text}");
    }

    /// DECOMPOSE's STAR-QSM runs unpadded, as QSM_star does without 'padsize' (QSM.rs's rule
    /// decompose.star-pad); a STAR-QSM chosen otherwise keeps the GUI's [8 8 20].
    #[test]
    fn decomposes_star_qsm_is_unpadded() {
        let mut c = PipelineConfig::default();
        choose(&mut c, "decompose", &facts()).unwrap();
        assert_eq!(c.inversion.algorithm, crate::enums::QsmAlgorithm::Star);
        assert_eq!(c.inversion.star.pad, [0, 0, 0]);
        assert_eq!(PipelineConfig::default().inversion.star.pad, [8, 8, 20]);
    }

    /// STI Suite's iLSQR pipeline is QSM_GUI's: its threshold of the last echo, the largest
    /// component with every hole filled, PolishMask after V-SHARP, and χ unreferenced (QSM.rs's
    /// rules sti.mask-*, sti.vsharp-polish-mask, sti.reference-none). The command line names the
    /// pipeline, not the settings.
    #[test]
    fn the_sti_suite_ilsqr_pipeline_masks_as_qsm_gui() {
        use crate::masking::{MaskOp, MaskThresholdMethod, MaskingInput};
        let mut c = PipelineConfig::default();
        choose(&mut c, "sti-suite-ilsqr", &facts()).unwrap();
        let m = &c.masking;
        assert_eq!(m.sections.len(), 1);
        assert_eq!(m.sections[0].input, MaskingInput::MagnitudeLast);
        assert_eq!(m.sections[0].generator, MaskOp::Threshold { method: MaskThresholdMethod::StiGui, value: None });
        assert_eq!(m.sections[0].refinements, [MaskOp::LargestComponent, MaskOp::Imfill]);
        assert!(m.refinements.is_empty() && !m.inhomogeneity_correction);
        assert!(c.bg_removal.polish_mask);
        assert_eq!(c.qsm.reference, crate::enums::QsmReference::None);
        let cmd = crate::command::generate_command(&c);
        assert!(!cmd.contains("--bf-polish-mask") && !cmd.contains("sti-gui"), "{cmd}");
        // Not on another pipeline, nor on QSMxT's defaults.
        for id in ["qsmxt-defaults", "medi-toolbox", "qsmart"] {
            let mut c = PipelineConfig::default();
            choose(&mut c, id, &facts()).unwrap();
            assert!(!c.bg_removal.polish_mask, "{id}");
        }
    }

    /// UK Biobank's pipeline (QSM.rs's `uk-biobank`): its phase-reliability mask trimming, which
    /// is what selects it, around STI Suite's functions called with UK Biobank's own arguments
    /// (MRPhaseUnwrap with 64 voxels of padding on the masked phase, TE·exp(−TE/40 ms) echo
    /// weights, V-SHARP, iLSQR with 100 iterations and 64 mm of padding in single precision), with
    /// v1.5's supplied mask, coil combination, phase scaling, field strength and CSF reference (its
    /// region eroded by 1 mm), and
    /// none of the STI GUI's own choices. iLSQR chosen alone is STI Suite's
    /// pipeline, never UK Biobank's. The command line names the pipeline, not the settings.
    #[test]
    fn the_uk_biobank_pipeline_runs_its_own_chain_and_ilsqr_alone_does_not_pick_it() {
        use crate::enums::{B0WeightType, BfAlgorithm, CoilCombination, FieldStrengthSource, LaplacianSolver, PhaseScaling,
                           QsmAlgorithm, QsmReference, ReferenceStatistic, SuppliedMaskThreshold, UnwrappingAlgorithm};
        let mut c = PipelineConfig::default();
        choose(&mut c, "uk-biobank", &facts()).unwrap();
        assert!(c.bg_removal.ukb_mask_trim && !c.bg_removal.polish_mask);
        assert_eq!(c.inversion.algorithm, QsmAlgorithm::Ilsqr);
        assert_eq!((c.inversion.ilsqr.max_iter, c.inversion.ilsqr.pad_mm), (100, 64.0));
        assert_eq!(c.inversion.ilsqr.precision, crate::enums::IlsqrPrecision::Single);
        let fm = &c.field_mapping;
        assert_eq!(fm.unwrapping_algorithm, UnwrappingAlgorithm::Laplacian);
        assert_eq!((fm.laplacian_solver, fm.laplacian_fft_pad, fm.laplacian_unmasked), (LaplacianSolver::Fft, [64; 3], false));
        assert_eq!((fm.b0_weight_type, fm.b0_weight_assumed_t2star_ms), (B0WeightType::AssumedDecay, 40.0));
        assert!(fm.laplacian_keep_outside, "UK Biobank hands V-SHARP the whole volume");
        assert_eq!(c.bg_removal.algorithm, BfAlgorithm::Vsharp);
        // UK Biobank v1.5: its coil combination, fixed 12-bit phase scaling and nominal field, and
        // its released map's mixture-model CSF value on the lateral ventricles.
        assert_eq!((fm.coil_combination, fm.phase_scaling, fm.field_strength_source),
                   (CoilCombination::Ukb, PhaseScaling::Fixed12Bit, FieldStrengthSource::Nominal));
        assert_eq!((c.qsm.reference, c.qsm.reference_region.as_deref(), c.qsm.reference_statistic),
                   (QsmReference::Region, Some("lateral-ventricles"), ReferenceStatistic::MixtureCsf));
        assert_eq!(c.qsm.reference_erosion_mm, 1.0, "UK Biobank erodes its ventricles by a 1 mm sphere");
        // UK Biobank's own mask (its T1 brain mask on the SWI grid) is supplied, cut at 0.6
        // (QSM.rs ukb.mask-supplied, ukb.mask-supplied-threshold), and nothing else of the masking
        // is the pipeline's.
        let mut masking = c.masking.clone();
        assert_eq!((masking.custom_mask_tool.take().as_deref(), masking.supplied_threshold), (Some("*"), SuppliedMaskThreshold::AtLeast0_6));
        masking.supplied_threshold = SuppliedMaskThreshold::default();
        assert_eq!(masking, PipelineConfig::default().masking);
        let cmd = crate::command::generate_command(&c);
        assert!(cmd.contains("--pipeline uk-biobank") && !cmd.contains("--bf-ukb-mask-trim"), "{cmd}");
        assert_eq!(status(&c, &facts()).pipeline.map(|p| p.id), Some("uk-biobank"));
        // STI Suite's iLSQR pipeline, and iLSQR chosen alone, stay STI Suite's.
        let mut sti = PipelineConfig::default();
        choose(&mut sti, "sti-suite-ilsqr", &facts()).unwrap();
        assert!(!sti.bg_removal.ukb_mask_trim && sti.bg_removal.polish_mask);
        let mut ilsqr = PipelineConfig::default();
        ilsqr.inversion.algorithm = QsmAlgorithm::Ilsqr;
        assert!(!ilsqr.bg_removal.ukb_mask_trim);
        assert_ne!(status(&ilsqr, &facts()).pipeline.map(|p| p.id), Some("uk-biobank"));
    }

    /// The HEIDI package's pipeline (qsm_heidi's makefile and def.sh: inversion_lsqr.m, then
    /// inversion_heidi.m on the SHARP-corrected field): LSQR with HEIDI as one step, so QSM.rs
    /// fills the cone of the unmasked LSQR seed on LSQR's grid, as the package does; single pass
    /// (a two-pass combined map would be filled as a masked result); ITK's float denoising; phase
    /// units at the last echo; χ unreferenced.
    #[test]
    fn the_heidi_pipeline_runs_the_packages_chain() {
        use crate::enums::{BfAlgorithm, EchoTimeChoice, QsmAlgorithm, QsmReference};
        let mut c = PipelineConfig::default();
        c.masking.two_pass = true;
        c.inversion.heidi.denoise_reference_itk = false;
        choose(&mut c, "heidi", &facts()).unwrap();
        assert_eq!(c.inversion.algorithm, QsmAlgorithm::Lsqr);
        assert!(c.inversion.heidi.enabled);
        assert!(!c.masking.two_pass);
        assert!(c.inversion.heidi.denoise_reference_itk);
        assert_eq!(c.inversion.heidi.te, EchoTimeChoice::Last);
        assert_eq!(c.bg_removal.algorithm, BfAlgorithm::Sharp);
        assert_eq!(c.qsm.reference, QsmReference::None);
        let cmd = crate::command::generate_command(&c);
        assert!(cmd.contains("--pipeline heidi"), "{cmd}");
    }

    /// The χ-separation toolbox's iterative pipelines keep the toolbox's iLSQR QSM unreferenced
    /// (QSM.rs's rule chi-sep.reference-none).
    #[test]
    fn chi_sep_pipelines_leave_the_qsm_unreferenced() {
        for id in ["chi-sep-ilsqr", "chi-sep-medi"] {
            let mut c = PipelineConfig::default();
            choose(&mut c, id, &facts()).unwrap();
            assert_eq!(c.qsm.reference, crate::enums::QsmReference::None, "{id}");
        }
    }

    /// MEDI's BET.m runs bet2 on the array as stored, and so does the χ-separation toolbox, which
    /// calls it; every other pipeline's BET reads the image as FSL does (QSM.rs's rules).
    #[test]
    fn bet_runs_as_stored_only_for_medis_bet_m() {
        use crate::enums::BetOrientation;
        for p in pipelines() {
            let mut c = PipelineConfig::default();
            choose(&mut c, p.id, &facts()).unwrap();
            let as_stored = ["medi-toolbox", "chi-sep-ilsqr", "chi-sep-medi", "chi-sepnet"].contains(&p.id);
            assert_eq!(c.bet.orientation, if as_stored { BetOrientation::AsStored } else { BetOrientation::Fsl }, "{}", p.id);
            let text = crate::methods::generate_methods(&c);
            assert_eq!(text.contains("in its stored voxel order as MEDI's BET.m runs it"), as_stored, "{}: {text}", p.id);
        }
        // The command line names the pipeline, not the setting it implies.
        let mut c = PipelineConfig::default();
        choose(&mut c, "medi-toolbox", &facts()).unwrap();
        assert!(!crate::command::generate_command(&c).contains("--bet-orientation"));
    }

    /// The χ-separation toolbox runs mritools' `romeo` command line (QSM.rs's rules
    /// `chi-sep.romeo-*`): its pipelines unwrap with romeo3 weights (no phase linearity), from the
    /// first echo as template, without global correction or re-unwrapping of uncertain voxels.
    /// QSMxT's own ROMEO settings differ in the weights (romeo4) and in re-unwrapping uncertain
    /// voxels (ROMEO.jl's 0.5); every other pipeline keeps them, and so does QSMxT's own default
    /// inversion; choosing QSMnetME suggests the command line's weights and its 0
    /// (`qsmnetme.romeo-weights`, `qsmnetme.romeo-no-uncertain-rewrap`).
    #[test]
    fn the_chi_separation_pipelines_unwrap_as_the_romeo_command_line() {
        use crate::config::RomeoConfig;
        let cli = RomeoConfig {
            individual: false, correct_global: false, template: 0, phase_linearity: false,
            temporal_uncertain_unwrapping: 0.0, ..RomeoConfig::default()
        };
        assert_eq!(qsm_core::unwrap::RomeoParams::from(&cli).weights_id(), "romeo3");
        for p in pipelines() {
            let mut c = PipelineConfig::default();
            choose(&mut c, p.id, &facts()).unwrap();
            let toolbox = ["chi-sep-ilsqr", "chi-sep-medi", "chi-sepnet"].contains(&p.id);
            assert_eq!(c.field_mapping.romeo, if toolbox { cli.clone() } else { RomeoConfig::default() }, "{}", p.id);
        }
        // Chosen before the scan is known (`--pipeline`), the multi-echo settings follow on it.
        let mut c = PipelineConfig::default();
        choose(&mut c, "chi-sep-medi", &ViewFacts::default()).unwrap();
        assert!(!c.field_mapping.romeo.individual && !c.field_mapping.romeo.phase_linearity);
        let (done, _) = on_scan(&c, &facts()).unwrap();
        assert_eq!(done.field_mapping.romeo, cli);
        // QSMnetME: the same settings, offered as its authors' and applied when accepted.
        let mut c = PipelineConfig::default();
        c.inversion.algorithm = crate::enums::QsmAlgorithm::Qsmnetme;
        let f = Facts::of_view(&facts());
        let diffs: Vec<_> = rec::reference_values(&c, &f).into_iter()
            .filter(|r| r.rule.starts_with("qsmnetme.romeo-") && r.departs).collect();
        let mut rules: Vec<_> = diffs.iter().map(|r| r.rule.as_str()).collect();
        rules.sort_unstable();
        assert_eq!(rules, ["qsmnetme.romeo-no-uncertain-rewrap", "qsmnetme.romeo-weights"]);
        for r in &diffs {
            rec::apply(&mut c, &r.rule, None, &f).unwrap();
        }
        assert_eq!(c.field_mapping.romeo, cli);
        // From individual mode, the template, the global correction and the re-unwrapping follow.
        let mut c = PipelineConfig::default();
        c.inversion.algorithm = crate::enums::QsmAlgorithm::Qsmnetme;
        c.field_mapping.romeo.individual = true;
        c.field_mapping.romeo.correct_global = true;
        for _ in 0..2 {
            for r in rec::reference_values(&c, &f).into_iter().filter(|r| r.rule.starts_with("qsmnetme.romeo-") && r.departs) {
                rec::apply(&mut c, &r.rule, None, &f).unwrap();
            }
        }
        assert_eq!(c.field_mapping.romeo, cli);
    }

    /// QSMxT re-unwraps uncertain voxels at ROMEO.jl's 0.5 in template mode by default
    /// (qsm-core's `RomeoParams::default()`); the χ-separation and QSMnetME reference rules keep
    /// the `romeo` command line's 0, and individual mode, which has no temporal step, is not
    /// asked about it.
    #[test]
    fn uncertain_voxels_are_re_unwrapped_by_default_except_where_the_rules_keep_it_off() {
        use crate::config::RomeoConfig;
        let d = PipelineConfig::default();
        assert!(!d.field_mapping.romeo.individual, "template mode by default");
        assert_eq!(d.field_mapping.romeo.temporal_uncertain_unwrapping, 0.5);
        assert_eq!(RomeoConfig::default().temporal_uncertain_unwrapping,
                   qsm_core::unwrap::RomeoParams::default().temporal_uncertain_unwrapping);
        assert!(!crate::command::generate_command(&d).contains("--romeo-temporal-uncertain-unwrapping"));
        let f = Facts::of_view(&facts());
        let tuu = |c: &PipelineConfig| rec::reference_values(c, &f).into_iter()
            .filter(|r| r.rule.ends_with(".romeo-no-uncertain-rewrap")).map(|r| (r.rule, r.departs)).collect::<Vec<_>>();
        // QSMxT's own pipeline: no rule asks for 0.
        assert_eq!(tuu(&d), []);
        // The χ-separation toolbox's pipelines set the command line's 0, and their rule holds.
        for id in ["chi-sep-ilsqr", "chi-sep-medi", "chi-sepnet"] {
            let mut c = PipelineConfig::default();
            choose(&mut c, id, &facts()).unwrap();
            assert_eq!(c.field_mapping.romeo.temporal_uncertain_unwrapping, 0.0, "{id}");
            assert!(tuu(&c).iter().all(|(_, departs)| !departs), "{id}: {:?}", tuu(&c));
        }
        // QSMnetME: the default departs from its rule's 0 until it is accepted.
        let mut c = PipelineConfig::default();
        c.inversion.algorithm = crate::enums::QsmAlgorithm::Qsmnetme;
        assert_eq!(tuu(&c), [("qsmnetme.romeo-no-uncertain-rewrap".to_string(), true)]);
        rec::apply(&mut c, "qsmnetme.romeo-no-uncertain-rewrap", None, &f).unwrap();
        assert_eq!(c.field_mapping.romeo.temporal_uncertain_unwrapping, 0.0);
        assert!(crate::command::generate_command(&c).contains("--romeo-temporal-uncertain-unwrapping 0"));
        // Individual mode: the rule does not apply, so nothing departs.
        c.field_mapping.romeo.individual = true;
        c.field_mapping.romeo.temporal_uncertain_unwrapping = 0.5;
        assert!(tuu(&c).iter().all(|(_, departs)| !departs), "{:?}", tuu(&c));
    }

    /// The Outputs tab stays as it is.
    #[test]
    fn other_stages_are_kept() {
        let mut c = PipelineConfig::default();
        c.pipeline.do_swi = true;
        choose(&mut c, "sti-suite-star", &facts()).unwrap();
        assert!(c.pipeline.do_swi);
    }

    /// MEDI's, QSMART's, HEIDI's, STI Suite's and the χ-separation toolbox's iterative pipelines
    /// reference nothing after the inversion, as their toolboxes; UK Biobank's references its
    /// released map to a region (its CSF); the others keep QSMxT's mean. MEDI's methods text says
    /// so.
    #[test]
    fn toolboxes_that_reference_nothing() {
        use crate::enums::QsmReference;
        for p in pipelines() {
            let mut c = PipelineConfig::default();
            choose(&mut c, p.id, &facts()).unwrap();
            let none = ["medi-toolbox", "qsmart", "heidi", "sti-suite-ilsqr", "sti-suite-star", "chi-sep-ilsqr",
                        "chi-sep-medi"].contains(&p.id);
            let want = match p.id {
                "uk-biobank" => QsmReference::Region,
                _ if none => QsmReference::None,
                _ => QsmReference::Mean,
            };
            assert_eq!(c.qsm.reference, want, "{}", p.id);
        }
        let mut c = PipelineConfig::default();
        choose(&mut c, "medi-toolbox", &facts()).unwrap();
        let text = crate::methods::generate_methods(&c);
        assert!(text.contains("No susceptibility referencing was applied") && !text.contains("referenced to the mean"), "{text}");
    }

    /// The χ-separation toolbox's pipelines, with the manufacturer known or not: no departures,
    /// no reference rule departed from (so no "ROMEO differs from iLSQR's reference" in the
    /// methods Note), and the Tukey window by manufacturer: 0.4 but for Philips, the default
    /// when the manufacturer is not known.
    #[test]
    fn chi_sep_pipelines_follow_the_toolbox_without_notes() {
        for (m, tukey) in [(Some("Siemens"), 0.4), (Some("Canon_MEC"), 0.4), (Some("Philips"), 0.0), (None, 0.0)] {
            let f = ViewFacts { manufacturer: m.map(str::to_string), voxel_size: Some([1.0; 3]), ..facts() };
            for id in ["chi-sep-ilsqr", "chi-sep-medi", "chi-sepnet"] {
                let mut c = PipelineConfig::default();
                choose(&mut c, id, &f).unwrap();
                let s = status(&c, &f);
                assert!(s.departures.is_empty(), "{id} {m:?}: {:?}", s.departures);
                let departed: Vec<_> = rec::recommendations(&c, &Facts::of_view(&f)).into_iter()
                    .filter(|r| r.strength == Strength::Reference).map(|r| r.rule).collect();
                assert!(departed.is_empty(), "{id} {m:?}: {departed:?}");
                assert!(crate::recommendations::config_note(&c).differences.is_empty(), "{id} {m:?}");
                assert_eq!(c.pipeline.tukey_window, tukey, "{id} {m:?}");
            }
        }
    }

    /// A pipeline chosen before the scan was read (the command line's `--pipeline`) is completed on
    /// the scan: the χ-separation toolbox on a 4-echo Siemens scan gets its echo weights (assumed
    /// decay, a multi-echo rule) and its Tukey window (0.4, a vendor rule), as choosing it with the
    /// scan known does; a setting changed after the choice is kept; a config that chose no
    /// pipeline is left alone.
    #[test]
    fn a_pipeline_chosen_blind_is_completed_on_the_scan() {
        let scan = ViewFacts { manufacturer: Some("Siemens".into()), voxel_size: Some([1.0; 3]), ..facts() };
        let mut blind = PipelineConfig::default();
        choose(&mut blind, "chi-sep-ilsqr", &ViewFacts::default()).unwrap();
        assert_eq!(blind.pipeline.tukey_window, 0.0);
        let (done, changes) = on_scan(&blind, &scan).unwrap();
        let mut seen = PipelineConfig::default();
        choose(&mut seen, "chi-sep-ilsqr", &scan).unwrap();
        assert_eq!(done.pipeline.tukey_window, 0.4);
        assert_eq!(done.field_mapping.b0_weight_type, seen.field_mapping.b0_weight_type);
        assert_eq!(serde_json::to_value(&done).unwrap(), serde_json::to_value(&seen).unwrap());
        let paths: Vec<_> = changes.iter().map(|c| c.path).collect();
        assert!(paths.contains(&"pipeline.tukey_window") && paths.contains(&"field_mapping.b0_weight_type"), "{paths:?}");

        // `--pipeline chi-sep-ilsqr --tukey-window 0.2`: the flag stands.
        let mut flagged = blind.clone();
        flagged.pipeline.tukey_window = 0.2;
        let (done, _) = on_scan(&flagged, &scan).unwrap();
        assert_eq!((done.pipeline.tukey_window, done.field_mapping.b0_weight_type), (0.2, seen.field_mapping.b0_weight_type));

        let (same, changes) = on_scan(&PipelineConfig::default(), &scan).unwrap();
        assert!(changes.is_empty());
        assert_eq!(serde_json::to_value(&same).unwrap(), serde_json::to_value(PipelineConfig::default()).unwrap());
    }

    /// STI Suite, QSMART and UK Biobank unwrap with Laplacian and remove no phase offsets first
    /// (QSM.rs#484): chosen with a multi-echo scan, or chosen before it and completed on it, as
    /// the command line does, the offsets are left in.
    #[test]
    fn laplacian_toolboxes_remove_no_phase_offsets() {
        for id in ["sti-suite-ilsqr", "sti-suite-star", "qsmart", "uk-biobank"] {
            let mut seen = PipelineConfig::default();
            choose(&mut seen, id, &facts()).unwrap();
            assert!(!seen.field_mapping.phase_offset_removal, "{id}");
            let mut blind = PipelineConfig::default();
            choose(&mut blind, id, &ViewFacts::default()).unwrap();
            let (done, _) = on_scan(&blind, &facts()).unwrap();
            assert!(!done.field_mapping.phase_offset_removal, "{id}, chosen before the scan");
        }
        // Laplacian unwrapping on its own removes them.
        let mut c = PipelineConfig::default();
        c.field_mapping.unwrapping_algorithm = crate::enums::UnwrappingAlgorithm::Laplacian;
        assert!(c.field_mapping.phase_offset_removal);
    }

    /// The χ-separation toolbox's iterative pipelines measure R2′ and never predict it. On a scan
    /// known to have none, QSMxT offers prediction as its own recommendation (preselected, labelled
    /// not the toolbox's); with a measured or supplied R2′, or before the scan is known, nothing.
    #[test]
    fn chi_sep_pipelines_measure_r2prime_and_qsmxt_offers_to_predict_it() {
        use crate::enums::R2PrimeStrategy;
        for id in ["chi-sep-ilsqr", "chi-sep-medi"] {
            let mut c = PipelineConfig::default();
            choose(&mut c, id, &facts()).unwrap();
            assert_eq!(c.separation.r2prime_strategy, R2PrimeStrategy::Mese, "{id}");
            let offer = |measured: Option<bool>| -> Vec<Recommendation> {
                rec::recommendations(&c, &Facts { measured_r2prime: measured, ..Facts::of_view(&facts()) })
                    .into_iter().filter(|r| r.rule == "qsmxt.chi-sep-predict-r2prime").collect()
            };
            let found = offer(Some(false));
            assert_eq!(found.len(), 1, "{id}");
            let r = &found[0];
            assert_eq!((r.strength, r.basis, r.setting.as_str()), (Strength::Recommended, rec::Basis::Qsmxt, "separation.r2prime_strategy"));
            assert_eq!(r.recommended.value, serde_json::json!("auto"));
            assert!(r.basis.label().contains("not offered by the reference toolbox"));
            assert!(offer(Some(true)).is_empty() && offer(None).is_empty(), "{id}");
            let mut supplied = c.clone();
            supplied.separation.custom_r2prime_tool = Some("mine".into());
            assert!(rec::recommendations(&supplied, &Facts { measured_r2prime: Some(false), ..Facts::default() })
                .iter().all(|r| r.rule != "qsmxt.chi-sep-predict-r2prime"), "{id}");
        }
        // χ-sepnet takes its own route to R2′, and is left as it was.
        let mut c = PipelineConfig::default();
        choose(&mut c, "chi-sepnet", &facts()).unwrap();
        assert_eq!(c.separation.r2prime_strategy, R2PrimeStrategy::default());
    }

    /// Decision 194: while orientations are grouped, the HEIDI package's pipeline is unavailable,
    /// with the reason, and choosing it is refused and changes nothing; without grouping it is
    /// available. No other pipeline is affected.
    #[test]
    fn the_heidi_pipeline_is_unavailable_while_orientations_are_grouped() {
        let plain = PipelineConfig::default();
        assert_eq!(unavailable(&plain, "heidi"), None);
        let mut grouped = PipelineConfig::default();
        grouped.multi_orientation.group_by = "acq".into();
        assert_eq!(unavailable(&grouped, "heidi"), Some("HEIDI doesn't run on multi-orientation data"));
        for p in pipelines().into_iter().filter(|p| p.id != "heidi") {
            assert_eq!(unavailable(&grouped, p.id), None, "{}", p.id);
        }
        let before = grouped.clone();
        let e = choose(&mut grouped, "heidi", &facts()).unwrap_err();
        assert_eq!(e, "HEIDI package is not available: HEIDI doesn't run on multi-orientation data");
        assert_eq!(grouped, before, "nothing changes");
        let mut c = plain.clone();
        choose(&mut c, "heidi", &facts()).unwrap();
        assert!(c.inversion.heidi.enabled);
    }

    #[test]
    fn an_unknown_pipeline_names_the_choices() {
        let e = changes(&PipelineConfig::default(), "nope", &facts()).unwrap_err();
        assert!(e.contains("medi-toolbox"), "{e}");
    }
}
