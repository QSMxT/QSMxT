//! Which settings apply to a config: the TUI's rules for which rows it shows, as a function of
//! the config.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::PipelineConfig;
use crate::enums::*;
use crate::masking::{MaskOp, MaskSection};
use crate::requirements::Output;
use crate::scan::ScanFacts;

use super::Section;

/// What the config cannot say but decides whether some settings apply: facts about the data.
/// The default is "not known", which shows every setting the data could need.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewFacts {
    /// The number of echoes, when every run has the same (`None` = not known, or mixed).
    pub num_echoes: Option<usize>,
    /// Whether some run is uncombined multi-coil data (`None` = not known).
    pub multi_coil: Option<bool>,
    /// Whether the run has magnitude images (`None` = not known, or mixed): motion correction
    /// needs them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_magnitude: Option<bool>,
    /// The field strength in tesla, when known: for the pipeline rules that depend on it
    /// ([`crate::recommendations`]), as are the voxel and matrix size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field_strength: Option<f64>,
    /// The voxel size in mm, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voxel_size: Option<[f64; 3]>,
    /// The matrix size, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dims: Option<[usize; 3]>,
    /// The scanner's manufacturer, as the sidecar's `Manufacturer` gives it, when known: for the
    /// rules that depend on the vendor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    /// Whether the runs have a measured R2′ to give χ-separation: a multi-echo spin-echo (MESE)
    /// acquisition, or a supplied R2′ map (`None` = not known, or mixed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_r2prime: Option<bool>,
    /// The readout polarity, when every run's sidecar gives the same (`None` = not known, or
    /// mixed): a bipolar readout makes bipolar correction a required change.
    pub readout_polarity: Option<crate::scan::ReadoutPolarity>,
    /// The echo times in seconds, when every run has the same (`None` = not known, or mixed): for
    /// the rules on echo spacing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub echo_times: Option<Vec<f64>>,
    /// B0's direction in voxel coordinates on the acquired grid, when every run gives the same
    /// ([`ScanFacts::acquired_b0_direction`]): QSM.rs's rules on PDF's kernel read it. A run's own
    /// check also accounts for axial resampling ([`crate::recommendations::Facts::of_scan`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b0_direction: Option<[f64; 3]>,
}

impl ViewFacts {
    /// What the runs of a dataset say together: each fact when every run agrees on it, otherwise
    /// not known; multi-coil when any run is. Without runs, nothing is known.
    pub fn from_scans(scans: &[ScanFacts]) -> Self {
        /// The value every run gives, if they all give the same one.
        fn common<T: PartialEq>(mut values: impl Iterator<Item = Option<T>>) -> Option<T> {
            let first = values.next()??;
            values.all(|v| v.as_ref() == Some(&first)).then_some(first)
        }
        ViewFacts {
            num_echoes: common(scans.iter().map(|s| Some(s.n_echoes))),
            multi_coil: (!scans.is_empty()).then(|| scans.iter().any(|s| s.n_coils > 1)),
            has_magnitude: common(scans.iter().map(|s| Some(s.has_magnitude))),
            field_strength: common(scans.iter().map(|s| Some(s.field_strength))),
            voxel_size: common(scans.iter().map(|s| s.voxel_size.map(|(x, y, z)| [x, y, z]))),
            dims: common(scans.iter().map(|s| Some([s.dims.0, s.dims.1, s.dims.2]))),
            manufacturer: common(scans.iter().map(|s| s.manufacturer.clone())),
            measured_r2prime: common(scans.iter().map(|s| Some(s.mese_echo_times.is_some() || s.custom_r2prime))),
            readout_polarity: common(scans.iter().map(|s| s.readout_polarity)),
            echo_times: common(scans.iter().map(|s| Some(s.echo_times.clone()))),
            b0_direction: common(scans.iter().map(|s| s.acquired_b0_direction().map(|(x, y, z)| [x, y, z]))),
        }
    }

    /// What example facts say while no scan is loaded (qsmbly plans with the example's before
    /// one is): only what shapes the pipeline, its echoes, coils and magnitude. The example's
    /// field strength, voxel size, matrix and manufacturer are not the user's data, so the rules
    /// that depend on the scan stay silent.
    pub fn of_example(example: &ScanFacts) -> Self {
        let scan = Self::from(example);
        ViewFacts {
            num_echoes: scan.num_echoes,
            multi_coil: scan.multi_coil,
            has_magnitude: scan.has_magnitude,
            ..Default::default()
        }
    }
}

/// Everything a loaded scan says: what shapes the pipeline, and what the rules that depend on the
/// scan read. For example facts, see [`ViewFacts::of_example`].
impl From<&ScanFacts> for ViewFacts {
    fn from(scan: &ScanFacts) -> Self {
        Self::from_scans(std::slice::from_ref(scan))
    }
}

/// How a setting applies to a config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingView {
    pub path: &'static str,
    /// Whether the setting applies, and so is shown. A setting that does not apply does not
    /// change the run.
    pub visible: bool,
    /// For a setting another one forces on: that setting's path. The setting then reads as on
    /// whatever its own value says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forced_by: Option<&'static str>,
    /// What is wrong with the setting's value, for showing next to it: outside its range, not a
    /// finite number, or refused by a rule of the setting ("χ-sepnet patch H = 120 must be a
    /// positive multiple of 16 (four pooling levels)"); for a mask recipe, each step parameter outside its range ("Section 1,
    /// step 2 (Erode): Iterations must be at least 1"). Only a setting that applies has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What may go wrong with a value the run accepts, for showing next to the setting: motion
    /// correction that what is known of the runs rules out, or tiling that makes iQFM, iQSM or
    /// iQSM+ only approximate its whole-volume result. Only a setting that applies has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// Every pipeline rule of the chosen methods that covers this setting
    /// ([`crate::recommendations::reference_values`]): its reference value and source, to show
    /// next to the current value always, marked where the current value departs from it. Only a
    /// setting that applies has them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reference: Vec<crate::recommendations::Recommendation>,
    /// The findings on this setting: the rules of [`Self::reference`] it departs from, strongest
    /// first. A `required` one stops the run as configured; `recommended` and `discouraged` ones
    /// are offered (a modal when a change creates one, a badge afterwards) unless dismissed; a
    /// `reference` one is information only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recommendations: Vec<crate::recommendations::Recommendation>,
    /// The marker to show next to the setting when it departs from a rule
    /// ([`crate::recommendations::marker`]): whose rule, what it uses, and whether it is offered
    /// as a change (⚑) or information only (ⓘ).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker: Option<crate::recommendations::Marker>,
}

/// The config as the run sees it, and the facts its settings' visibility is decided from.
pub(crate) struct Ctx<'a> {
    /// The config with every implied output switched on (what the run does).
    pub c: &'a PipelineConfig,
    /// QSM is reconstructed (asked for, or needed by another output).
    pub qsm: bool,
    pub grouped: bool,
    pub cosmos: bool,
    pub laplacian: bool,
    /// ROMEO unwraps the phase (its settings apply).
    pub romeo: bool,
    /// PRELUDE unwraps the phase (its settings apply).
    pub prelude: bool,
    /// The echoes are combined into one field map: not a per-echo QSM (`qsm.per_echo`, where it
    /// applies).
    pub combines: bool,
    pub multi_coil: bool,
    /// A selected method only works on axial data, so oblique data is resampled to axial
    /// whatever the obliquity threshold says.
    pub axial_forced: bool,
    pub uses_bet: bool,
    pub tileable: bool,
    /// A χ map is read: χ-separation, the statistics or SMWI.
    pub reads_qsm: bool,
    /// An R2 map is read: asked for, or the measured route to a computed R2'.
    pub reads_r2: bool,
    /// An R2' map is read: asked for, or the selected χ-separation method needs it.
    pub reads_r2prime: bool,
    /// R2' is computed (wanted and not supplied).
    pub computes_r2prime: bool,
    /// A segmentation is made or read.
    pub segmentation_on: bool,
    inv: String,
    bf: String,
    sep: String,
    qsmart_inner: String,
}

fn name<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(Value::String(s)) => s,
        _ => String::new(),
    }
}

impl Ctx<'_> {
    pub fn inv(&self, alg: &str) -> bool { self.inv == alg }
    pub fn bf(&self, alg: &str) -> bool { self.bf == alg }
    /// χ-separation runs with this method.
    pub fn sep(&self, alg: &str) -> bool { self.c.pipeline.do_chi_separation && self.sep == alg }
    /// QSMART runs with this inner inversion.
    pub fn qsmart_inner(&self, alg: &str) -> bool { self.inv("qsmart") && self.qsmart_inner == alg }
    /// HEIDI can follow the inversion: a single-orientation QSM from a local field.
    pub fn heidi_offered(&self) -> bool { self.qsm && !self.grouped && !crate::bridge::skips_bgremove(self.c) }
    /// HEIDI runs after the inversion.
    pub fn heidi(&self) -> bool { self.qsm && !self.grouped && self.c.inversion.heidi.enabled }
}

/// `config` with the outputs other outputs need switched on, as a run applies them
/// ([`PipelineConfig::normalised`]).
fn resolved(config: &PipelineConfig) -> PipelineConfig {
    config.normalised().0
}

fn uses_bet(c: &PipelineConfig) -> bool {
    let bet = |op: &MaskOp| matches!(op, MaskOp::Bet { .. });
    let in_section = |s: &MaskSection| s.all_ops().iter().any(&bet);
    c.masking.sections.iter().any(in_section)
        || c.masking.refinements.iter().any(bet)
        || (c.masking.two_pass && c.masking.resolved_two_pass_sections().iter().any(in_section))
}

/// Whether the settings of a section apply at all: the QSM sub-tabs only while QSM is
/// reconstructed, and only for the stages the inversion runs.
fn section_applies(section: Section, x: &Ctx, facts: &ViewFacts) -> bool {
    let c = x.c;
    match section {
        Section::FieldMap => {
            let counts = match facts.num_echoes { Some(n) => vec![n], None => vec![1, 2] };
            x.qsm && counts.iter().any(|&n| crate::bridge::field_mapping_runs(c, n))
        }
        Section::Background => x.qsm && !crate::bridge::skips_bgremove(c),
        Section::Inversion | Section::Reference => x.qsm,
        Section::MultiOrientation => x.qsm && x.grouped,
        // The combined magnitude is made from the echoes' magnitudes.
        Section::Magnitude => facts.has_magnitude != Some(false),
        _ => true,
    }
}

/// The setting that switches `out` on, when another one does.
fn forcing_setting(c: &PipelineConfig, out: Output) -> Option<&'static str> {
    crate::requirements::implied_by_setting(c, out)
}

/// The context the settings' visibility rules read, for `c` (a config already resolved).
fn ctx<'a>(c: &'a PipelineConfig, facts: &ViewFacts) -> Ctx<'a> {
    let p = &c.pipeline;
    let s = &c.separation;
    let r2prime_based = !matches!(s.algorithm, SeparationAlgorithm::R2starQsm | SeparationAlgorithm::Decompose);
    let reads_r2prime = p.do_r2primemap || (p.do_chi_separation && r2prime_based);
    let computes_r2prime = reads_r2prime && s.custom_r2prime_tool.is_none();
    Ctx {
        c,
        qsm: p.do_qsm,
        grouped: c.multi_orientation.enabled(),
        cosmos: c.multi_orientation.algorithm == crate::config::MultiOrientAlgorithm::Cosmos,
        laplacian: c.field_mapping.unwrapping_algorithm == UnwrappingAlgorithm::Laplacian,
        romeo: c.field_mapping.unwrapping_algorithm == UnwrappingAlgorithm::Romeo,
        prelude: c.field_mapping.unwrapping_algorithm == UnwrappingAlgorithm::Prelude,
        // A per-echo tick the configuration rules out leaves the echoes combined.
        combines: !(c.qsm.per_echo && crate::bridge::per_echo_conflict(c).is_none()),
        multi_coil: facts.multi_coil.unwrap_or(true),
        axial_forced: !crate::bridge::axial_only_algorithms(
            c, crate::bridge::RunOrientationFacts { has_measured_r2: false }).is_empty(),
        uses_bet: uses_bet(c),
        tileable: c.runs_a_tileable_network(),
        reads_qsm: p.do_chi_separation || p.do_analysis || p.do_smwi,
        reads_r2: p.do_r2map || (computes_r2prime && s.r2prime_strategy != R2PrimeStrategy::R2primenet),
        reads_r2prime,
        computes_r2prime,
        segmentation_on: p.do_segmentation || c.segmentation.custom_dseg_tool.is_some(),
        inv: name(&c.inversion.algorithm),
        bf: name(&c.bg_removal.algorithm),
        sep: name(&s.algorithm),
        qsmart_inner: name(&c.inversion.qsmart.inversion),
    }
}

/// Whether the setting `d` applies.
fn applies(d: &super::Def, x: &Ctx, facts: &ViewFacts) -> bool {
    // Compute QSM is the switch that turns its sections on, so it is shown either way.
    d.path == "pipeline.do_qsm" || section_applies(d.section, x, facts) && d.when.is_none_or(|f| f(x)) && d.method_chosen(x)
}

/// Which settings apply to `config`, and so are shown: [`settings_view`]'s `visible`, in schema
/// order, without the findings it also works out, for a front end that only needs the rows.
pub fn visible_settings(config: &PipelineConfig, facts: &ViewFacts) -> Vec<(&'static str, bool)> {
    let c = resolved(config);
    let x = ctx(&c, facts);
    super::defs().iter().map(|d| (d.path, applies(d, &x, facts))).collect()
}

/// How each setting of [`schema`](super::schema) applies to `config`, in schema order: whether
/// it is shown, and which setting forces it on. The TUI's rules, from the config rather than
/// from its form.
pub fn settings_view(config: &PipelineConfig, facts: &ViewFacts) -> Vec<SettingView> {
    let c = resolved(config);
    let x = ctx(&c, facts);
    let mut views: Vec<SettingView> = super::defs()
        .iter()
        .map(|d| {
            let visible = applies(d, &x, facts);
            let forced_by = match d.path {
                // QSM another output needs runs whatever Compute QSM says.
                "pipeline.do_qsm" if !config.pipeline.do_qsm && c.pipeline.do_qsm => Some(
                    if config.pipeline.do_smwi && config.separation.custom_qsm_tool.is_none() {
                        "pipeline.do_smwi"
                    } else {
                        "pipeline.do_analysis"
                    }),
                "pipeline.do_segmentation" => forcing_setting(&c, Output::Segmentation),
                "pipeline.do_r2starmap" => forcing_setting(&c, Output::R2star),
                "pipeline.do_r2map" => forcing_setting(&c, Output::R2),
                "pipeline.do_r2primemap" => forcing_setting(&c, Output::R2prime),
                _ => None,
            };
            let warning = match d.path {
                // Decided per run (#397): said when what is known of the run rules it out.
                "motion_correction.enabled" if visible && c.motion_correction.enabled => {
                    crate::requirements::motion_correction_lacks(
                        facts.num_echoes.unwrap_or(2), facts.has_magnitude.unwrap_or(true))
                        .map(crate::requirements::motion_correction_skipped)
                }
                _ => None,
            };
            SettingView { path: d.path, visible, forced_by, error: None, warning, reference: vec![], recommendations: vec![], marker: None }
        })
        .collect();
    let visible: std::collections::HashSet<&str> = views.iter().filter(|v| v.visible).map(|v| v.path).collect();
    for (path, message) in errors(config, |p| visible.contains(p)) {
        if let Some(v) = views.iter_mut().find(|v| v.path == path) {
            v.error.get_or_insert(message);
        }
    }
    for r in crate::recommendations::reference_values(config, &crate::recommendations::Facts::of_view(facts)) {
        if let Some(v) = views.iter_mut().find(|v| v.path == r.setting && v.visible) {
            if r.departs {
                v.recommendations.push(r.clone());
            }
            v.reference.push(r);
        }
    }
    for v in &mut views {
        v.recommendations.sort_by_key(|r| std::cmp::Reverse(r.strength));
        v.marker = crate::recommendations::marker(&v.recommendations, v.path);
    }
    if let Some(note) = tiling_note(&c) {
        if let Some(v) = views.iter_mut().find(|v| v.path == "inversion.tile_size" && v.visible) {
            v.warning = Some(note);
        }
    }
    views
}

/// The warning on the tiling setting when it tiles a network that reconstructs from the wrapped
/// phase (iQFM, iQSM, iQSM+): each tile unwraps and removes the background on its own, so the
/// result differs noticeably from the whole-volume one.
fn tiling_note(c: &PipelineConfig) -> Option<String> {
    c.dl_tile()?;
    let network = crate::methods::tiled_phase_network(c)?;
    Some(format!(
        "{network} runs in overlapping tiles, which approximates its whole-volume result: \
         values can differ noticeably from a whole-volume run. Turn tiling off for the \
         whole-volume result where memory allows."
    ))
}

/// What is wrong with each checked setting: the rules its own config section and QSM.rs's
/// parameter types check, and its range.
fn errors(config: &PipelineConfig, checked: impl Fn(&str) -> bool) -> Vec<(&'static str, String)> {
    // A parameter check's message first: where it and the range both refuse a value, the user
    // sees QSM.rs's words (the first message on a setting is the one shown).
    let mut out: Vec<(&'static str, String)> = rule_problems(config, &checked)
        .into_iter().map(|(path, e)| (path, sentence(&e))).collect();
    out.extend(super::out_of_range(config, &checked).into_iter().map(|p| (p.path, p.message)));
    // A given echo time has to be a positive time (a named one is checked against the scan's
    // echo times when the run is planned).
    let inv = &config.inversion;
    let echo_times = [
        ("inversion.nltv.te", inv.nltv.te), ("inversion.medi.te", inv.medi.te),
        ("inversion.tfi.te", inv.tfi.te), ("inversion.ndi.te", inv.ndi.te),
        ("inversion.fansi.te", inv.fansi.te), ("inversion.l1qsm.te", inv.l1qsm.te),
        ("inversion.whqsm.te", inv.whqsm.te), ("inversion.heidi.te", inv.heidi.te),
        ("inversion.tgv.te", inv.tgv.te),
    ];
    for (path, te) in echo_times {
        if let (true, Err(e)) = (checked(path), te.validate()) {
            out.push((path, sentence(&e)));
        }
    }
    // A region reference has to name a region (it is not quietly measured against the mean).
    if config.qsm.reference == crate::enums::QsmReference::Region && checked("qsm.reference_region") {
        let spec = config.qsm.reference_region.as_deref().unwrap_or_default();
        if let Err(e) = crate::regions::resolve(spec, config.segmentation.version) {
            out.push(("qsm.reference_region", sentence(&capitalise(&e))));
        }
    }
    // The mask recipes' steps, against the mask schema's parameter ranges.
    let m = &config.masking;
    let recipes: [(&'static str, Vec<String>); 3] = [
        ("masking.sections", super::mask::check_sections(&m.sections)),
        ("masking.refinements", super::mask::check_steps(&m.refinements, "Combined mask")),
        ("masking.two_pass_sections", m.two_pass_sections.as_deref().map(super::mask::check_sections).unwrap_or_default()),
    ];
    for (path, problems) in recipes {
        if checked(path) && !problems.is_empty() {
            out.push((path, problems.join("; ")));
        }
    }
    out
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// What the parameter checks of the config's own sections and of QSM.rs's parameter types
/// (`validate()`) refuse, for each checked setting: the setting and the check's own message.
/// A check covering several settings puts its message on the one it names.
pub(crate) fn rule_problems(config: &PipelineConfig, checked: impl Fn(&str) -> bool) -> Vec<(&'static str, String)> {
    let (_, bg, inv, _) = crate::bridge::to_pipeline_stages(config);
    let sep = crate::bridge::to_separation_config(config);
    let q = &config.inversion.qsmart;
    // QSMART builds its Frangi filter from these (in the vessel size units; converting them to
    // voxels keeps the step's sign).
    let frangi = qsm_core::utils::frangi::FrangiParams {
        scale_range: [q.frangi_scale_min, q.frangi_scale_max],
        scale_ratio: q.frangi_scale_ratio,
        c: q.frangi_c,
        ..Default::default()
    };
    let qsmart_ilsqr = qsm_core::inversion::IlsqrParams { pad_mm: q.ilsqr_pad_mm, ..inv.ilsqr };
    let s = |r: Result<(), qsm_core::error::InputError>| r.map_err(|e| e.0);
    // (the setting a message goes on when it names this parameter, the parameter), the first
    // being where any other message from the same check goes.
    type Targets = &'static [(&'static str, &'static str)];
    let rules: [(Targets, Result<(), String>); 14] = [
        (&[("inversion.star.te", "")], config.inversion.star.validate()),
        (&[("field_mapping.b0_estimation", "")], config.field_mapping.validate()),
        (&[("separation.r2primenet.patch", "")], config.separation.r2primenet.validate()),
        (&[("separation.chi_sepnet.patch", ""), ("separation.chi_sepnet.frame_patch", "frame patch")],
            config.separation.chi_sepnet.validate()),
        (&[("separation.susep_net.patch", "")], config.separation.susep_net.validate()),
        (&[("bg_removal.vsharp.min_radius", "min_radius"), ("bg_removal.vsharp.grid_spacing", "spacing_mm"),
            ("bg_removal.vsharp.radius_step", "radius_step")],
            s(bg.vsharp.validate())),
        (&[("bg_removal.pdf.n_pad", "")], config.bg_removal.pdf.validate()),
        (&[("inversion.qsmart.frangi_scale_ratio", "")], s(frangi.validate())),
        (&[("inversion.amp_pe.nlevel", "nlevel"), ("inversion.amp_pe.wave_order", "wave_order")],
            s(inv.amp_pe.validate())),
        (&[("inversion.ilsqr.pad_mm", "")], inv.ilsqr.validate()),
        (&[("inversion.qsmart.ilsqr_pad_mm", "")], qsmart_ilsqr.validate()),
        (&[("separation.decompose.chi_bound", "")], s(sep.decompose.validate())),
        (&[("separation.wavesep.wavelet_order", "")], s(sep.wavesep.validate())),
        (&[("n4.max_iterations", "max_iterations"), ("n4.shrink_factor", "shrink_factor"), ("n4.mesh", "mesh"),
            ("n4.spline_order", "spline_order"), ("n4.histogram_bins", "histogram_bins"),
            ("n4.bias_field_fwhm", "bias_field_fwhm"), ("n4.wiener_noise", "wiener_noise"),
            ("n4.convergence_threshold", "convergence_threshold")],
            s(config.n4.core().validate())),
    ];
    let mut out = Vec::new();
    for (targets, result) in rules {
        let Err(e) = result else { continue };
        let named = targets.iter().find(|(_, name)| !name.is_empty() && e.contains(name));
        let path = named.unwrap_or(&targets[0]).0;
        if checked(path) {
            out.push((path, e));
        }
    }
    out
}

/// A rule's message as a field's: what follows its subject ("R2PRIMEnet patch [..]: every
/// dimension ..."), capitalised.
fn sentence(message: &str) -> String {
    let rest = message.split_once(": ").map_or(message, |(_, r)| r);
    // A name written with a lower-case first letter ("iLSQR", "χ-sepnet") stays as it is.
    let first = rest.split(' ').next().unwrap_or("");
    if first.chars().skip(1).any(|c| c.is_uppercase() || c == '-') {
        return rest.to_string();
    }
    let mut chars = rest.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// `config` with every setting that does not apply to it (see [`settings_view`]) put back to
/// QSMxT's default, so a value left behind by an earlier choice cannot change the run or show
/// up in its command.
pub fn prune_hidden(config: &PipelineConfig, facts: &ViewFacts) -> PipelineConfig {
    let hidden: Vec<&str> = visible_settings(config, facts).into_iter()
        .filter(|(_, visible)| !visible).map(|(path, _)| path).collect();
    if hidden.is_empty() {
        return config.clone();
    }
    let (Ok(defaults), Ok(mut out)) = (serde_json::to_value(PipelineConfig::default()), serde_json::to_value(config)) else {
        return config.clone();
    };
    for path in hidden {
        let (parent, key) = path.rsplit_once('.').unwrap_or(("", path));
        let default = super::lookup(&defaults, path).cloned().unwrap_or(Value::Null);
        let mut obj = &mut out;
        for k in parent.split('.').filter(|k| !k.is_empty()) {
            obj = &mut obj[k];
        }
        if let Some(map) = obj.as_object_mut() {
            map.insert(key.to_string(), default);
        }
    }
    // Every value written is a default the config already had, so this cannot fail.
    serde_json::from_value(out).unwrap_or_else(|_| config.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stages::field::map_field;

    /// What the command now leaves out does not change the run: the field map from a config with
    /// a hidden value left behind is the field map from the same config pruned, bit for bit.
    /// A tiled iQFM, iQSM or iQSM+ carries a warning on the tiling setting; other networks do not.
    #[test]
    fn tiling_the_phase_networks_carries_a_note() {
        let note = |c: &PipelineConfig| {
            settings_view(c, &ViewFacts::default()).into_iter()
                .find(|v| v.path == "inversion.tile_size").and_then(|v| v.warning)
        };
        let mut c = PipelineConfig::default();
        c.inversion.algorithm = QsmAlgorithm::Iqsm;
        assert_eq!(note(&c), None, "whole volume: nothing to note");
        c.inversion.tile_size = Some(56);
        let n = note(&c).expect("tiled iQSM has a note");
        assert!(n.starts_with("iQSM runs in overlapping tiles, which approximates its whole-volume result"), "{n}");
        c.inversion.algorithm = QsmAlgorithm::Rts;
        c.bg_removal.algorithm = crate::enums::BfAlgorithm::Iqfm;
        assert!(note(&c).is_some_and(|n| n.starts_with("iQFM")), "tiled iQFM");
        c.bg_removal.algorithm = crate::enums::BfAlgorithm::Vsharp;
        c.inversion.algorithm = QsmAlgorithm::Xqsm;
        assert_eq!(note(&c), None, "xQSM");
    }

    /// `--dl-isotropic` shows for the networks that take it, including BFRnet and iQFM in front of
    /// a classical inversion, and for nothing else.
    #[test]
    fn the_dl_isotropic_grid_shows_for_the_networks_that_take_it() {
        let shown = |c: &PipelineConfig| settings_view(c, &ViewFacts::default()).into_iter()
            .any(|v| v.path == "inversion.dl_isotropic" && v.visible);
        let mut c = PipelineConfig::default();
        assert!(!shown(&c), "iLSQR");
        c.inversion.algorithm = QsmAlgorithm::Nextqsm;
        assert!(shown(&c), "NeXtQSM");
        c.inversion.algorithm = QsmAlgorithm::Xqsm;
        assert!(!shown(&c), "xQSM");
        c.bg_removal.algorithm = crate::enums::BfAlgorithm::Bfrnet;
        assert!(shown(&c), "BFRnet");
    }

    /// `--dl-b0-aligned` shows for the networks QSM.rs rotates the grid for, including iQFM in
    /// front of a classical inversion, and for nothing else; its option text gives QSM.rs's
    /// minimum tilt.
    #[test]
    fn the_dl_b0_aligned_grid_shows_for_the_networks_that_take_it() {
        let shown = |c: &PipelineConfig| settings_view(c, &ViewFacts::default()).into_iter()
            .any(|v| v.path == "inversion.dl_b0_aligned" && v.visible);
        let mut c = PipelineConfig::default();
        assert!(!shown(&c), "iLSQR");
        c.inversion.algorithm = QsmAlgorithm::Xqsm;
        assert!(shown(&c), "xQSM");
        c.inversion.algorithm = QsmAlgorithm::Lpcnn;
        assert!(!shown(&c), "LPCNN");
        c.bg_removal.algorithm = crate::enums::BfAlgorithm::Bfrnet;
        assert!(!shown(&c), "BFRnet");
        c.bg_removal.algorithm = crate::enums::BfAlgorithm::Iqfm;
        c.inversion.algorithm = QsmAlgorithm::Rts;
        assert!(shown(&c), "iQFM");
        let s = crate::schema::setting("inversion.dl_b0_aligned").unwrap();
        let tilt = format!("{}°", qsm_core::utils::B0_ALIGNED_MIN_TILT_DEG);
        assert!(s.value_type.options().iter().any(|o| o.help.contains(&tilt)), "{tilt}");
    }

    fn scan() -> ScanFacts {
        ScanFacts {
            voxel_size: Some((1.0, 1.0, 2.0)),
            manufacturer: Some("Philips".into()),
            b0_dir: Some((0.0, 0.0, 1.0)),
            ..crate::plan::tests::facts()
        }
    }

    /// A loaded scan's facts all reach the view.
    #[test]
    fn a_scan_says_everything_it_knows() {
        assert_eq!(ViewFacts::from(&scan()), ViewFacts {
            num_echoes: Some(5),
            multi_coil: Some(false),
            has_magnitude: Some(true),
            field_strength: Some(3.0),
            voxel_size: Some([1.0, 1.0, 2.0]),
            dims: Some([16, 16, 8]),
            manufacturer: Some("Philips".into()),
            measured_r2prime: Some(false),
            readout_polarity: None,
            echo_times: Some(scan().echo_times),
            b0_direction: Some([0.0, 0.0, 1.0]),
        });
    }

    /// Example facts shape the pipeline but say nothing about the user's data.
    #[test]
    fn an_example_says_only_what_shapes_the_pipeline() {
        assert_eq!(ViewFacts::of_example(&scan()), ViewFacts {
            num_echoes: Some(5),
            multi_coil: Some(false),
            has_magnitude: Some(true),
            ..Default::default()
        });
    }

    /// Runs that agree say what one says; what they disagree on is not known; one multi-coil run
    /// makes the dataset multi-coil.
    #[test]
    fn runs_say_together_what_they_agree_on() {
        assert_eq!(ViewFacts::from_scans(&[]), ViewFacts::default());
        assert_eq!(ViewFacts::from_scans(&[scan(), scan()]), ViewFacts::from(&scan()));
        let other = ScanFacts {
            n_echoes: 4,
            n_coils: 8,
            has_magnitude: false,
            field_strength: 7.0,
            nominal_field_strength: None,
            imaging_frequency: None,
            voxel_size: None,
            dims: (16, 16, 16),
            manufacturer: Some("GE".into()),
            echo_times: scan().echo_times[..4].to_vec(),
            b0_dir: Some((0.0, 0.1, 0.99)),
            ..scan()
        };
        assert_eq!(ViewFacts::from_scans(&[scan(), other]), ViewFacts {
            multi_coil: Some(true),
            // Neither has a MESE or a supplied R2′.
            measured_r2prime: Some(false),
            ..Default::default()
        });
    }

    /// Motion correction on a run it cannot correct is flagged on its switch (#397).
    #[test]
    fn motion_correction_on_one_echo_is_flagged() {
        let warning = |c: &PipelineConfig, num_echoes| {
            settings_view(c, &ViewFacts { num_echoes, ..Default::default() }).into_iter()
                .find(|v| v.path == "motion_correction.enabled").and_then(|v| v.warning)
        };
        let mut c = PipelineConfig::default();
        assert_eq!(warning(&c, Some(1)), None, "off");
        c.motion_correction.enabled = true;
        assert!(warning(&c, Some(1)).is_some_and(|w| w.starts_with("Motion correction will be skipped for this run (one echo)")));
        assert_eq!(warning(&c, Some(4)), None);
        assert_eq!(warning(&c, None), None, "not known");
        let no_mag = settings_view(&c, &ViewFacts { num_echoes: Some(4), has_magnitude: Some(false), ..Default::default() })
            .into_iter().find(|v| v.path == "motion_correction.enabled").and_then(|v| v.warning);
        assert!(no_mag.is_some_and(|w| w.contains("(no magnitude)")));
    }

    #[test]
    fn a_pruned_setting_does_not_change_the_field_map() {
        let mut meta = crate::stages::magnitude::tests::meta_4x4x4();
        meta.n_echoes = 4;
        meta.echo_times = vec![0.005, 0.010, 0.015, 0.020];
        let n = 64;
        // A smooth field, wrapped per echo.
        let phases: Vec<Vec<f64>> = meta.echo_times.iter().map(|te| {
            (0..n).map(|i| {
                let p = 2.0 * std::f64::consts::PI * 40.0 * te * (1.0 + (i % 4) as f64 * 0.3);
                (p + std::f64::consts::PI).rem_euclid(2.0 * std::f64::consts::PI) - std::f64::consts::PI
            }).collect()
        }).collect();
        let mags: Vec<Vec<f64>> = (0..4).map(|e| vec![1.0 - 0.1 * e as f64; n]).collect();
        let (p, m): (Vec<&[f64]>, Vec<&[f64]>) = (phases.iter().map(|v| &v[..]).collect(), mags.iter().map(|v| &v[..]).collect());
        let mask = vec![1u8; n];

        let mut cases = Vec::new();
        // --b0-weight-type under the linear and robust fits.
        for est in [B0Estimation::LinearFit, B0Estimation::RobustFit] {
            let mut c = PipelineConfig::default();
            c.field_mapping.b0_estimation = est;
            c.field_mapping.b0_weight_type = B0WeightType::Average;
            cases.push(c);
        }
        // --no-romeo-individual (and its template) under Laplacian unwrapping.
        let mut c = PipelineConfig::default();
        c.field_mapping.unwrapping_algorithm = UnwrappingAlgorithm::Laplacian;
        c.field_mapping.romeo.individual = false;
        c.field_mapping.romeo.template = 1;
        cases.push(c);

        for c in cases {
            let pruned = prune_hidden(&c, &ViewFacts::default());
            assert_ne!(serde_json::to_value(&c).unwrap(), serde_json::to_value(&pruned).unwrap(), "something was pruned");
            let a = map_field(&p, &m, &mask, &meta, &c).unwrap();
            let b = map_field(&p, &m, &mask, &meta, &pruned).unwrap();
            assert!(a.b0_field_ppm.iter().zip(&b.b0_field_ppm).all(|(x, y)| x.to_bits() == y.to_bits()));
        }
    }
}
