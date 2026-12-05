//! Results sets that build on other results sets (QSMxT#697): a pipeline that needs an output it
//! does not make itself takes it from another set of the same dataset, through the shared step
//! store, instead of recomputing it.
//!
//! - A **need** ([`Need`]) is what a pipeline reads that its own steps do not write: a
//!   susceptibility map (with the steps that made it: mask, fields, χ support), a segmentation,
//!   a brain mask, or R2*/T2*. A set's configuration names the set each need comes from
//!   ([`crate::config::PipelineConfig::sources`], `qsmxt run --from need=set`).
//! - A **building block** ([`Block`]) is a pipeline of one kind that makes only its own outputs
//!   (`qsmxt run --pipeline segmentation`, `chi-separation`, `analysis`, …). Any pipeline can
//!   still make everything in one run; blocks only switch the outputs, never a method's settings.
//! - The front end resolves each source to the items the source set's steps wrote for a run, and
//!   gives them to the plan as [`crate::scan::ScanFacts::sourced`]: the load step writes them, the
//!   steps that would make them are left out ([`crate::plan`]), and every step that reads one is
//!   keyed on the step that made it, as in the set that made it.

use crate::config::PipelineConfig;
use crate::plan::{Pass, Stage};

/// What a pipeline can take from another results set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
pub enum Need {
    /// The susceptibility map, with its mask, fields and χ support (D4: a χ source brings its own
    /// mask).
    Chi,
    Segmentation,
    /// The brain mask alone (overrides the one a χ source brings).
    Mask,
    /// R2* and T2*.
    R2star,
}

impl Need {
    pub const ALL: [Need; 4] = [Need::Chi, Need::Segmentation, Need::Mask, Need::R2star];

    /// Its name in `--from` and in `[sources]`.
    pub fn id(self) -> &'static str {
        match self {
            Need::Chi => "chi",
            Need::Segmentation => "segmentation",
            Need::Mask => "mask",
            Need::R2star => "r2star",
        }
    }

    pub fn from_id(id: &str) -> Option<Need> {
        let id = id.trim().to_lowercase();
        Need::ALL.into_iter().find(|n| n.id() == id || (id == "qsm" && *n == Need::Chi) || (id == "dseg" && *n == Need::Segmentation))
    }

    /// What it is, in a sentence ("a susceptibility map").
    pub fn label(self) -> &'static str {
        match self {
            Need::Chi => "a susceptibility map",
            Need::Segmentation => "a segmentation",
            Need::Mask => "a brain mask",
            Need::R2star => "an R2* map",
        }
    }

    /// What a chooser calls it ("χ from").
    pub fn short(self) -> &'static str {
        match self {
            Need::Chi => "χ",
            Need::Segmentation => "Segmentation",
            Need::Mask => "Brain mask",
            Need::R2star => "R2*",
        }
    }

    /// Whether several sets can be given (analysis over several χ maps).
    pub fn many(self) -> bool {
        self == Need::Chi
    }

    /// The steps of the source set whose outputs this need brings.
    pub fn stages(self) -> Vec<Stage> {
        match self {
            Need::Chi => {
                let mut s = vec![Stage::FieldMap, Stage::TwoPassCombination, Stage::Reference, Stage::SinglePassReference];
                for p in [Pass::Main, Pass::Reliable] {
                    s.extend([Stage::Mask(p), Stage::BackgroundRemoval(p), Stage::Inversion(p), Stage::Tgv(p), Stage::Qsmart(p)]);
                }
                s
            }
            Need::Segmentation => vec![Stage::Segmentation],
            Need::Mask => vec![Stage::Mask(Pass::Main)],
            Need::R2star => vec![Stage::Relaxometry],
        }
    }

    /// Whether a set's configuration makes what this need takes from it.
    pub fn made_by(self, config: &PipelineConfig) -> bool {
        let p = &config.pipeline;
        match self {
            Need::Chi => p.do_qsm,
            Need::Segmentation => p.do_segmentation,
            Need::Mask => p.do_qsm || p.do_swi || p.do_r2starmap || p.do_t2starmap || p.do_chi_separation,
            Need::R2star => p.do_r2starmap || p.do_t2starmap,
        }
    }
}

/// The sets `config` takes `need` from.
pub fn sources(config: &PipelineConfig, need: Need) -> &[String] {
    config.sources.get(need.id()).map_or(&[], Vec::as_slice)
}

/// Whether `config` takes `need` from another set.
pub fn sourced(config: &PipelineConfig, need: Need) -> bool {
    !sources(config, need).is_empty()
}

/// `--from need=set[,set…]`, added to `config`'s sources. Refused for an unknown need, no set,
/// or several sets for a need that takes one.
pub fn add_from(config: &mut PipelineConfig, arg: &str) -> Result<(), String> {
    let Some((need, sets)) = arg.split_once('=') else {
        return Err(format!("--from {arg}: give the need and the results set, as NEED=SET (e.g. chi=medi-toolbox)"));
    };
    let Some(n) = Need::from_id(need) else {
        let ids: Vec<&str> = Need::ALL.iter().map(|n| n.id()).collect();
        return Err(format!("--from {arg}: there is no need '{need}'; choose one of {}", ids.join(", ")));
    };
    let mut slugs = Vec::new();
    for s in sets.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let slug = crate::saved_pipeline::slug(s).map_err(|e| format!("--from {arg}: {e}"))?;
        if !slugs.contains(&slug) {
            slugs.push(slug);
        }
    }
    if slugs.is_empty() {
        return Err(format!("--from {arg}: name the results set to take {} from", n.label()));
    }
    if slugs.len() > 1 && !n.many() {
        return Err(format!("--from {arg}: {} is taken from one results set", n.label()));
    }
    config.sources.insert(n.id().to_string(), slugs);
    Ok(())
}

/// The `--from` arguments that give `config`'s sources, for a generated command.
pub fn from_args(config: &PipelineConfig) -> Vec<String> {
    config.sources.iter().filter(|(_, v)| !v.is_empty()).map(|(n, v)| format!("{n}={}", v.join(","))).collect()
}

/// A pipeline of one kind that makes only its own outputs (`qsmxt run --pipeline <id>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Block {
    Segmentation,
    R2star,
    Swi,
    Smwi,
    ChiSeparation,
    Analysis,
}

impl Block {
    pub const ALL: [Block; 6] = [Block::Segmentation, Block::R2star, Block::Swi, Block::Smwi, Block::ChiSeparation, Block::Analysis];

    pub fn id(self) -> &'static str {
        match self {
            Block::Segmentation => "segmentation",
            Block::R2star => "r2star",
            Block::Swi => "swi",
            Block::Smwi => "smwi",
            Block::ChiSeparation => "chi-separation",
            Block::Analysis => "analysis",
        }
    }

    pub fn from_id(id: &str) -> Option<Block> {
        let id = id.trim().to_lowercase();
        Block::ALL.into_iter().find(|b| b.id() == id || (id == "chisep" && *b == Block::ChiSeparation))
    }

    /// What a front end calls it ("Segmentation", "R2*/T2*").
    pub fn label(self) -> &'static str {
        match self {
            Block::Segmentation => "Segmentation",
            Block::R2star => "R2*/T2*",
            Block::Swi => "SWI",
            Block::Smwi => "SMWI",
            Block::ChiSeparation => "χ-separation",
            Block::Analysis => "Analysis",
        }
    }

    /// The block's outputs on, every other output off. A method's settings stay as they are.
    pub fn apply(self, config: &mut PipelineConfig) {
        let p = &mut config.pipeline;
        p.do_qsm = false;
        p.do_swi = false;
        p.do_smwi = false;
        p.do_segmentation = false;
        p.do_analysis = false;
        p.do_t2starmap = false;
        p.do_r2starmap = false;
        p.do_r2map = false;
        p.do_r2primemap = false;
        p.do_chi_separation = false;
        p.do_magnitude = false;
        match self {
            Block::Segmentation => p.do_segmentation = true,
            Block::R2star => {
                p.do_r2starmap = true;
                p.do_t2starmap = true;
            }
            Block::Swi => p.do_swi = true,
            Block::Smwi => p.do_smwi = true,
            Block::ChiSeparation => p.do_chi_separation = true,
            Block::Analysis => p.do_analysis = true,
        }
    }

    /// What the block reads that it does not make, each with whether it must come from another
    /// set (`true`) or may (`false`: the block makes it from the scan otherwise).
    pub fn needs(self) -> Vec<(Need, bool)> {
        match self {
            Block::Segmentation => vec![],
            Block::R2star | Block::Swi => vec![(Need::Mask, false)],
            Block::Smwi | Block::ChiSeparation => vec![(Need::Chi, true)],
            Block::Analysis => vec![(Need::Chi, true), (Need::Segmentation, true)],
        }
    }
}

/// What `config` (as given, before the outputs other settings need are turned on) reads that it
/// does not make: each need, with whether it must come from another set. A configuration that
/// makes everything itself (any monolithic pipeline) needs nothing.
pub fn needs(config: &PipelineConfig) -> Vec<(Need, bool)> {
    let p = &config.pipeline;
    let s = &config.separation;
    let mut out = Vec::new();
    let chi_read = p.do_chi_separation || p.do_smwi || p.do_analysis;
    let other_map = p.do_r2starmap || p.do_t2starmap || p.do_r2map || p.do_r2primemap || p.do_chi_separation;
    if !p.do_qsm && s.custom_qsm_tool.is_none() && chi_read {
        out.push((Need::Chi, !(p.do_analysis && other_map && !p.do_smwi && !p.do_chi_separation)));
    }
    if p.do_analysis && !p.do_segmentation && config.segmentation.custom_dseg_tool.is_none() {
        out.push((Need::Segmentation, true));
    }
    if !p.do_qsm && config.masking.custom_mask_tool.is_none()
        && (p.do_swi || p.do_r2starmap || p.do_t2starmap || p.do_chi_separation)
        && !out.iter().any(|(n, _)| *n == Need::Chi)
    {
        out.push((Need::Mask, false));
    }
    out
}

/// The sentence a set's methods text opens with for each set it builds on.
pub fn methods_sentences(config: &PipelineConfig) -> Vec<String> {
    let quoted = |v: &[String]| v.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(", ");
    let mut out = Vec::new();
    let chi = sources(config, Need::Chi);
    let seg = sources(config, Need::Segmentation);
    if config.pipeline.do_analysis && !chi.is_empty() && !seg.is_empty() {
        let what = if chi.len() > 1 { format!("The susceptibility maps of results sets {}", quoted(chi)) }
            else { format!("The susceptibility maps of results set {}", quoted(chi)) };
        out.push(format!("{what} were each summarised within every structure of the segmentation from results set {} \
            in this dataset (see their methods).", quoted(seg)));
    } else {
        if !chi.is_empty() {
            out.push(format!("Susceptibility maps, with their brain masks, were taken from results set {} in this dataset \
                (see its methods).", quoted(chi)));
        }
        if !seg.is_empty() {
            out.push(format!("The segmentation was taken from results set {} in this dataset.", quoted(seg)));
        }
    }
    let mask = sources(config, Need::Mask);
    if !mask.is_empty() {
        out.push(format!("The brain mask was taken from results set {} in this dataset.", quoted(mask)));
    }
    let r2s = sources(config, Need::R2star);
    if !r2s.is_empty() {
        out.push(format!("R2* and T2* maps were taken from results set {} in this dataset.", quoted(r2s)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--from` names a need and its sets by slug; several only where a need takes several.
    #[test]
    fn from_names_a_need_and_its_sets() {
        let mut c = PipelineConfig::default();
        add_from(&mut c, "chi=MEDI toolbox, rts").unwrap();
        add_from(&mut c, "segmentation=seg").unwrap();
        assert_eq!(sources(&c, Need::Chi), ["medi-toolbox", "rts"]);
        assert_eq!(from_args(&c), ["chi=medi-toolbox,rts", "segmentation=seg"]);
        assert!(add_from(&mut c, "segmentation=a,b").is_err());
        assert!(add_from(&mut c, "phase=a").is_err());
        assert!(add_from(&mut c, "chi").is_err());
    }

    /// A building block switches its outputs only, and needs what it reads; a monolithic
    /// configuration needs nothing.
    #[test]
    fn a_block_needs_what_it_reads() {
        assert!(needs(&PipelineConfig::default()).is_empty());
        let mut c = PipelineConfig::default();
        Block::Analysis.apply(&mut c);
        assert_eq!(needs(&c), [(Need::Chi, true), (Need::Segmentation, true)]);
        Block::ChiSeparation.apply(&mut c);
        assert_eq!(needs(&c), [(Need::Chi, true)]);
        Block::Segmentation.apply(&mut c);
        assert!(needs(&c).is_empty());
        Block::R2star.apply(&mut c);
        assert_eq!(needs(&c), [(Need::Mask, false)]);
        assert_eq!(Block::from_id("chi-separation"), Some(Block::ChiSeparation));
    }

    /// A set built on another's χ and segmentation plans no mask, reconstruction or
    /// segmentation of its own: the load step writes what it takes, and the statistics read it.
    #[test]
    fn a_sourced_item_is_written_by_the_load_step_and_not_made_again() {
        use crate::store::Item;
        let mut c = PipelineConfig::default();
        Block::Analysis.apply(&mut c);
        add_from(&mut c, "chi=a").unwrap();
        add_from(&mut c, "segmentation=b").unwrap();
        let mut facts = crate::plan::tests::facts();
        facts.sourced = vec![Item::BrainMask, Item::Chi, Item::ChiSupport, Item::Segmentation, Item::SegmentationLabels];
        let plan = crate::plan::plan(&c, &facts);
        let names: Vec<String> = plan.steps.iter().map(|s| s.name.clone()).collect();
        for absent in ["mask", "segmentation", "invert", "reference"] {
            assert!(!names.contains(&absent.to_string()), "{absent} in {names:?}");
        }
        assert!(!plan.config.pipeline.do_qsm && !plan.config.pipeline.do_segmentation, "nothing turned on for the sourced needs");
        let load = plan.steps.iter().find(|s| s.name == "load").unwrap();
        assert!(load.outputs.contains(&Item::Chi) && load.outputs.contains(&Item::Segmentation));
        let analysis = plan.steps.iter().find(|s| s.name == "analysis").expect("analysis planned");
        assert!(analysis.reads.contains(&Item::Chi) && analysis.reads.contains(&Item::Segmentation));
        let out = plan.steps.iter().find(|s| s.name == "output_space").unwrap();
        assert!(!out.outputs.contains(&Item::Chi), "a sourced map is not published again");
        assert!(crate::methods::generate_methods(&c).contains("results set 'a'"));
    }
}
