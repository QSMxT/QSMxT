use serde::{Deserialize, Serialize};
use std::fmt;
use crate::error::ConfigError;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum MaskingInput {
    MagnitudeFirst, Magnitude, MagnitudeLast, PhaseQuality,
}
impl fmt::Display for MaskingInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", match self {
            Self::MagnitudeFirst => "magnitude-first", Self::Magnitude => "magnitude",
            Self::MagnitudeLast => "magnitude-last", Self::PhaseQuality => "phase-quality",
        })
    }
}

pub fn parse_masking_input(s: &str) -> Option<MaskingInput> {
    match s.trim() {
        "magnitude" => Some(MaskingInput::Magnitude),
        "magnitude-first" => Some(MaskingInput::MagnitudeFirst),
        "magnitude-last" => Some(MaskingInput::MagnitudeLast),
        "phase-quality" => Some(MaskingInput::PhaseQuality),
        _ => None,
    }
}

/// How multiple mask sections fold into the final mask.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum MaskCombine {
    /// Union — a voxel is kept if any section keeps it.
    #[default]
    Or,
    /// Intersection — a voxel is kept only if every section keeps it.
    And,
}

impl MaskCombine {
    /// Fold one section's mask into the accumulator, voxel by voxel.
    pub fn accumulate(&self, acc: &mut [u8], section: &[u8]) {
        match self {
            Self::Or => for (a, &s) in acc.iter_mut().zip(section) { *a |= s; },
            Self::And => for (a, &s) in acc.iter_mut().zip(section) { *a &= s; },
        }
    }
}

impl fmt::Display for MaskCombine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", match self { Self::Or => "or", Self::And => "and" })
    }
}

pub fn parse_mask_combine(s: &str) -> Option<MaskCombine> {
    match s.trim() {
        "or" => Some(MaskCombine::Or),
        "and" => Some(MaskCombine::And),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum MaskThresholdMethod {
    Otsu,
    Fixed,
    Percentile,
    /// STI Suite QSM_GUI's thresholding: the level its thresh_tool starts at (graythresh on the
    /// middle slice, scaled to that slice's maximum; qsm-core `utils::sti_gui_threshold`).
    StiGui,
}

impl MaskThresholdMethod {
    pub fn to_core(self) -> qsm_core::pipeline::MaskThresholdMethod {
        use qsm_core::pipeline::MaskThresholdMethod as P;
        match self {
            Self::Otsu => P::Otsu,
            Self::Fixed => P::Fixed,
            Self::Percentile => P::Percentile,
            Self::StiGui => P::StiGui,
        }
    }
    /// The value qsm-core uses for a threshold given none (`None` for a method that takes none).
    pub fn default_value(self) -> Option<f64> { self.to_core().default_value() }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum MaskOp {
    Threshold { method: MaskThresholdMethod, #[serde(default)] value: Option<f64> },
    /// BET brain extraction from the magnitude. `voxel_scale` multiplies the voxel sizes
    /// before BET runs: its surface model is tuned to a human brain in mm, so preclinical
    /// data has to be presented at human scale (10.0 for mouse). 1.0 is the acquisition's
    /// own geometry.
    Bet {
        fractional_intensity: f64,
        #[serde(default = "bet_voxel_scale")] voxel_scale: f64,
    },
    Erode { iterations: usize },
    Dilate { iterations: usize },
    Close { radius: usize },
    /// Keep only the mask voxels whose section input is at least `value` (NaN dropped): QSMART's
    /// threshold on BET's brain image (`brainmask.m`, `mask(BET_map < mag_threshold) = 0`).
    MinIntensity { value: f64 },
    /// MATLAB's `bwmorph3(mask, 'majority')`, one pass: a voxel is in the mask when at least 14
    /// of its 3×3×3 neighbourhood (itself included) are, voxels beyond the volume counting as out.
    Majority,
    FillHoles { max_size: usize },
    /// Keep only the largest 26-connected component (MATLAB bwlabeln's default; STI Suite
    /// QSM_GUI's mask).
    LargestComponent,
    /// Fill every hole whatever its size, as MATLAB's `imfill(mask, 'holes')` (STI Suite
    /// QSM_GUI's mask); `fill-holes` caps the size.
    Imfill,
    GaussianSmooth { sigma_mm: f64 },
    /// Signal-gated erosion (QSM-CI): peel only low-signal boundary voxels (sinus / skull-base
    /// dropout), after dividing out the receive-coil bias, down to a depth cap. Needs magnitude.
    SignalErode {
        #[serde(default = "se_threshold")] threshold: f64,
        #[serde(default = "se_depth_cap")] depth_cap: usize,
        #[serde(default = "se_global_erosions")] global_erosions: usize,
        #[serde(default = "se_bias_sigma")] bias_sigma: f64,
        #[serde(default = "se_min_component")] min_component: usize,
    },
    /// HD-BET deep-learning brain extraction from the magnitude (needs a `dl` build).
    /// `patch` is `None` for one pass over the whole volume (the default), or the sliding-window
    /// size `[x, y, z]` in voxels at 1 mm; `tile_step` is the window stride as a fraction of the
    /// patch, in `(0, 1]`, and only applies to a sliding window.
    HdBet {
        #[serde(default)] patch: Option<[usize; 3]>,
        #[serde(default)] tta: bool,
        #[serde(default = "hd_bet_tile_step")] tile_step: f64,
    },
    /// RS2-Net deep-learning **rodent** brain extraction from the magnitude (needs a `dl`
    /// build). `tile_step` is the sliding-window stride as a fraction of the patch, in `(0, 1]`.
    ///
    /// There is no `patch`, unlike HD-BET: RS2-Net's Swin-UNETR computes its window padding with
    /// Python ints, so the exported graph is traced at one fixed size and only runs at that size
    /// (`qsm_core::bet::RS2_NET_PATCH`). Larger volumes are tiled.
    Rs2Net {
        #[serde(default)] tta: bool,
        #[serde(default = "rs2_net_tile_step")] tile_step: f64,
    },
    /// MindGrab deep-learning brain extraction from the magnitude, for any contrast (needs a
    /// `dl` build and the image affine). `tta` adds a left–right flipped pass, summing the logits;
    /// it doubles the run time.
    #[serde(rename = "mindgrab")]
    MindGrab {
        #[serde(default)] tta: bool,
    },
}

// Defaults come from qsm-core so the two never drift apart.
fn se_default() -> qsm_core::utils::SignalErosionParams { qsm_core::utils::SignalErosionParams::default() }
fn se_threshold() -> f64 { se_default().threshold }
fn se_depth_cap() -> usize { se_default().depth_cap }
fn se_global_erosions() -> usize { se_default().global_erosions }
fn se_bias_sigma() -> f64 { se_default().bias_sigma }
fn se_min_component() -> usize { se_default().min_component }
fn bet_voxel_scale() -> f64 { bet_default_voxel_scale() }
/// qsm-core's default BET fractional intensity: FSL BET's `-f` default, 0.5.
pub fn bet_default_fractional_intensity() -> f64 { qsm_core::bet::BetParams::default().fractional_intensity }
/// qsm-core's default BET voxel scaling — 1.0, the acquisition's own geometry.
pub fn bet_default_voxel_scale() -> f64 { qsm_core::bet::BetParams::default().voxel_scale }
fn rs2_net_tile_step() -> f64 { rs2_net_default_tile_step() }
/// qsm-core's default RS2-Net sliding-window step (nnU-Net's `tile_step_size`).
pub fn rs2_net_default_tile_step() -> f64 { qsm_core::bet::Rs2NetParams::default().tile_step }
/// The `[x, y, z]` patch and step of one of qsm-core's sliding-window settings.
fn hd_bet_window(w: qsm_core::bet::HdBetInference) -> ([usize; 3], f64) {
    match w {
        qsm_core::bet::HdBetInference::SlidingWindow { patch: p, tile_step } => ([p.0, p.1, p.2], tile_step),
        qsm_core::bet::HdBetInference::FullVolume => unreachable!("not a sliding window"),
    }
}
fn hd_bet_patch() -> [usize; 3] { hd_bet_window(qsm_core::bet::HdBetInference::SLIDING_WINDOW).0 }
fn hd_bet_tile_step() -> f64 { hd_bet_default_tile_step() }
/// qsm-core's default HD-BET sliding-window step (nnU-Net's `tile_step_size`).
pub fn hd_bet_default_tile_step() -> f64 { hd_bet_window(qsm_core::bet::HdBetInference::SLIDING_WINDOW).1 }
/// `hd-bet:low-memory` patch — qsm-core's `HdBetInference::LOW_MEMORY` (about 1.5–1.9 GB measured, vs 3.6–4.5 GB).
pub fn hd_bet_low_memory_patch() -> [usize; 3] { hd_bet_window(qsm_core::bet::HdBetInference::LOW_MEMORY).0 }

impl MaskOp {
    /// Signal-gated erosion with qsm-core's defaults (the QSM-CI harmonization setting).
    pub fn signal_erode_default() -> Self {
        Self::SignalErode {
            threshold: se_threshold(), depth_cap: se_depth_cap(), global_erosions: se_global_erosions(),
            bias_sigma: se_bias_sigma(), min_component: se_min_component(),
        }
    }
    /// BET at the acquisition's own voxel sizes — the clinical case, and every preset's.
    /// Preclinical data needs [`MaskOp::Bet::voxel_scale`] set instead.
    pub fn bet(fractional_intensity: f64) -> Self {
        Self::Bet { fractional_intensity, voxel_scale: bet_voxel_scale() }
    }
    /// BET with qsm-core's default fractional intensity.
    pub fn bet_default() -> Self { Self::bet(bet_default_fractional_intensity()) }
    /// RS2-Net with qsm-core's defaults and no test-time augmentation.
    pub fn rs2_net_default() -> Self {
        Self::Rs2Net { tta: false, tile_step: rs2_net_tile_step() }
    }
    /// MindGrab without test-time augmentation.
    pub fn mindgrab_default() -> Self {
        Self::MindGrab { tta: false }
    }
    /// HD-BET on the whole volume, without test-time augmentation.
    pub fn hd_bet_default() -> Self {
        Self::HdBet { patch: None, tta: false, tile_step: hd_bet_tile_step() }
    }
    /// HD-BET's native (training-size) sliding-window patch `[x, y, z]`.
    pub fn hd_bet_default_patch() -> [usize; 3] { hd_bet_patch() }
    /// Why the op cannot be run as given, if it cannot: an erosion, dilation or closing of 0
    /// does nothing, so it is refused rather than run as a silent no-op.
    pub fn validate(&self) -> Result<(), String> {
        let (op, param, v) = match self {
            Self::Erode { iterations } => ("erode", "iterations", *iterations),
            Self::Dilate { iterations } => ("dilate", "iterations", *iterations),
            Self::Close { radius } => ("close", "radius", *radius),
            // A value of 0 or less keeps every voxel of a magnitude: a no-op, refused like the
            // ones above.
            Self::MinIntensity { value } if !(value.is_finite() && *value > 0.0) =>
                return Err(format!("min-intensity: value must be a positive number, got {value}")),
            _ => return Ok(()),
        };
        if v == 0 {
            return Err(format!("{op}: {param} must be at least 1, got 0"));
        }
        Ok(())
    }
    /// Whether this op creates a mask (as opposed to refining one).
    pub fn is_generator(&self) -> bool {
        matches!(self, Self::Threshold { .. } | Self::Bet { .. } | Self::HdBet { .. } | Self::Rs2Net { .. }
            | Self::MindGrab { .. })
    }
}

impl MaskOp {
    /// The shortest spec that [`parse_mask_op`] turns back into this op.
    ///
    /// [`Display`](fmt::Display) deliberately states every parameter, because that string is the
    /// mask stage's cache key: a change in a qsm-core default has to invalidate the cache rather
    /// than quietly reuse a mask built with the old value. A command line has the opposite need,
    /// so this drops parameters that are already the default. Only the multi-parameter ops
    /// (`bet`, `rs2-net`, `hd-bet`, `signal-erode`) differ from `Display`; the rest are short
    /// and explicit already, and `erode:1` reads better than a bare `erode`.
    pub fn compact_spec(&self) -> String {
        match self {
            // `scale=` only earns its place on preclinical data; `bet:0.50` is the usual form.
            Self::Bet { fractional_intensity, voxel_scale } => {
                let mut spec = format!("bet:{fractional_intensity:.2}");
                if (*voxel_scale - bet_voxel_scale()).abs() > f64::EPSILON {
                    spec += &format!(":scale={voxel_scale}");
                }
                spec
            }
            Self::Rs2Net { tta, tile_step } => {
                let mut spec = String::from("rs2-net");
                if *tta { spec += ":tta"; }
                if (*tile_step - rs2_net_tile_step()).abs() > f64::EPSILON {
                    spec += &format!(":step={tile_step}");
                }
                spec
            }
            Self::HdBet { patch, tta, tile_step } => {
                let mut spec = String::from("hd-bet");
                match patch {
                    None => {}
                    Some(p) if *p == hd_bet_low_memory_patch() => spec += ":low-memory",
                    Some(p) if *p == hd_bet_patch() => spec += ":window",
                    Some(p) => spec += &format!(":{}x{}x{}", p[0], p[1], p[2]),
                }
                if *tta { spec += ":tta"; }
                if patch.is_some() && (*tile_step - hd_bet_tile_step()).abs() > f64::EPSILON {
                    spec += &format!(":step={tile_step}");
                }
                spec
            }
            Self::SignalErode { threshold, depth_cap, global_erosions, bias_sigma, min_component } => {
                let d = se_default();
                // Keep every field up to the last one that differs from the default: parsing
                // fills in the ones left off, and a half-empty `signal-erode:::0` reads as noise.
                let fields = [
                    (format!("{threshold:.2}"), (*threshold - d.threshold).abs() > f64::EPSILON),
                    (format!("{depth_cap}"), *depth_cap != d.depth_cap),
                    (format!("{global_erosions}"), *global_erosions != d.global_erosions),
                    (format!("{bias_sigma:.1}"), (*bias_sigma - d.bias_sigma).abs() > f64::EPSILON),
                    (format!("{min_component}"), *min_component != d.min_component),
                ];
                let keep = fields.iter().rposition(|(_, differs)| *differs).map_or(0, |i| i + 1);
                std::iter::once("signal-erode".to_string())
                    .chain(fields[..keep].iter().map(|(v, _)| v.clone()))
                    .collect::<Vec<_>>()
                    .join(":")
            }
            other => format!("{other}"),
        }
    }
}

impl fmt::Display for MaskOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Threshold { method: MaskThresholdMethod::Otsu, .. } => write!(f, "threshold:otsu"),
            Self::Threshold { method: m @ MaskThresholdMethod::Fixed, value } => write!(f, "threshold:fixed:{:.4}", value.or(m.default_value()).unwrap_or_default()),
            Self::Threshold { method: m @ MaskThresholdMethod::Percentile, value } => write!(f, "threshold:percentile:{:.1}", value.or(m.default_value()).unwrap_or_default()),
            Self::Threshold { method: MaskThresholdMethod::StiGui, .. } => write!(f, "threshold:sti-gui"),
            Self::Bet { fractional_intensity, voxel_scale } =>
                write!(f, "bet:{:.2}:scale={}", fractional_intensity, voxel_scale),
            Self::Erode { iterations } => write!(f, "erode:{}", iterations),
            Self::Dilate { iterations } => write!(f, "dilate:{}", iterations),
            Self::Close { radius } => write!(f, "close:{}", radius),
            Self::MinIntensity { value } => write!(f, "min-intensity:{}", value),
            Self::Majority => write!(f, "majority"),
            Self::LargestComponent => write!(f, "largest-component"),
            Self::Imfill => write!(f, "imfill"),
            Self::FillHoles { max_size } => write!(f, "fill-holes:{}", max_size),
            Self::GaussianSmooth { sigma_mm } => write!(f, "gaussian:{:.1}", sigma_mm),
            Self::SignalErode { threshold, depth_cap, global_erosions, bias_sigma, min_component } =>
                write!(f, "signal-erode:{:.2}:{}:{}:{:.1}:{}", threshold, depth_cap, global_erosions, bias_sigma, min_component),
            Self::HdBet { patch: None, tta, .. } => {
                write!(f, "hd-bet:full")?;
                if *tta { write!(f, ":tta")?; }
                Ok(())
            }
            Self::HdBet { patch: Some(patch), tta, tile_step } => {
                write!(f, "hd-bet:{}x{}x{}", patch[0], patch[1], patch[2])?;
                if *tta { write!(f, ":tta")?; }
                write!(f, ":step={}", tile_step)?;
                Ok(())
            }
            Self::Rs2Net { tta, tile_step } => {
                write!(f, "rs2-net")?;
                if *tta { write!(f, ":tta")?; }
                write!(f, ":step={}", tile_step)?;
                Ok(())
            }
            Self::MindGrab { tta } => write!(f, "mindgrab{}", if *tta { ":tta" } else { "" }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MaskSection {
    pub input: MaskingInput,
    pub generator: MaskOp,
    #[serde(default)]
    pub refinements: Vec<MaskOp>,
}

impl MaskSection {
    pub fn has_generator(&self) -> bool {
        self.generator.is_generator()
    }
    pub fn all_ops(&self) -> Vec<MaskOp> {
        let mut ops = vec![self.generator.clone()];
        ops.extend(self.refinements.iter().cloned());
        ops
    }
}

impl fmt::Display for MaskSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = std::iter::once(format!("{}", self.input))
            .chain(self.all_ops().iter().map(|op| format!("{}", op)))
            .collect();
        write!(f, "{}", parts.join(","))
    }
}

impl MaskSection {
    /// The section as a `--mask` argument, with default parameters left off.
    /// See [`MaskOp::compact_spec`] for why this is not `Display`.
    pub fn compact_spec(&self) -> String {
        std::iter::once(format!("{}", self.input))
            .chain(self.all_ops().iter().map(|op| op.compact_spec()))
            .collect::<Vec<_>>()
            .join(",")
    }
}

pub fn default_mask_sections() -> Vec<MaskSection> {
    vec![MaskSection {
        input: MaskingInput::PhaseQuality,
        generator: MaskOp::Threshold { method: MaskThresholdMethod::Otsu, value: None },
        refinements: vec![
            MaskOp::Dilate { iterations: 1 },
            MaskOp::FillHoles { max_size: 0 },
            MaskOp::Erode { iterations: 1 },
        ],
    }]
}

/// The reliable-pass mask for two-pass artefact reduction, when none is configured.
///
/// An Otsu threshold on the phase-quality map and nothing else. The dilate/fill-holes/erode
/// refinements `robust-threshold` applies are deliberately absent: the holes strong susceptibility
/// sources punch in a phase-quality mask are what this pass is built around, and filling them
/// would collapse it onto the main pass. Mirrors qsm-core's `default_reliable_sections`, which
/// `two_pass_default_matches_qsm_core` holds it to.
pub fn default_two_pass_sections() -> Vec<MaskSection> {
    vec![MaskSection {
        input: MaskingInput::PhaseQuality,
        generator: MaskOp::Threshold { method: MaskThresholdMethod::Otsu, value: None },
        refinements: vec![],
    }]
}

/// HD-BET on the magnitude followed by signal-gated erosion — the QSM-CI harmonization masking
/// (the `hd-bet` mask preset).
pub fn hd_bet_mask_sections() -> Vec<MaskSection> {
    vec![MaskSection {
        input: MaskingInput::Magnitude,
        generator: MaskOp::hd_bet_default(),
        refinements: vec![MaskOp::signal_erode_default()],
    }]
}

/// RS2-Net on the magnitude (the `rs2-net` mask preset). No refinements: RS2-Net follows the
/// inner skull directly and applies no post-processing of its own, so there is no skull-base
/// dropout for signal-gated erosion to peel — unlike the HD-BET recipe.
pub fn rs2_net_mask_sections() -> Vec<MaskSection> {
    vec![MaskSection {
        input: MaskingInput::Magnitude,
        generator: MaskOp::rs2_net_default(),
        refinements: vec![],
    }]
}

/// MindGrab on the magnitude (the `mindgrab` mask preset), with no refinements.
pub fn mindgrab_mask_sections() -> Vec<MaskSection> {
    vec![MaskSection {
        input: MaskingInput::Magnitude,
        generator: MaskOp::mindgrab_default(),
        refinements: vec![],
    }]
}

/// A complete masking recipe: the sections, how they fold together, and the refinements that
/// run on the combined mask. Presets that need more than one section return one of these.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskRecipe {
    pub sections: Vec<MaskSection>,
    pub combine: MaskCombine,
    pub refinements: Vec<MaskOp>,
}

impl MaskRecipe {
    /// A recipe that is just sections, OR'd, with nothing after the combine.
    pub fn from_sections(sections: Vec<MaskSection>) -> Self {
        Self { sections, combine: MaskCombine::Or, refinements: vec![] }
    }
}

/// BET on the magnitude intersected with a thresholded phase-quality map, then hole-filled and
/// eroded — the two-mask recipe recommended by the ISMRM electro-magnetic tissue properties study
/// group consensus (Bilgic et al., MRM 2024; doi:10.1002/mrm.30006). BET bounds the head while the
/// phase-quality threshold drops voxels whose phase cannot be unwrapped reliably; the holes that
/// intersection leaves inside the brain are filled afterwards. The phase-quality section carries
/// the same dilate/fill-holes/erode refinements as the `robust-threshold` preset, so each side of
/// the intersection is the mask its own preset would produce.
pub fn bet_and_phase_mask_recipe() -> MaskRecipe {
    MaskRecipe {
        sections: vec![
            MaskSection {
                input: MaskingInput::MagnitudeFirst,
                generator: MaskOp::bet_default(),
                refinements: vec![],
            },
            MaskSection {
                input: MaskingInput::PhaseQuality,
                generator: MaskOp::Threshold { method: MaskThresholdMethod::Otsu, value: None },
                // The same refinements the `robust-threshold` preset applies to a
                // thresholded quality map, so the phase side of the intersection is the
                // mask that preset would have produced.
                refinements: vec![
                    MaskOp::Dilate { iterations: 1 },
                    MaskOp::FillHoles { max_size: 0 },
                    MaskOp::Erode { iterations: 1 },
                ],
            },
        ],
        combine: MaskCombine::And,
        refinements: vec![
            MaskOp::FillHoles { max_size: 0 },
            MaskOp::Erode { iterations: 1 },
        ],
    }
}

/// Every `--mask-preset`, in the order the TUI lists them. One list, so the CLI, the TUI and the
/// generated command cannot disagree about what a preset means.
pub fn mask_presets() -> Vec<(&'static str, MaskRecipe)> {
    vec![
        ("robust-threshold", MaskRecipe::from_sections(default_mask_sections())),
        ("bet", MaskRecipe::from_sections(vec![MaskSection {
            input: MaskingInput::Magnitude,
            generator: MaskOp::bet_default(),
            refinements: vec![MaskOp::Erode { iterations: 2 }],
        }])),
        ("hd-bet", MaskRecipe::from_sections(hd_bet_mask_sections())),
        ("bet-and-phase", bet_and_phase_mask_recipe()),
        ("rs2-net", MaskRecipe::from_sections(rs2_net_mask_sections())),
        ("mindgrab", MaskRecipe::from_sections(mindgrab_mask_sections())),
    ]
}

/// Mask presets that were removed, and what to use instead: still recognised, so a script that
/// asks for one gets an error that says so.
pub const REMOVED_MASK_PRESETS: &[(&str, &str)] = &[(
    "mouse-bet",
    "For rodent data use `--mask-preset rs2-net`; BET on scaled voxel sizes is still available as \
     a mask step, e.g. `--mask magnitude,bet:0.5:scale=10,erode:1`",
)];

/// The recipe of the mask preset `name` ([`mask_presets`]); for a removed one, why not and what to
/// use instead ([`REMOVED_MASK_PRESETS`]).
pub fn mask_preset(name: &str) -> Result<MaskRecipe, String> {
    if let Some((_, instead)) = REMOVED_MASK_PRESETS.iter().find(|(n, _)| *n == name) {
        return Err(format!("the `{name}` mask preset has been removed. {instead}"));
    }
    mask_presets().into_iter().find(|(n, _)| *n == name).map(|(_, r)| r)
        .ok_or_else(|| format!("there is no mask preset `{name}`"))
}

/// The preset a masking config reproduces, for writing `--mask-preset <name>` instead of spelling
/// every section out. Returns the preset name and, when the only difference is that every section
/// reads a different image, the `--masking-input` that goes with it.
///
/// Exact matches win: `--mask-preset bet` and `--mask-preset bet --masking-input magnitude` mean
/// the same thing, and the shorter one is the one to print.
pub fn masking_preset_command(masking: &crate::config::MaskingConfig) -> Option<(&'static str, Option<MaskingInput>)> {
    let presets = mask_presets();
    let tail_matches = |r: &MaskRecipe| r.combine == masking.combine && r.refinements == masking.refinements;

    if let Some((name, _)) = presets.iter().find(|(_, r)| r.sections == masking.sections && tail_matches(r)) {
        return Some((name, None));
    }

    // Every section reading the same image is what `--masking-input` produces.
    let input = masking.sections.first()?.input;
    if !masking.sections.iter().all(|s| s.input == input) {
        return None;
    }
    presets.iter().find_map(|(name, r)| {
        let overridden: Vec<MaskSection> =
            r.sections.iter().map(|s| MaskSection { input, ..s.clone() }).collect();
        (overridden == masking.sections && tail_matches(r)).then_some((*name, Some(input)))
    })
}

pub fn parse_mask_op(s: &str) -> crate::Result<MaskOp> {
    let parts: Vec<&str> = s.split(':').collect();
    match parts[0] {
        "threshold" => match parts.get(1).copied() {
            Some("otsu") | None => {
                arg::<f64>(&parts, 2, 1, 0.0)?;
                Ok(MaskOp::Threshold { method: MaskThresholdMethod::Otsu, value: None })
            }
            Some(name @ ("fixed" | "percentile")) => {
                let method = if name == "fixed" { MaskThresholdMethod::Fixed } else { MaskThresholdMethod::Percentile };
                let default = method.default_value().unwrap_or_default();
                Ok(MaskOp::Threshold { method, value: Some(arg(&parts, 2, 2, default)?) })
            }
            Some("sti-gui") => {
                arg::<f64>(&parts, 2, 1, 0.0)?;
                Ok(MaskOp::Threshold { method: MaskThresholdMethod::StiGui, value: None })
            }
            Some(other) => Err(ConfigError::Parse(format!("Invalid threshold method: '{}'", other))),
        },
        // `bet[:<f>][:scale=<s>]` — the fractional intensity stays positional (every preset and
        // every command line has it there); the preclinical scaling is named, like hd-bet's
        // `step=`, so it reads as what it is wherever it turns up.
        "bet" => {
            let mut fractional_intensity = bet_default_fractional_intensity();
            let mut voxel_scale = bet_voxel_scale();
            for part in parts.iter().skip(1).filter(|p| !p.is_empty()) {
                match *part {
                    s if s.starts_with("scale=") => voxel_scale = parse_bet_voxel_scale(&s[6..])?,
                    s => fractional_intensity = s.parse().map_err(|_| {
                        ConfigError::Parse(format!("bet: fractional intensity must be a number, got '{s}'"))
                    })?,
                }
            }
            Ok(MaskOp::Bet { fractional_intensity, voxel_scale })
        }
        "erode" | "dilate" | "close" => {
            let n = arg(&parts, 1, 1, 1)?;
            let op = match parts[0] {
                "erode" => MaskOp::Erode { iterations: n },
                "dilate" => MaskOp::Dilate { iterations: n },
                _ => MaskOp::Close { radius: n },
            };
            op.validate().map_err(ConfigError::Parse)?;
            Ok(op)
        }
        // `min-intensity:<value>`: no default, the value is in the input image's units.
        "min-intensity" => {
            let value = match parts.get(1).filter(|s| !s.is_empty()) {
                None => return Err(ConfigError::Parse(
                    "min-intensity: give the lowest intensity kept, e.g. min-intensity:100".into())),
                Some(_) => arg::<f64>(&parts, 1, 1, 0.0)?,
            };
            let op = MaskOp::MinIntensity { value };
            op.validate().map_err(ConfigError::Parse)?;
            Ok(op)
        }
        "majority" => {
            if parts.len() > 1 {
                return Err(ConfigError::Parse(format!("majority: takes no arguments, got '{}'", parts[1..].join(":"))));
            }
            Ok(MaskOp::Majority)
        }
        "largest-component" | "imfill" => {
            if parts.len() > 1 {
                return Err(ConfigError::Parse(format!("{}: takes no arguments, got '{}'", parts[0], parts[1..].join(":"))));
            }
            Ok(if parts[0] == "imfill" { MaskOp::Imfill } else { MaskOp::LargestComponent })
        }
        // Bare `fill-holes` is the automatic cap (5% of the volume) — what every preset spells as
        // `fill-holes:0` and what the TUI adds — rather than a 1000-voxel cap nothing else used.
        "fill-holes" => Ok(MaskOp::FillHoles { max_size: arg(&parts, 1, 1, 0)? }),
        "gaussian" => Ok(MaskOp::GaussianSmooth { sigma_mm: arg(&parts, 1, 1, 4.0)? }),
        "signal-erode" => {
            let num = |i: usize, name: &str| -> crate::Result<Option<f64>> {
                parts.get(i).filter(|s| !s.is_empty()).map(|s| s.parse::<f64>().map_err(|_| {
                    ConfigError::Parse(format!("signal-erode: invalid {name} '{s}'"))
                })).transpose()
            };
            let d = se_default();
            Ok(MaskOp::SignalErode {
                threshold: num(1, "threshold")?.unwrap_or(d.threshold),
                depth_cap: num(2, "depth cap")?.map(|v| v as usize).unwrap_or(d.depth_cap),
                global_erosions: num(3, "global erosions")?.map(|v| v as usize).unwrap_or(d.global_erosions),
                bias_sigma: num(4, "bias sigma")?.unwrap_or(d.bias_sigma),
                min_component: num(5, "min component")?.map(|v| v as usize).unwrap_or(d.min_component),
            })
        }
        "hd-bet" => parse_hd_bet(&parts),
        "rs2-net" => parse_rs2_net(&parts),
        "mindgrab" => parse_mindgrab(&parts),
        _ => Err(ConfigError::Parse(format!("Unknown mask-op: '{}'", parts[0]))),
    }
}

/// The positional argument `i` of a simple op: its default when absent, an error when it is
/// there but not a number (`erode:x` used to erode once), or when more were given than the op
/// takes.
fn arg<T: std::str::FromStr>(parts: &[&str], i: usize, max_args: usize, default: T) -> crate::Result<T> {
    if parts.len() > max_args + 1 {
        return Err(ConfigError::Parse(format!(
            "{}: takes at most {max_args} argument(s), got '{}'", parts[0], parts[1..].join(":"))));
    }
    match parts.get(i).filter(|s| !s.is_empty()) {
        None => Ok(default),
        Some(v) => v.parse().map_err(|_| ConfigError::Parse(format!(
            "{}: '{v}' is not a valid number", parts[0]))),
    }
}

fn parse_hd_bet(parts: &[&str]) -> crate::Result<MaskOp> {
    let mut patch = None;
    let mut tta = false;
    let mut tile_step = None;
    for part in parts.iter().skip(1).filter(|p| !p.is_empty()) {
        match *part {
            "tta" => tta = true,
            "full" => patch = None,
            "window" | "native" => patch = Some(hd_bet_patch()),
            "low-memory" => patch = Some(hd_bet_low_memory_patch()),
            s if s.starts_with("step=") => tile_step = Some(parse_window_step("hd-bet", &s[5..])?),
            dims => patch = Some(parse_hd_bet_patch(dims)?),
        }
    }
    if patch.is_none() && tile_step.is_some() {
        return Err(ConfigError::Parse(
            "hd-bet: step= applies to a sliding window; add 'window', 'low-memory' or a patch size".into()));
    }
    Ok(MaskOp::HdBet { patch, tta, tile_step: tile_step.unwrap_or_else(hd_bet_tile_step) })
}

fn parse_rs2_net(parts: &[&str]) -> crate::Result<MaskOp> {
    let mut tta = false;
    let mut tile_step = rs2_net_tile_step();
    for part in parts.iter().skip(1).filter(|p| !p.is_empty()) {
        match *part {
            "tta" => tta = true,
            s if s.starts_with("step=") => tile_step = parse_window_step("rs2-net", &s[5..])?,
            s => return Err(ConfigError::Parse(
                format!("rs2-net: expected 'tta' or 'step=<f>', got '{s}'"))),
        }
    }
    Ok(MaskOp::Rs2Net { tta, tile_step })
}

fn parse_mindgrab(parts: &[&str]) -> crate::Result<MaskOp> {
    let mut tta = false;
    for part in parts.iter().skip(1).filter(|p| !p.is_empty()) {
        match *part {
            "tta" => tta = true,
            s => return Err(ConfigError::Parse(format!("mindgrab: expected 'tta', got '{s}'"))),
        }
    }
    Ok(MaskOp::MindGrab { tta })
}

/// `scale=<s>` BET voxel-size multiplier. qsm-core treats a non-positive scale as 1.0 rather
/// than failing, but a command line that asks for one is a mistake worth reporting.
fn parse_bet_voxel_scale(s: &str) -> crate::Result<f64> {
    let v: f64 = s.trim().parse()
        .map_err(|_| ConfigError::Parse(format!("bet: scale must be a number, got '{s}'")))?;
    if v > 0.0 && v.is_finite() {
        Ok(v)
    } else {
        Err(ConfigError::Parse(format!("bet: scale must be positive, got {v}")))
    }
}

/// `step=<f>` sliding-window stride, as a fraction of the patch. qsm-core requires `(0, 1]`:
/// at 1.0 the windows abut, and anything larger would leave gaps in the volume. Shared by the
/// two nnU-Net-style generators, `hd-bet` and `rs2-net`.
fn parse_window_step(op: &str, s: &str) -> crate::Result<f64> {
    let v: f64 = s.trim().parse()
        .map_err(|_| ConfigError::Parse(format!("{op}: step must be a number, got '{s}'")))?;
    if v > 0.0 && v <= 1.0 {
        Ok(v)
    } else {
        Err(ConfigError::Parse(format!("{op}: step {v} must be greater than 0 and at most 1")))
    }
}

/// `XxYxZ` HD-BET patch; each size must be a multiple of the network's 32×32×16 down-sampling.
fn parse_hd_bet_patch(s: &str) -> crate::Result<[usize; 3]> {
    let dims: Vec<usize> = s.split('x').map(|d| d.trim().parse()).collect::<Result<_, _>>()
        .map_err(|_| ConfigError::Parse(format!("hd-bet: expected 'full', 'window', a patch like 192x192x96, 'low-memory' or 'tta', got '{s}'")))?;
    match dims[..] {
        [x, y, z] if x > 0 && y > 0 && z > 0 && x % 32 == 0 && y % 32 == 0 && z % 16 == 0 => Ok([x, y, z]),
        _ => Err(ConfigError::Parse(format!("hd-bet: patch '{s}' must be three sizes that are multiples of 32x32x16"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_threshold_otsu() {
        let op = parse_mask_op("threshold:otsu").unwrap();
        assert!(matches!(op, MaskOp::Threshold { method: MaskThresholdMethod::Otsu, .. }));
    }

    #[test]
    fn test_parse_threshold_fixed() {
        let op = parse_mask_op("threshold:fixed:0.3").unwrap();
        if let MaskOp::Threshold { method: MaskThresholdMethod::Fixed, value } = op {
            assert_eq!(value, Some(0.3));
        } else { panic!("wrong variant"); }
    }

    #[test]
    fn test_parse_threshold_percentile() {
        let op = parse_mask_op("threshold:percentile:80").unwrap();
        if let MaskOp::Threshold { method: MaskThresholdMethod::Percentile, value } = op {
            assert_eq!(value, Some(80.0));
        } else { panic!("wrong variant"); }
    }

    #[test]
    fn test_parse_bet() {
        let op = parse_mask_op("bet:0.35").unwrap();
        if let MaskOp::Bet { fractional_intensity, .. } = op {
            assert!((fractional_intensity - 0.35).abs() < 1e-10);
        } else { panic!("wrong variant"); }
    }

    /// `scale=` is the preclinical knob: named (not positional) wherever it appears, so it
    /// cannot be confused with the fractional intensity, and it survives a round trip through
    /// both the cache-key form and the command-line form.
    #[test]
    fn test_parse_bet_voxel_scale() {
        let op = parse_mask_op("bet:0.35:scale=10").unwrap();
        assert_eq!(op, MaskOp::Bet { fractional_intensity: 0.35, voxel_scale: 10.0 });
        // Either part may be left off.
        assert_eq!(parse_mask_op("bet:scale=10").unwrap(),
                   MaskOp::Bet { fractional_intensity: 0.5, voxel_scale: 10.0 });
        assert_eq!(parse_mask_op("bet:0.35").unwrap(), MaskOp::bet(0.35));
        assert_eq!(parse_mask_op("bet").unwrap(), MaskOp::bet(0.5));
        // Order-independent, like hd-bet's flags.
        assert_eq!(parse_mask_op("bet:scale=10:0.35").unwrap(),
                   MaskOp::Bet { fractional_intensity: 0.35, voxel_scale: 10.0 });

        // Display is the cache key, so it always states the scale; the compact form drops it
        // when it is the default, and both parse back.
        assert_eq!(format!("{op}"), "bet:0.35:scale=10");
        assert_eq!(op.compact_spec(), "bet:0.35:scale=10");
        assert_eq!(format!("{}", MaskOp::bet(0.35)), "bet:0.35:scale=1");
        assert_eq!(MaskOp::bet(0.35).compact_spec(), "bet:0.35");
        assert_eq!(parse_mask_op(&op.compact_spec()).unwrap(), op);
    }

    /// qsm-core silently treats a non-positive scale as 1.0; a command line that asks for one
    /// is a typo, and saying so beats running something the user did not ask for.
    #[test]
    fn test_parse_bet_voxel_scale_rejects_nonsense() {
        for spec in ["bet:0.5:scale=0", "bet:0.5:scale=-10", "bet:0.5:scale=abc", "bet:0.5:scale="] {
            assert!(parse_mask_op(spec).is_err(), "{spec} should not parse");
        }
        // An unparseable fractional intensity used to fall back to 0.5 in silence.
        assert!(parse_mask_op("bet:huge").is_err());
    }

    #[test]
    fn test_parse_erode() {
        let op = parse_mask_op("erode:3").unwrap();
        assert!(matches!(op, MaskOp::Erode { iterations: 3 }));
    }

    /// An erosion, dilation or closing of 0 does nothing; `--mask` refuses it.
    #[test]
    fn a_morphology_step_of_zero_is_refused() {
        for (spec, msg) in [("erode:0", "erode: iterations must be at least 1, got 0"),
                            ("dilate:0", "dilate: iterations must be at least 1, got 0"),
                            ("close:0", "close: radius must be at least 1, got 0")] {
            let e = parse_mask_op(spec).unwrap_err().to_string();
            assert!(e.contains(msg), "{spec}: {e}");
        }
        assert!(parse_mask_op("erode:1").is_ok());
    }

    #[test]
    fn test_parse_dilate() {
        let op = parse_mask_op("dilate:2").unwrap();
        assert!(matches!(op, MaskOp::Dilate { iterations: 2 }));
    }

    #[test]
    fn test_parse_fill_holes() {
        let op = parse_mask_op("fill-holes:0").unwrap();
        assert!(matches!(op, MaskOp::FillHoles { max_size: 0 }));
    }

    #[test]
    fn test_parse_close() {
        let op = parse_mask_op("close:5").unwrap();
        assert!(matches!(op, MaskOp::Close { radius: 5 }));
    }

    /// QSMART's threshold and majority filter: parsed, written back, refused when malformed, and
    /// in the config as `op = "min-intensity"` / `op = "majority"`.
    #[test]
    fn min_intensity_and_majority_round_trip() {
        let op = parse_mask_op("min-intensity:100").unwrap();
        assert_eq!(op, MaskOp::MinIntensity { value: 100.0 });
        assert_eq!(format!("{op}"), "min-intensity:100");
        assert_eq!(parse_mask_op("min-intensity:0.25").unwrap(), MaskOp::MinIntensity { value: 0.25 });
        assert_eq!(parse_mask_op("majority").unwrap(), MaskOp::Majority);
        assert_eq!(format!("{}", MaskOp::Majority), "majority");
        for op in [MaskOp::MinIntensity { value: 100.0 }, MaskOp::MinIntensity { value: 0.25 }, MaskOp::Majority] {
            assert_eq!(parse_mask_op(&op.compact_spec()).unwrap(), op);
            assert!(!op.is_generator());
            let json = serde_json::to_value(&op).unwrap();
            assert_eq!(serde_json::from_value::<MaskOp>(json).unwrap(), op);
        }
        assert_eq!(serde_json::to_value(MaskOp::Majority).unwrap(), serde_json::json!({ "op": "majority" }));
    }

    /// STI Suite QSM_GUI's recipe: its threshold, the largest component and imfill, parsed,
    /// written back, refused with arguments, and serialised by name.
    #[test]
    fn sti_gui_mask_ops() {
        let sti = MaskOp::Threshold { method: MaskThresholdMethod::StiGui, value: None };
        for (text, op) in [("threshold:sti-gui", sti.clone()), ("largest-component", MaskOp::LargestComponent),
                           ("imfill", MaskOp::Imfill)] {
            assert_eq!(parse_mask_op(text).unwrap(), op);
            assert_eq!(format!("{op}"), text);
        }
        assert!(parse_mask_op("imfill:3").is_err() && parse_mask_op("largest-component:6").is_err());
        assert_eq!(serde_json::to_value(&sti).unwrap(), serde_json::json!({ "op": "threshold", "method": "sti-gui", "value": null }));
        assert_eq!(serde_json::to_value(MaskOp::Imfill).unwrap(), serde_json::json!({ "op": "imfill" }));
        assert_eq!(serde_json::to_value(MaskOp::MinIntensity { value: 100.0 }).unwrap(),
                   serde_json::json!({ "op": "min-intensity", "value": 100.0 }));
        for bad in ["min-intensity", "min-intensity:", "min-intensity:x", "min-intensity:0", "min-intensity:-5",
                    "min-intensity:1:2", "majority:1"] {
            assert!(parse_mask_op(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn test_parse_gaussian() {
        let op = parse_mask_op("gaussian:2.5").unwrap();
        if let MaskOp::GaussianSmooth { sigma_mm } = op {
            assert!((sigma_mm - 2.5).abs() < 1e-10);
        } else { panic!("wrong variant"); }
    }

    #[test]
    fn test_parse_signal_erode() {
        // Defaults match qsm-core's (the QSM-CI harmonization setting).
        assert_eq!(parse_mask_op("signal-erode").unwrap(), MaskOp::signal_erode_default());
        let op = parse_mask_op("signal-erode:0.7:3").unwrap();
        let d = qsm_core::utils::SignalErosionParams::default();
        assert_eq!(op, MaskOp::SignalErode {
            threshold: 0.7, depth_cap: 3, global_erosions: d.global_erosions,
            bias_sigma: d.bias_sigma, min_component: d.min_component,
        });
        assert!(parse_mask_op("signal-erode:abc").is_err());
        // Display round-trips every parameter (it is the mask-stage cache key).
        let full = parse_mask_op("signal-erode:0.75:4:0:10:500").unwrap();
        assert_eq!(format!("{full}"), "signal-erode:0.75:4:0:10.0:500");
        assert_eq!(parse_mask_op(&format!("{full}")).unwrap(), full);
    }

    /// Every spelling of the op survives print → parse unchanged.
    #[test]
    fn hd_bet_specs_round_trip() {
        for spec in ["hd-bet", "hd-bet:tta", "hd-bet:window", "hd-bet:low-memory", "hd-bet:128x128x64:step=0.75",
                     "hd-bet:low-memory:step=1:tta", "hd-bet:window:step=0.625"] {
            let op = parse_mask_op(spec).expect(spec);
            let printed = format!("{op}");
            assert_eq!(parse_mask_op(&printed).expect(&printed), op, "round-trip of {spec}");
        }
        // Printed unconditionally: an op string always states every parameter it ran with.
        assert_eq!(format!("{}", parse_mask_op("hd-bet:low-memory").unwrap()), "hd-bet:128x128x64:step=0.5");
        assert_eq!(format!("{}", parse_mask_op("hd-bet:window:tta").unwrap()), "hd-bet:192x192x96:tta:step=0.5");
        assert_eq!(format!("{}", parse_mask_op("hd-bet:tta").unwrap()), "hd-bet:full:tta");
    }

    #[test]
    fn test_parse_hd_bet() {
        let step = hd_bet_tile_step();
        assert_eq!(parse_mask_op("hd-bet").unwrap(), MaskOp::HdBet { patch: None, tta: false, tile_step: step });
        assert_eq!(parse_mask_op("hd-bet:full").unwrap(), MaskOp::hd_bet_default());
        assert_eq!(parse_mask_op("hd-bet:window").unwrap(), MaskOp::HdBet { patch: Some([192, 192, 96]), tta: false, tile_step: step });
        assert_eq!(parse_mask_op("hd-bet:low-memory").unwrap(), MaskOp::HdBet { patch: Some([128, 128, 64]), tta: false, tile_step: step });
        assert_eq!(parse_mask_op("hd-bet:160x160x128:tta").unwrap(), MaskOp::HdBet { patch: Some([160, 160, 128]), tta: true, tile_step: step });
        assert!(parse_mask_op("hd-bet:100x100x100").is_err(), "not a multiple of 32x32x16");
        assert!(parse_mask_op("hd-bet:big").is_err());

        // The sliding-window stride, which used to be silently pinned to qsm-core's default.
        assert_eq!(parse_mask_op("hd-bet:window:step=0.75").unwrap(),
                   MaskOp::HdBet { patch: Some([192, 192, 96]), tta: false, tile_step: 0.75 });
        assert_eq!(parse_mask_op("hd-bet:low-memory:step=1:tta").unwrap(),
                   MaskOp::HdBet { patch: Some([128, 128, 64]), tta: true, tile_step: 1.0 });
        assert!(parse_mask_op("hd-bet:step=0.75").is_err(), "a stride needs a sliding window");
        assert!(parse_mask_op("hd-bet:window:step=0").is_err(), "stride must be > 0");
        assert!(parse_mask_op("hd-bet:window:step=1.5").is_err(), "stride > 1 would leave gaps");
        assert!(parse_mask_op("hd-bet:window:step=half").is_err());

        // Always printed, and what we print parses back to the same op.
        let stepped = MaskOp::HdBet { patch: Some([128, 128, 64]), tta: false, tile_step: 0.75 };
        assert_eq!(format!("{stepped}"), "hd-bet:128x128x64:step=0.75");
        assert_eq!(parse_mask_op(&format!("{stepped}")).unwrap(), stepped);
        let op = MaskOp::HdBet { patch: Some([128, 128, 64]), tta: true, tile_step: step };
        assert_eq!(format!("{op}"), "hd-bet:128x128x64:tta:step=0.5");
        assert_eq!(parse_mask_op(&format!("{op}")).unwrap(), op);
        assert!(op.is_generator());
        assert!(!MaskOp::signal_erode_default().is_generator());
    }

    #[test]
    fn test_parse_rs2_net() {
        let step = rs2_net_tile_step();
        assert_eq!(parse_mask_op("rs2-net").unwrap(), MaskOp::Rs2Net { tta: false, tile_step: step });
        assert_eq!(parse_mask_op("rs2-net:tta").unwrap(), MaskOp::Rs2Net { tta: true, tile_step: step });
        assert_eq!(parse_mask_op("rs2-net:step=0.75").unwrap(), MaskOp::Rs2Net { tta: false, tile_step: 0.75 });
        assert_eq!(parse_mask_op("rs2-net:tta:step=1").unwrap(), MaskOp::Rs2Net { tta: true, tile_step: 1.0 });

        // Same stride rule as hd-bet — they share the parser.
        assert!(parse_mask_op("rs2-net:step=0").is_err(), "stride must be > 0");
        assert!(parse_mask_op("rs2-net:step=1.5").is_err(), "stride > 1 would leave gaps");
        // There is no patch to set: the exported graph is traced at one fixed size.
        assert!(parse_mask_op("rs2-net:128x96x128").is_err());

        // Display states every parameter (it is the mask stage's cache key) and round-trips.
        assert_eq!(format!("{}", MaskOp::rs2_net_default()), "rs2-net:step=0.5");
        for spec in ["rs2-net", "rs2-net:tta", "rs2-net:step=0.75", "rs2-net:tta:step=1"] {
            let op = parse_mask_op(spec).expect(spec);
            let printed = format!("{op}");
            assert_eq!(parse_mask_op(&printed).expect(&printed), op, "round-trip of {spec}");
        }
        // compact_spec drops what is already the default; both spellings mean the same op.
        assert_eq!(MaskOp::rs2_net_default().compact_spec(), "rs2-net");
        assert_eq!(MaskOp::Rs2Net { tta: true, tile_step: 0.75 }.compact_spec(), "rs2-net:tta:step=0.75");

        assert!(MaskOp::rs2_net_default().is_generator());
    }

    #[test]
    fn test_parse_mindgrab() {
        assert_eq!(parse_mask_op("mindgrab").unwrap(), MaskOp::MindGrab { tta: false });
        assert_eq!(parse_mask_op("mindgrab:tta").unwrap(), MaskOp::MindGrab { tta: true });
        assert!(parse_mask_op("mindgrab:step=0.5").is_err(), "no sliding window to set");
        assert!(parse_mask_op("mindgrab:128x128x128").is_err());

        assert_eq!(format!("{}", MaskOp::mindgrab_default()), "mindgrab");
        for spec in ["mindgrab", "mindgrab:tta"] {
            let op = parse_mask_op(spec).expect(spec);
            let printed = format!("{op}");
            assert_eq!(printed, spec);
            assert_eq!(parse_mask_op(&printed).expect(&printed), op, "round-trip of {spec}");
            assert_eq!(op.compact_spec(), spec);
        }
        assert!(MaskOp::mindgrab_default().is_generator());

        // Config files spell it `mindgrab`, like the spec, and may omit `tta`.
        let sec: MaskSection = toml::from_str(
            "input = \"magnitude\"\ngenerator = { op = \"mindgrab\" }\n",
        ).unwrap();
        assert_eq!(sec.generator, MaskOp::mindgrab_default());
        let back = toml::to_string(&sec).unwrap();
        assert!(back.contains("op = \"mindgrab\""), "{back}");
    }

    #[test]
    fn test_mindgrab_preset() {
        let presets = mask_presets();
        let (_, r) = presets.iter().find(|(k, _)| *k == "mindgrab").expect("mindgrab preset");
        assert_eq!(r.sections.len(), 1);
        assert_eq!(r.sections[0].input, MaskingInput::Magnitude);
        assert_eq!(r.sections[0].generator, MaskOp::mindgrab_default());
        assert!(r.sections[0].refinements.is_empty());
        assert!(r.refinements.is_empty());
    }

    /// RS2-Net is the rodent preset.
    #[test]
    fn test_rodent_presets() {
        let presets = mask_presets();
        let by_name = |n: &str| presets.iter().find(|(k, _)| *k == n).map(|(_, r)| r.clone()).expect(n);

        let rs2 = by_name("rs2-net");
        assert_eq!(rs2.sections.len(), 1);
        assert_eq!(rs2.sections[0].generator, MaskOp::rs2_net_default());
        assert!(rs2.sections[0].refinements.is_empty(), "RS2-Net needs no post-processing");
        assert!(presets.iter().all(|(n, _)| *n != "mouse-bet"), "mouse-bet was removed");
    }

    #[test]
    fn test_new_ops_serde_defaults() {
        // Config files may omit parameters; they take qsm-core's defaults.
        let sec: MaskSection = toml::from_str(
            "input = \"magnitude\"\ngenerator = { op = \"hd-bet\" }\nrefinements = [{ op = \"signal-erode\" }]\n",
        ).unwrap();
        assert_eq!(sec.generator, MaskOp::hd_bet_default());
        assert_eq!(sec.refinements, vec![MaskOp::signal_erode_default()]);
        assert_eq!(format!("{sec}"), "magnitude,hd-bet:full,signal-erode:0.80:5:1:12.0:1000");
        // A config written with an explicit patch keeps its sliding window.
        let sec: MaskSection = toml::from_str(
            "input = \"magnitude\"\ngenerator = { op = \"hd-bet\", patch = [192, 192, 96] }\n",
        ).unwrap();
        assert_eq!(sec.generator, MaskOp::HdBet { patch: Some([192, 192, 96]), tta: false, tile_step: 0.5 });
    }

    #[test]
    fn test_parse_unknown_op() {
        assert!(parse_mask_op("invalid:1").is_err());
    }

    #[test]
    fn test_parse_threshold_defaults() {
        // No value → default
        let op = parse_mask_op("threshold").unwrap();
        assert!(matches!(op, MaskOp::Threshold { method: MaskThresholdMethod::Otsu, .. }));
    }

    #[test]
    fn test_mask_op_display() {
        assert_eq!(format!("{}", MaskOp::Threshold { method: MaskThresholdMethod::Otsu, value: None }), "threshold:otsu");
        assert_eq!(format!("{}", MaskOp::Erode { iterations: 2 }), "erode:2");
        assert_eq!(format!("{}", MaskOp::FillHoles { max_size: 0 }), "fill-holes:0");
    }

    #[test]
    fn test_mask_section_display() {
        let section = MaskSection {
            input: MaskingInput::PhaseQuality,
            generator: MaskOp::Threshold { method: MaskThresholdMethod::Otsu, value: None },
            refinements: vec![MaskOp::Dilate { iterations: 1 }, MaskOp::Erode { iterations: 1 }],
        };
        assert_eq!(format!("{}", section), "phase-quality,threshold:otsu,dilate:1,erode:1");
    }

    #[test]
    fn test_default_mask_sections() {
        let sections = default_mask_sections();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].input, MaskingInput::PhaseQuality);
        assert!(sections[0].has_generator());
        assert_eq!(sections[0].refinements.len(), 3);
    }

    /// The whole contract of the compact form: shorter than `Display`, and parses back to the
    /// same op. If those two hold, the command line can use it and the cache key cannot drift.
    #[test]
    fn compact_specs_round_trip_and_are_no_longer() {
        let ops = [
            MaskOp::hd_bet_default(),
            MaskOp::HdBet { patch: None, tta: true, tile_step: hd_bet_default_tile_step() },
            MaskOp::HdBet { patch: Some(MaskOp::hd_bet_default_patch()), tta: false, tile_step: hd_bet_default_tile_step() },
            MaskOp::HdBet { patch: Some(hd_bet_low_memory_patch()), tta: false, tile_step: hd_bet_default_tile_step() },
            MaskOp::HdBet { patch: Some([160, 160, 128]), tta: true, tile_step: 0.75 },
            MaskOp::signal_erode_default(),
            parse_mask_op("signal-erode:0.70").unwrap(),
            parse_mask_op("signal-erode:0.80:5:1:12:500").unwrap(),
            MaskOp::Threshold { method: MaskThresholdMethod::Otsu, value: None },
            MaskOp::Erode { iterations: 2 },
            MaskOp::FillHoles { max_size: 0 },
            MaskOp::bet(0.35),
            MaskOp::Bet { fractional_intensity: 0.35, voxel_scale: 10.0 },
        ];
        for op in ops {
            let compact = op.compact_spec();
            assert_eq!(parse_mask_op(&compact).unwrap_or_else(|e| panic!("{compact}: {e}")), op,
                       "compact form of {op} does not parse back");
            assert!(compact.len() <= format!("{op}").len(), "{compact} is longer than {op}");
        }

        // The two that motivated it: all-default parameters collapse to the bare op name.
        assert_eq!(MaskOp::hd_bet_default().compact_spec(), "hd-bet");
        assert_eq!(MaskOp::signal_erode_default().compact_spec(), "signal-erode");
        assert_eq!(MaskOp::HdBet { patch: Some(hd_bet_low_memory_patch()), tta: false,
                                   tile_step: hd_bet_default_tile_step() }.compact_spec(), "hd-bet:low-memory");
        // Only trailing defaults drop: a changed last field keeps the ones before it.
        assert_eq!(parse_mask_op("signal-erode:0.80:5:1:12:500").unwrap().compact_spec(),
                   "signal-erode:0.80:5:1:12.0:500");
        // Display stays fully explicit — it is the cache key.
        assert_eq!(format!("{}", MaskOp::hd_bet_default()), "hd-bet:full");
    }

    /// The preset list is what `--mask-preset` and the TUI both build from, and the command
    /// generator recognises every entry in it.
    #[test]
    fn every_preset_is_recognised_from_its_config() {
        for (name, recipe) in mask_presets() {
            let masking = crate::config::MaskingConfig {
                sections: recipe.sections.clone(), combine: recipe.combine,
                refinements: recipe.refinements.clone(), ..Default::default()
            };
            assert_eq!(masking_preset_command(&masking), Some((name, None)), "{name}");

            // ...and with every section's input swapped, as `--masking-input` does.
            for input in [MaskingInput::Magnitude, MaskingInput::MagnitudeFirst,
                          MaskingInput::MagnitudeLast, MaskingInput::PhaseQuality] {
                let swapped = crate::config::MaskingConfig {
                    sections: recipe.sections.iter().map(|s| MaskSection { input, ..s.clone() }).collect(),
                    ..masking.clone()
                };
                let (got, got_input) = masking_preset_command(&swapped)
                    .unwrap_or_else(|| panic!("{name} + {input} not recognised"));
                assert_eq!(got, name, "{name} + {input}");
                // An exact match reports no override, whatever the input happens to be.
                assert!(got_input.is_none() || got_input == Some(input), "{name} + {input}");
            }
        }

        // A hand-edited recipe is not a preset.
        let mut masking = crate::config::MaskingConfig::default();
        masking.sections[0].refinements.push(MaskOp::Erode { iterations: 7 });
        assert_eq!(masking_preset_command(&masking), None);
    }

    #[test]
    fn mask_combine_parses_and_round_trips() {
        assert_eq!(parse_mask_combine("or"), Some(MaskCombine::Or));
        assert_eq!(parse_mask_combine("and"), Some(MaskCombine::And));
        assert_eq!(parse_mask_combine(" and "), Some(MaskCombine::And));
        assert_eq!(parse_mask_combine("xor"), None);
        assert_eq!(MaskCombine::default(), MaskCombine::Or, "OR stays the historical default");
        for c in [MaskCombine::Or, MaskCombine::And] {
            assert_eq!(parse_mask_combine(&format!("{c}")), Some(c));
        }
    }

    #[test]
    fn mask_combine_accumulates_union_and_intersection() {
        let a = [1u8, 1, 0, 0];
        let b = [1u8, 0, 1, 0];

        let mut acc = a;
        MaskCombine::Or.accumulate(&mut acc, &b);
        assert_eq!(acc, [1, 1, 1, 0]);

        let mut acc = a;
        MaskCombine::And.accumulate(&mut acc, &b);
        assert_eq!(acc, [1, 0, 0, 0]);
    }

    /// The consensus recipe: BET on the magnitude intersected with thresholded phase quality,
    /// with the intersection's holes filled afterwards.
    #[test]
    fn bet_and_phase_recipe_is_an_intersection_with_post_combine_steps() {
        let r = bet_and_phase_mask_recipe();
        assert_eq!(r.combine, MaskCombine::And);
        assert_eq!(r.sections.len(), 2);
        assert_eq!(r.sections[0].input, MaskingInput::MagnitudeFirst);
        assert!(matches!(r.sections[0].generator, MaskOp::Bet { .. }));
        assert_eq!(r.sections[1].input, MaskingInput::PhaseQuality);
        assert!(matches!(r.sections[1].generator, MaskOp::Threshold { method: MaskThresholdMethod::Otsu, .. }));
        // Hole-filling has to happen after the intersection — that is the whole point of the
        // post-combine list, since fill-holes does not commute with an intersection.
        assert_eq!(r.refinements, vec![MaskOp::FillHoles { max_size: 0 }, MaskOp::Erode { iterations: 1 }]);

        assert_eq!(MaskRecipe::from_sections(default_mask_sections()).combine, MaskCombine::Or);
        assert!(MaskRecipe::from_sections(default_mask_sections()).refinements.is_empty());
    }

    /// The reliable-pass default has to be the same recipe on both sides of the bridge — qsm-core
    /// owns it for qsmbly, this crate owns it for the CLI and TUI, and a drift between them would
    /// mean `--two-pass` reconstructed different regions in the browser and on the command line.
    #[test]
    fn two_pass_default_matches_qsm_core() {
        assert_eq!(
            crate::to_mask_sections(&default_two_pass_sections(), &Default::default()),
            qsm_core::pipeline::default_reliable_sections(),
        );
    }

    /// Filling or closing here would make the reliable mask a copy of the main one, and the second
    /// reconstruction pure wasted time.
    #[test]
    fn two_pass_default_keeps_its_holes() {
        let sections = default_two_pass_sections();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].input, MaskingInput::PhaseQuality);
        assert!(sections[0].refinements.is_empty());
    }

    #[test]
    fn test_parse_masking_input() {
        assert_eq!(parse_masking_input("phase-quality"), Some(MaskingInput::PhaseQuality));
        assert_eq!(parse_masking_input("magnitude"), Some(MaskingInput::Magnitude));
        assert_eq!(parse_masking_input("magnitude-first"), Some(MaskingInput::MagnitudeFirst));
        assert_eq!(parse_masking_input("magnitude-last"), Some(MaskingInput::MagnitudeLast));
        assert_eq!(parse_masking_input("invalid"), None);
    }
}
