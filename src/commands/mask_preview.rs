//! `qsmxt mask preview`: a run's mask, previewed as its recipe is designed.
//!
//! It reads one JSON request a line on stdin and answers each with one JSON line on stdout; the
//! log goes to stderr. On start it says it is ready, with the runs, the mask schema
//! ([`qsmxt_engine::schema::mask_schema`]) and the recipe the configuration starts with:
//!
//! ```json
//! {"event":"ready","runs":["sub-1_..."],"run":"sub-1_...","schema":{…},"masking":{…},"command":"qsmxt run …"}
//! ```
//!
//! A request gives what to preview: the whole configuration (`settings`, a configuration in its
//! own form, as the TUI sends it in its `tui_mask` event; in place of the base), `qsmxt run` flags
//! on top (`flags`), the recipe in the
//! configuration's own form (`masking`: `sections`, `combine`, `refinements`; overrides the
//! flags'), how much of it (`upto`: `"recipe"` or `{"section":{"index":0,"ops":2}}`), and where to
//! write the mask (`mask`, uint8 NIfTI) and, when it changed, the image the shown section
//! thresholds (`image`, float32 NIfTI). `run` switches to another run; `config` writes the
//! configuration as a TOML file `qsmxt run --config` reads. Each answer also names where a mask
//! edited by hand goes for `qsmxt run --use-custom-masks qsmxt-mask` to use it (`custom_mask`).
//!
//! The answer has the mask's statistics ([`mask_stats`]), the image's histogram and the threshold
//! the shown section's method uses ([`image_summary`]), and the `qsmxt run` command that makes
//! this mask (`command`, and its words unquoted in `args`), or `"ok":false` and the `error`.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use qsmxt_engine::stages::mask::stats::{image_summary, mask_stats, ImageSummary};
use qsmxt_engine::stages::mask::Upto;
use qsmxt_engine::{MaskCombine, MaskOp, MaskSection, PipelineConfig};
use qsmxt_io::bids::discovery::{self, DiscoveryFilter, QsmRun};
use qsmxt_io::error::QsmxtError;
use qsmxt_io::pipeline::runner::MaskPreviewSession;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::cli::MaskPreviewArgs;

/// The derivatives tool a mask edited by hand is saved under, for `--use-custom-masks`.
const CUSTOM_MASK_TOOL: &str = "qsmxt-mask";

/// A recipe in the configuration's own form (`[masking]`).
#[derive(Debug, Deserialize)]
struct Recipe {
    sections: Vec<MaskSection>,
    #[serde(default)]
    combine: MaskCombine,
    #[serde(default)]
    refinements: Vec<MaskOp>,
}

#[derive(Debug, Deserialize)]
struct Request {
    #[serde(default)]
    id: Value,
    #[serde(default)]
    run: Option<String>,
    #[serde(default)]
    settings: Option<Box<PipelineConfig>>,
    #[serde(default)]
    flags: Vec<String>,
    #[serde(default)]
    masking: Option<Recipe>,
    #[serde(default = "whole_recipe")]
    upto: Upto,
    #[serde(default)]
    mask: Option<PathBuf>,
    #[serde(default)]
    image: Option<PathBuf>,
    #[serde(default)]
    config: Option<PathBuf>,
}

fn whole_recipe() -> Upto {
    Upto::Recipe
}

/// The session: the base configuration, the run's preview and the image last summarised.
struct Previewer {
    bids_dir: PathBuf,
    base: PipelineConfig,
    runs: Vec<QsmRun>,
    work_dir: PathBuf,
    session: MaskPreviewSession,
    /// The image last written and summarised, held (so it is compared as the same allocation,
    /// never another one that happens to reuse its address), and its summary.
    summarised: Option<(Arc<Vec<f64>>, Arc<ImageSummary>)>,
}

pub fn execute(args: MaskPreviewArgs) -> qsmxt_io::Result<()> {
    let base = super::run::build_config(args.config.as_deref(), Some(&args.bids_dir), &Default::default())?;
    let filter = DiscoveryFilter { include: args.filter.include, exclude: args.filter.exclude, ..Default::default() };
    let runs = discovery::discover_runs(&args.bids_dir, &filter)?;
    let Some(first) = runs.first().cloned() else {
        return Err(discovery::no_runs(&args.bids_dir, &filter));
    };
    let work_dir = args.work_dir.unwrap_or_else(|| qsmxt_io::temp_dir().join("qsmxt-mask-preview"));
    let mut previewer = Previewer {
        session: MaskPreviewSession::new(first, &work_dir),
        bids_dir: args.bids_dir, base, runs, work_dir, summarised: None,
    };
    say(&json!({
        "event": "ready",
        "runs": previewer.runs.iter().map(|r| r.key.to_string()).collect::<Vec<_>>(),
        "run": previewer.session.run().key.to_string(),
        "schema": qsmxt_engine::schema::mask_schema(),
        "masking": masking_json(&previewer.base),
        "command": previewer.command(&previewer.base),
        "custom_mask": previewer.custom_mask(),
        "custom_mask_tool": CUSTOM_MASK_TOOL,
    }));
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Request>(&line) {
            Ok(request) => {
                let id = request.id.clone();
                previewer.answer(request).unwrap_or_else(|e| json!({ "id": id, "ok": false, "error": e.to_string() }))
            }
            Err(e) => json!({ "ok": false, "error": format!("not a preview request: {e}") }),
        };
        say(&answer);
    }
    Ok(())
}

/// One JSON line on stdout.
fn say(value: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

fn masking_json(config: &PipelineConfig) -> Value {
    let m = &config.masking;
    json!({
        "sections": m.sections, "combine": m.combine, "refinements": m.refinements,
        "inhomogeneity_correction": m.inhomogeneity_correction,
    })
}

impl Previewer {
    /// The words of the `qsmxt run` command for `config` on this dataset, unquoted.
    fn args(&self, config: &PipelineConfig) -> Vec<String> {
        qsmxt_engine::command::command_args(config).into_iter()
            .map(|w| if w == "<bids_dir>" { self.bids_dir.display().to_string() } else { w })
            .collect()
    }

    /// The `qsmxt run` command for `config` on this dataset, as a shell takes it.
    fn command(&self, config: &PipelineConfig) -> String {
        qsmxt_engine::command::to_shell(&self.args(config))
    }

    /// The configuration a request asks for: its settings (else the base), its flags, then its
    /// recipe.
    fn config(&self, request: &Request) -> qsmxt_io::Result<PipelineConfig> {
        let matches = crate::cli_settings::augment(clap::Command::new("qsmxt run").no_binary_name(true))
            .try_get_matches_from(&request.flags)
            .map_err(|e| QsmxtError::Config(e.to_string()))?;
        let settings = qsmxt_io::settings::RunSettings { given: crate::cli_settings::given(&matches), ..Default::default() };
        let base = request.settings.as_deref().cloned().unwrap_or_else(|| self.base.clone());
        let mut config = qsmxt_io::settings::build_config(base, &settings)?;
        if let Some(recipe) = &request.masking {
            config.masking.sections = recipe.sections.clone();
            config.masking.combine = recipe.combine;
            config.masking.refinements = recipe.refinements.clone();
            qsmxt_engine::schema::check_ranges(&config).map_err(|e| QsmxtError::Config(e.to_string()))?;
        }
        Ok(config)
    }

    /// Where a mask edited by hand goes for `--use-custom-masks` ([`CUSTOM_MASK_TOOL`]) to find
    /// it for the session's run: the run's own file in that tool's derivatives.
    fn custom_mask(&self) -> PathBuf {
        let key = &self.session.run().key;
        let mut dir = self.bids_dir.join("derivatives").join(CUSTOM_MASK_TOOL).join(format!("sub-{}", key.subject));
        if let Some(session) = &key.session {
            dir = dir.join(format!("ses-{session}"));
        }
        dir.join("anat").join(format!("{key}_mask.nii"))
    }

    fn switch_run(&mut self, key: &str) -> qsmxt_io::Result<()> {
        if self.session.run().key.to_string() == key {
            return Ok(());
        }
        let run = self.runs.iter().find(|r| r.key.to_string() == key).cloned()
            .ok_or_else(|| QsmxtError::Config(format!("there is no run {key} in {}", self.bids_dir.display())))?;
        self.session = MaskPreviewSession::new(run, &self.work_dir);
        self.summarised = None;
        Ok(())
    }

    fn answer(&mut self, request: Request) -> qsmxt_io::Result<Value> {
        let started = std::time::Instant::now();
        if let Some(key) = &request.run {
            self.switch_run(key)?;
        }
        let config = self.config(&request)?;
        if let Some(path) = &request.config {
            let toml = config.to_toml().map_err(|e| QsmxtError::Config(e.to_string()))?;
            write_file(path, toml.as_bytes())?;
        }
        let (preview, meta) = self.session.preview(&config, request.upto)?;
        let image_changed = self.summarised.as_ref().is_none_or(|(held, _)| !Arc::ptr_eq(held, &preview.image));
        if image_changed {
            self.summarised = Some((preview.image.clone(), Arc::new(image_summary(&preview.image))));
            if let Some(path) = &request.image {
                qsmxt_io::nifti::write::write_volume(path, &preview.image, meta.dims, meta.voxel_size, &meta.affine)?;
            }
        }
        let summary = self.summarised.as_ref().map(|(_, s)| s.clone()).expect("summarised above");
        if let Some(path) = &request.mask {
            qsmxt_io::nifti::write::write_mask_u8(path, &preview.mask, meta.dims, meta.voxel_size, &meta.affine)?;
        }
        let shown = match request.upto {
            Upto::Section { index, .. } => index,
            Upto::Recipe => 0,
        };
        let threshold = config.masking.sections.get(shown).and_then(|s| summary.threshold(&s.generator));
        Ok(json!({
            "id": request.id,
            "ok": true,
            "run": self.session.run().key.to_string(),
            "input": preview.input,
            "dims": [meta.dims.0, meta.dims.1, meta.dims.2],
            "voxel_size_mm": [meta.voxel_size.0, meta.voxel_size.1, meta.voxel_size.2],
            "stats": mask_stats(&preview.mask, meta.dims, meta.voxel_size).map_err(qsmxt_io::error::QsmxtError::Config)?,
            "scanner_masked_removed": preview.scanner_masked_removed,
            "threshold": threshold,
            "image_changed": image_changed,
            "histogram": image_changed.then(|| summary.as_ref().clone()),
            "masking": masking_json(&config),
            "command": self.command(&config),
            "args": self.args(&config),
            "custom_mask": self.custom_mask(),
            "custom_mask_tool": CUSTOM_MASK_TOOL,
            "seconds": started.elapsed().as_secs_f64(),
        }))
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> qsmxt_io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs_err::create_dir_all(parent)?;
    }
    fs_err::write(path, bytes)?;
    Ok(())
}
