//! `qsmxt mask`: build, refine and combine binary masks from the command line.
//!
//! Every subcommand is the first link of a chain: it does its own operation, then applies the
//! `--op` refinements in order. What each op *means* is defined once, in qsm-core's
//! `apply_mask_ops` / `build_mask_section` — the same code the pipeline runs — so a mask built
//! here matches the one a `--mask` section would produce.

use log::info;
use qsm_core::io::NiftiData;
use qsm_core::pipeline::config::ScanMetadata;
use super::common::{load_nifti, load_nifti_4d, save_mask};
use crate::cli::{MaskCombineCliArgs, MaskCommand, MaskCommonArgs, MaskPresetArgs};
use qsmxt_io::error::QsmxtError;
use crate::cli::mask_preset_recipe;
use qsmxt_engine::{parse_mask_op, to_mask_ops, to_mask_sections, to_scan_metadata, MaskCombine, MaskOp, MaskRecipe, MaskSection, MaskingInput};

/// qsm-core's view of a volume: the mask ops need dims and voxel size, and MindGrab the affine.
fn scan_meta(nifti: &NiftiData) -> ScanMetadata {
    to_scan_metadata(nifti.dims, nifti.voxel_size, &[], 0.0, (0.0, 0.0, 1.0), Some(nifti.affine))
}

fn dims_str(nifti: &NiftiData) -> String {
    format!("{}x{}x{}", nifti.dims.0, nifti.dims.1, nifti.dims.2)
}

/// The image a generating subcommand reads: a 3-D image as it is, or a 4-D multi-echo magnitude
/// combined over its echoes by root-sum-of-squares, as `qsmxt run` combines the echoes for a
/// `magnitude` mask section (and as HD-BET's own pipeline does).
fn load_image(path: &std::path::Path) -> qsmxt_io::Result<NiftiData> {
    let multi = load_nifti_4d(path)?;
    let mut nifti = multi.geometry_reference();
    nifti.data = match multi.echoes.len() {
        1 => multi.echoes.into_iter().next().expect("one echo"),
        n => {
            info!("{}: {n} echoes, combined by root-sum-of-squares", path.display());
            let echoes: Vec<&[f64]> = multi.echoes.iter().map(Vec::as_slice).collect();
            qsm_core::pipeline::rss_combine(&echoes)
                .map_err(|e| QsmxtError::Config(format!("{}: {e}", path.display())))?
        }
    };
    Ok(nifti)
}

/// A binary mask (thresholded at 0.5). A 4-D file is refused: a mask has one volume, and reading
/// only the first of several would silently drop the rest.
fn load_mask(path: &std::path::Path) -> qsmxt_io::Result<(Vec<u8>, NiftiData)> {
    let multi = load_nifti_4d(path)?;
    if multi.echoes.len() > 1 {
        return Err(QsmxtError::Config(format!(
            "{} has {} volumes, but a mask has one", path.display(), multi.echoes.len())));
    }
    let mut nifti = multi.geometry_reference();
    nifti.data = multi.echoes.into_iter().next().expect("one volume");
    let mask = nifti.data.iter().map(|&v| u8::from(v > 0.5)).collect();
    Ok((mask, nifti))
}

/// Fetch the weights of any deep-learning op (HD-BET) before running, with a progress bar — or
/// fail clearly on a build without the `dl` feature.
fn prefetch_dl_weights(ops: &[MaskOp]) -> qsmxt_io::Result<()> {
    for id in to_mask_ops(ops, &Default::default()).iter().filter_map(|op| op.dl_model_id()) {
        qsmxt_io::pipeline::runner::prefetch_weights(id, id)?;
    }
    Ok(())
}

/// Apply refinements in order through qsm-core. `magnitude` is what `signal-erode` gates on;
/// the generating subcommands pass their input (it is the magnitude), the mask-to-mask ones
/// pass what `--magnitude` gave them, if anything.
fn refine(mask: Vec<u8>, ops: &[MaskOp], reference: &NiftiData, magnitude: Option<&[f64]>) -> qsmxt_io::Result<Vec<u8>> {
    if let Some(op) = ops.iter().find(|op| op.is_generator()) {
        return Err(QsmxtError::Config(format!(
            "--op {op} creates a mask rather than refining one; use the matching `qsmxt mask` subcommand",
        )));
    }
    if magnitude.is_none() && ops.iter().any(|op| matches!(op, MaskOp::SignalErode { .. })) {
        return Err(QsmxtError::Config(
            "--op signal-erode needs the magnitude: use it with the otsu/value/percentile/bet/hd-bet \
             subcommands, whose input is the magnitude image, or pass --magnitude to `mask and`/`mask or`".into(),
        ));
    }
    if magnitude.is_none() && ops.iter().any(|op| matches!(op, MaskOp::MinIntensity { .. })) {
        return Err(QsmxtError::Config(
            "--op min-intensity needs the image whose intensity it reads: use it with the \
             otsu/value/percentile/bet/hd-bet/preset subcommands, or pass --magnitude to `mask and`/`mask or`".into(),
        ));
    }
    if ops.is_empty() {
        return Ok(mask);
    }
    prefetch_dl_weights(ops)?;
    // Only generators read `input_data`, and they were rejected above.
    qsm_core::pipeline::apply_mask_ops(mask, &to_mask_ops(ops, &Default::default()), magnitude.unwrap_or(&[]), magnitude, &scan_meta(reference))
        .map_err(|e| QsmxtError::Config(format!("{e}")))
}

/// Parse and apply the `--op` chain.
fn refine_with(mask: Vec<u8>, ops: &[String], reference: &NiftiData, magnitude: Option<&[f64]>) -> qsmxt_io::Result<Vec<u8>> {
    let parsed = ops.iter().map(|s| parse_mask_op(s)).collect::<Result<Vec<_>, _>>()?;
    refine(mask, &parsed, reference, magnitude)
}

/// The BET settings of a subcommand: QSMxT's, with its `--bet-*` flags applied as `qsmxt run`
/// applies them.
fn bet_config(settings: &[qsmxt_engine::schema::cli_apply::Given]) -> qsmxt_io::Result<qsmxt_engine::BetConfig> {
    let mut cfg = qsmxt_engine::PipelineConfig::default();
    qsmxt_io::settings::apply(&mut cfg, settings)?;
    Ok(cfg.bet)
}

/// A generating subcommand: run `generator` on the input image, then the `--op` chain. The input
/// doubles as the magnitude for `bet`/`hd-bet`/`signal-erode`, which is right when it is one.
fn generate(common: &MaskCommonArgs, generator: MaskOp, bet: &qsmxt_engine::BetConfig) -> qsmxt_io::Result<()> {
    let nifti = load_image(&common.input)?;
    if let MaskOp::Threshold { method: qsmxt_engine::MaskThresholdMethod::Otsu, .. } = &generator {
        info!("Otsu threshold: {:.4}", qsm_core::utils::otsu_threshold(&nifti.data, 256));
    }
    info!("{} ({})", generator, dims_str(&nifti));
    prefetch_dl_weights(std::slice::from_ref(&generator))?;
    let section = MaskSection { input: MaskingInput::Magnitude, generator, refinements: vec![] };
    let core = to_mask_sections(&[section], bet);
    let mask = qsm_core::pipeline::build_mask_section(&core[0], &[], &[&nifti.data], &scan_meta(&nifti))
        .map_err(|e| QsmxtError::Config(format!("{e}")))?;
    let mask = refine_with(mask, &common.ops, &nifti, Some(&nifti.data))?;
    save_and_log(common, &mask, &nifti)
}

/// A mask-to-mask subcommand: `op` on the input mask, then the `--op` chain.
fn refine_file(common: &MaskCommonArgs, op: MaskOp) -> qsmxt_io::Result<()> {
    let (mask, nifti) = load_mask(&common.input)?;
    info!("{} ({})", op, dims_str(&nifti));
    let mut ops = vec![op];
    ops.extend(common.ops.iter().map(|s| parse_mask_op(s)).collect::<Result<Vec<_>, _>>()?);
    let mask = refine(mask, &ops, &nifti, None)?;
    save_and_log(common, &mask, &nifti)
}

/// The HD-BET op for `qsmxt mask hd-bet` (`--patch` wins over `--low-memory`, which wins over
/// `--window`; any of them, or `--tile-step`, selects the sliding window).
fn hd_bet_op(args: &crate::cli::MaskHdBetArgs) -> qsmxt_io::Result<MaskOp> {
    let mut spec = String::from("hd-bet");
    if let Some(p) = &args.patch {
        spec += &format!(":{p}");
    } else if args.low_memory {
        spec += ":low-memory";
    } else if args.window || args.tile_step.is_some() {
        spec += ":window";
    }
    if args.tta { spec += ":tta"; }
    if let Some(step) = args.tile_step { spec += &format!(":step={step}"); }
    Ok(parse_mask_op(&spec)?)
}

/// Build the `rs2-net` op from its flags, through the same parser the `--mask` strings use, so
/// the flags and the spec cannot drift.
fn rs2_net_op(args: &crate::cli::MaskRs2NetArgs) -> qsmxt_io::Result<MaskOp> {
    let mut spec = String::from("rs2-net");
    if args.tta { spec += ":tta"; }
    if let Some(step) = args.tile_step { spec += &format!(":step={step}"); }
    Ok(parse_mask_op(&spec)?)
}

/// Build the `mindgrab` op from its flags, through the same parser the `--mask` strings use.
fn mindgrab_op(args: &crate::cli::MaskMindGrabArgs) -> qsmxt_io::Result<MaskOp> {
    Ok(parse_mask_op(if args.tta { "mindgrab:tta" } else { "mindgrab" })?)
}

/// Run a whole `--mask-preset` recipe on files: each section reads the input image, or
/// `--quality` for the phase-quality sections when it is given; the sections fold with the
/// recipe's combine mode; the recipe's own refinements run on the result, then the `--op` chain.
fn preset(args: &MaskPresetArgs, recipe: MaskRecipe) -> qsmxt_io::Result<()> {
    let magnitude = load_image(&args.common.input)?;
    let quality = args.quality.as_deref().map(load_nifti).transpose()?;
    if let Some(q) = &quality {
        if q.dims != magnitude.dims {
            return Err(QsmxtError::Config(format!(
                "--quality {} is {:?} but {} is {:?}",
                args.quality.as_ref().unwrap().display(), q.dims, args.common.input.display(), magnitude.dims,
            )));
        }
    }

    let meta = scan_meta(&magnitude);
    let core = to_mask_sections(&recipe.sections, &bet_config(&args.settings.0)?);
    let mut combined: Option<Vec<u8>> = None;
    for (section, core_section) in recipe.sections.iter().zip(&core) {
        let (image, what): (&[f64], &str) = match (section.input, &quality) {
            (MaskingInput::PhaseQuality, Some(q)) => (&q.data, "the phase-quality map"),
            (MaskingInput::PhaseQuality, None) => (&magnitude.data, "the input image (no --quality given)"),
            _ => (&magnitude.data, "the input image"),
        };
        info!("{} of {}", section.generator, what);
        prefetch_dl_weights(&section.all_ops())?;
        // The image is given rather than built from echoes (a `--quality` map stands in for the
        // phase-quality input), so the section's ops run on it directly — which is what
        // `build_mask_section` does with the image it builds.
        let n = magnitude.data.len();
        let mask = qsm_core::pipeline::apply_mask_ops(
            vec![1u8; n], &core_section.all_ops(), image, Some(&magnitude.data), &meta)
            .map_err(|e| QsmxtError::Config(format!("{e}")))?;
        combined = Some(match combined {
            None => mask,
            Some(mut acc) => { recipe.combine.accumulate(&mut acc, &mask); acc }
        });
    }
    let mask = combined.expect("presets have at least one section");
    if recipe.sections.len() > 1 {
        info!("Combined {} sections with {}", recipe.sections.len(), recipe.combine);
    }
    let mut mask = refine(mask, &recipe.refinements, &magnitude, Some(&magnitude.data))?;
    if let Some(path) = &args.phase {
        leave_out_scanner_masked(&mut mask, path, &magnitude)?;
    }
    let mask = refine_with(mask, &args.common.ops, &magnitude, Some(&magnitude.data))?;
    save_and_log(&args.common, &mask, &magnitude)
}

/// `--phase`: the voxels where the scanner wrote no phase leave the mask, as they leave every
/// recipe's mask in `qsmxt run` (qsmxt-engine's `stages::mask::ScannerMasked`).
fn leave_out_scanner_masked(mask: &mut [u8], path: &std::path::Path, reference: &NiftiData) -> qsmxt_io::Result<()> {
    let phase = load_nifti_4d(path)?;
    let dims = phase.geometry_reference().dims;
    if dims != reference.dims {
        return Err(QsmxtError::Config(format!(
            "--phase {} is {:?} but the input image is {:?}", path.display(), dims, reference.dims,
        )));
    }
    let echoes: Vec<&[f64]> = phase.echoes.iter().map(|e| e.as_slice()).collect();
    let found = qsm_core::mask::scanner_masked_phase(&echoes);
    let mut removed = 0;
    for (m, &has_data) in mask.iter_mut().zip(&found.has_data) {
        if *m != 0 && has_data == 0 {
            *m = 0;
            removed += 1;
        }
    }
    if found.n_masked > 0 {
        info!("{:.1} % of the field of view has no phase (written by the scanner as a constant): {removed} voxels left out of the mask",
              100.0 * found.n_masked as f64 / mask.len().max(1) as f64);
    }
    Ok(())
}

/// Fold masks together with `mode`, then apply `--op` refinements to the result — the standalone
/// form of what `qsmxt run --mask-combine` does between `--mask` sections.
fn combine(args: MaskCombineCliArgs, mode: MaskCombine) -> qsmxt_io::Result<()> {
    let (mut combined, reference) = load_mask(&args.inputs[0])?;
    for path in &args.inputs[1..] {
        let (mask, nifti) = load_mask(path)?;
        if nifti.dims != reference.dims {
            return Err(QsmxtError::Config(format!(
                "{} is {:?} but {} is {:?} — masks must be on the same grid",
                args.inputs[0].display(), reference.dims, path.display(), nifti.dims,
            )));
        }
        mode.accumulate(&mut combined, &mask);
    }

    // Only `signal-erode` reads it, and only if asked for.
    let magnitude = args.magnitude.as_deref().map(load_image).transpose()?;
    if let Some(mag) = &magnitude {
        if mag.dims != reference.dims {
            return Err(QsmxtError::Config(format!(
                "--magnitude {} is {:?} but the masks are {:?}",
                args.magnitude.as_ref().unwrap().display(), mag.dims, reference.dims,
            )));
        }
    }

    let before: usize = combined.iter().map(|&m| m as usize).sum();
    info!("Combined {} masks with {} ({} voxels)", args.inputs.len(), mode, before);
    let mask = refine_with(combined, &args.ops, &reference, magnitude.as_ref().map(|m| m.data.as_slice()))?;

    save_mask(&args.output, &mask, &reference)?;
    log_saved(&args.output, &mask);
    Ok(())
}

pub fn execute(cmd: MaskCommand) -> qsmxt_io::Result<()> {
    use qsmxt_engine::MaskThresholdMethod;
    match cmd {
        MaskCommand::Otsu(args) => generate(&args.common, MaskOp::Threshold { method: MaskThresholdMethod::Otsu, value: None }, &bet_config(&[])?),
        MaskCommand::Value(args) => generate(&args.common, MaskOp::Threshold { method: MaskThresholdMethod::Fixed, value: Some(args.threshold) }, &bet_config(&[])?),
        MaskCommand::StiGui(args) => generate(&args.common, MaskOp::Threshold { method: MaskThresholdMethod::StiGui, value: None }, &bet_config(&[])?),
        MaskCommand::Percentile(args) => generate(&args.common, MaskOp::Threshold { method: MaskThresholdMethod::Percentile, value: Some(args.percentile) }, &bet_config(&[])?),
        MaskCommand::Bet(args) => generate(&args.common, MaskOp::Bet {
            fractional_intensity: args.fractional_intensity,
            voxel_scale: args.voxel_scale,
        }, &bet_config(&args.settings.0)?),
        MaskCommand::HdBet(args) => { let op = hd_bet_op(&args)?; generate(&args.common, op, &bet_config(&[])?) }
        MaskCommand::Rs2Net(args) => { let op = rs2_net_op(&args)?; generate(&args.common, op, &bet_config(&[])?) }
        MaskCommand::Mindgrab(args) => { let op = mindgrab_op(&args)?; generate(&args.common, op, &bet_config(&[])?) }
        MaskCommand::Preset(args) => { let recipe = mask_preset_recipe(args.preset)?; preset(&args, recipe) }
        MaskCommand::Robust(args) => preset(
            &MaskPresetArgs { preset: crate::cli::MaskPresetArg::RobustThreshold, common: args.common, quality: None, phase: None, settings: Default::default() },
            mask_preset_recipe(crate::cli::MaskPresetArg::RobustThreshold)?,
        ),
        MaskCommand::Erode(args) => refine_file(&args.common, MaskOp::Erode { iterations: args.iterations }),
        MaskCommand::Dilate(args) => refine_file(&args.common, MaskOp::Dilate { iterations: args.iterations }),
        MaskCommand::Close(args) => refine_file(&args.common, MaskOp::Close { radius: args.radius }),
        MaskCommand::Majority(args) => refine_file(&args.common, MaskOp::Majority),
        MaskCommand::LargestComponent(args) => refine_file(&args.common, MaskOp::LargestComponent),
        MaskCommand::Imfill(args) => refine_file(&args.common, MaskOp::Imfill),
        MaskCommand::FillHoles(args) => refine_file(&args.common, MaskOp::FillHoles { max_size: args.max_size }),
        MaskCommand::Smooth(args) => refine_file(&args.common, MaskOp::GaussianSmooth { sigma_mm: args.sigma }),
        MaskCommand::And(args) => combine(args, MaskCombine::And),
        MaskCommand::Or(args) => combine(args, MaskCombine::Or),
        MaskCommand::Preview(args) => super::mask_preview::execute(args),
    }
}

fn log_saved(path: &std::path::Path, mask: &[u8]) {
    let count: usize = mask.iter().map(|&m| m as usize).sum();
    info!("Mask saved to {} ({} voxels, {:.1}%)", path.display(), count, 100.0 * count as f64 / mask.len() as f64);
}

fn save_and_log(common: &MaskCommonArgs, mask: &[u8], nifti: &NiftiData) -> qsmxt_io::Result<()> {
    save_mask(&common.output, mask, nifti)?;
    log_saved(&common.output, mask);
    Ok(())
}
