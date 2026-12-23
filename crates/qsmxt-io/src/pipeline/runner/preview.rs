//! Mask previews on a run's files: the mask a recipe makes, computed by the run's own masking
//! ([`qsmxt_engine::run::preview_mask`]) from the run's echoes, as `qsmxt run` would read and
//! correct them. A session keeps the images masking works from (and the masks of the slow
//! methods) between previews, so a change to a threshold or a refinement recomputes only the
//! mask.

use std::path::Path;

use crate::bids::derivatives::DerivativeOutputs;
use crate::bids::discovery::QsmRun;
use crate::pipeline::graph::{PipelineState, RunMetadata};
use crate::pipeline::requirements;
use qsmxt_engine::stages::mask::{MaskInputs, MaskPreview, Upto};
use qsmxt_engine::PipelineConfig;

use super::FileStore;

/// Previews of one run's mask, with what they are computed from kept between them.
pub struct MaskPreviewSession {
    run: QsmRun,
    /// Where the preview's own run state and any step it needs before masking (a resampled
    /// grid) are kept: not the run's outputs.
    output: DerivativeOutputs,
    inputs: MaskInputs,
}

impl MaskPreviewSession {
    /// Previews of `run`'s mask, keeping their working files under `work_dir`.
    pub fn new(run: QsmRun, work_dir: &Path) -> Self {
        Self { run, output: DerivativeOutputs::new(work_dir), inputs: MaskInputs::default() }
    }

    pub fn run(&self) -> &QsmRun {
        &self.run
    }

    /// The mask `config`'s recipe makes (or part of it, `upto`), and the grid it is on. `config`
    /// is completed for the scan as `qsmxt run` completes it.
    pub fn preview(&mut self, config: &PipelineConfig, upto: Upto) -> crate::Result<(MaskPreview, RunMetadata)> {
        let (mut config, _) = requirements::run_config(&self.run, config)?;
        let facts = requirements::scan_facts(&self.run, &config);
        qsmxt_engine::normalise::scan_adjustments(&mut config, facts.readout_polarity, Some(facts.n_echoes));
        let plan = qsmxt_engine::plan::plan(&config, &facts);
        let state_path = self.output.state_path(&self.run.key);
        let state = PipelineState::load_or_create(&state_path, &config, &self.run.key, false);
        let mut store = FileStore {
            run: &self.run, config: &config, given: &config, output: self.output.clone(), meta: None, state, state_path,
            started: None, step: None, supplied_mask: None, extra_outputs: Vec::new(), metadata: None,
            working_grid_kept: false, shared: None, sourced: Default::default(),
        };
        let preview = qsmxt_engine::run::preview_mask(
            &plan, &config, &facts, &mut store, &mut (), &mut self.inputs,
            &config.masking.sections, config.masking.combine, upto,
        )?;
        let meta = store.meta.clone().ok_or_else(|| crate::error::QsmxtError::Config("the preview did not load the scan".into()))?;
        Ok((preview, meta))
    }
}
