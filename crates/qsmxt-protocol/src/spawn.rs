//! Typed process requests (PROTOCOL.md §8): what to start, not an argument list.

use serde::{Deserialize, Serialize};

use crate::DataPath;

/// `qsmxt run`'s arguments, every path typed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunArgs {
    pub dataset: DataPath,
    #[serde(default)]
    pub output_dir: Option<DataPath>,
    /// A named variant (`--variant <name>`; an empty name takes the pipeline's).
    #[serde(default)]
    pub variant: Option<String>,
    /// Replace a variant's results made with other settings (`--replace`).
    #[serde(default)]
    pub replace: bool,
    /// A variant holding results made with other settings: the server picks the next free name
    /// ("Name (2)", `variants.check`'s `next_free`) instead. Not a command-line flag: [`RunArgs::argv`]
    /// leaves it out.
    #[serde(default)]
    pub keep_both: bool,
    /// `--pipeline`: a built-in id or a saved pipeline's name.
    #[serde(default)]
    pub pipeline: Option<String>,
    #[serde(default)]
    pub config: Option<DataPath>,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    /// `qsmxt run`'s settings flags (`--qsm-algorithm rts`); no paths (a value with `/` is
    /// refused): every path is a field of its own.
    #[serde(default)]
    pub flags: Vec<String>,
    /// `--dry`: plan only (its `run_plan` event), nothing written.
    #[serde(default)]
    pub dry: bool,
}

/// What to start, tagged by `command`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Spawn {
    /// `qsmxt tui [dataset]`, with a page link.
    Tui {
        #[serde(default)]
        dataset: Option<DataPath>,
    },
    /// `qsmxt run …`, detached (a job that outlives the server), its `--run-id` its job id.
    Run(RunArgs),
    /// `qsmxt mask preview`, on pipes, with a page link.
    MaskPreview,
    /// The terminal's qsmxt-only shell: `qsmxt <argv>`, paths as the page's (`/data/…`). Only
    /// under `--policy open`.
    Cli { argv: Vec<String> },
    /// A login shell: only with `qsmxt web --shell full`.
    Shell,
}

/// A terminal's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalSize {
    pub cols: u16,
    pub rows: u16,
}

/// A process's id on the server.
pub type ProcId = u64;

impl RunArgs {
    /// Its arguments for `qsmxt` (after `qsmxt`), paths through `resolve`; or why not.
    pub fn argv(&self, resolve: &dyn Fn(&DataPath) -> Result<String, String>) -> Result<Vec<String>, String> {
        for f in &self.flags {
            if f.contains('/') || f.contains('\\') {
                return Err(format!("{f}: a settings flag takes no path; give paths in their own fields"));
            }
            if matches!(f.split('=').next(), Some("--events" | "--output-dir" | "--config" | "--run-id" | "--variant" | "--include" | "--exclude")) {
                return Err(format!("{f}: give it as its own field"));
            }
        }
        let mut a = vec!["run".to_string(), resolve(&self.dataset)?];
        if let Some(o) = &self.output_dir {
            a.push(resolve(o)?);
        }
        if let Some(v) = &self.variant {
            a.push("--variant".into());
            if !v.trim().is_empty() {
                a.push(v.clone());
            }
        }
        if self.replace {
            a.push("--replace".into());
        }
        if let Some(p) = &self.pipeline {
            a.extend(["--pipeline".into(), p.clone()]);
        }
        if let Some(c) = &self.config {
            a.extend(["--config".into(), resolve(c)?]);
        }
        for i in &self.include {
            a.extend(["--include".into(), i.clone()]);
        }
        for e in &self.exclude {
            a.extend(["--exclude".into(), e.clone()]);
        }
        a.extend(self.flags.iter().cloned());
        if self.dry {
            a.push("--dry".into());
        }
        Ok(a)
    }
}
