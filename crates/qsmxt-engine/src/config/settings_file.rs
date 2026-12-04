//! The settings file QSMxT writes (a run's `pipeline_config.toml`, a saved pipeline, the TUI's last
//! session): only the settings the pipeline uses, each at the value it ran with.
//!
//! "Uses" is decided by the settings registry's own rules for whether a setting applies
//! ([`crate::schema::visible_settings`], over what any scan could need): the rules the TUI shows its
//! rows by and `qsmxt run`'s command is written from, made from the plan's own wiring
//! (`bridge::field_mapping_runs`, `skips_bgremove`, the required outputs of
//! [`PipelineConfig::normalised`]). A step's method keeps its section (`[inversion.rts]`), another
//! method's is left out; a shared section (BET, N4, HEIDI, …) is kept only where something in the
//! pipeline uses it. A value the registry does not list (`bet.voxel_scale`, a config-file-only
//! parameter) goes with the table it is in.
//!
//! A setting left out reads back as QSMxT's default, as any absent setting does, so a file reads
//! back as [`PipelineConfig::used_only`]: the config with every setting it does not use at its
//! default. What a run's identity is made from reads the config in that form (the step keys,
//! [`crate::cache::config_hash`], the command and whether it follows the defaults), so a job
//! reading back the file a run wrote plans the same steps under the same keys.

use std::collections::HashSet;

use super::PipelineConfig;
use crate::schema::{self, ViewFacts};

/// The comment a settings file starts with, naming the QSMxT that wrote it.
pub fn settings_file_header(qsmxt_version: &str) -> String {
    format!(
        "# QSMxT settings, written by QSMxT {qsmxt_version}.\n\
         # Only the settings this pipeline uses are listed; anything not listed takes QSMxT's defaults.\n\n"
    )
}

impl PipelineConfig {
    /// The settings file for this config ([module docs](self)): [`settings_file_header`], then the
    /// settings its pipeline uses.
    pub fn to_settings_file(&self, qsmxt_version: &str) -> crate::Result<String> {
        let body = toml::to_string_pretty(&self.used_table()?)
            .map_err(|e| crate::error::ConfigError::Serialize(e.to_string()))?;
        Ok(format!("{}{body}", settings_file_header(qsmxt_version)))
    }

    /// The settings this config's pipeline uses, as a settings file's table: every value that is
    /// not a setting (`schema_version`, the description, the provenance lists) included.
    pub fn used_table(&self) -> crate::Result<toml::Table> {
        let toml::Value::Table(mut table) = toml::Value::try_from(self)
            .map_err(|e| crate::error::ConfigError::Serialize(e.to_string()))?
        else {
            return Err(crate::error::ConfigError::Serialize("a config is not a TOML table".into()));
        };
        let all: Vec<&str> = schema::settings().iter().map(|s| s.path).collect();
        let used: HashSet<&str> = schema::visible_settings(self, &ViewFacts::default()).into_iter()
            .filter(|(_, visible)| *visible).map(|(path, _)| path).collect();
        keep_used(&mut table, "", &all, &used);
        Ok(table)
    }

    /// This config with every setting its pipeline does not use at QSMxT's default: what its
    /// settings file ([`to_settings_file`](Self::to_settings_file)) reads back as. A setting that
    /// is not used changes nothing a run computes, so this runs the same pipeline.
    pub fn used_only(&self) -> PipelineConfig {
        self.used_table().ok()
            .and_then(|t| toml::Value::Table(t).try_into().ok())
            .unwrap_or_else(|| self.clone())
    }
}

/// Drop from `table` (at `prefix`) every registry setting not in `used`, and every table holding
/// registry settings none of which is used. Values the registry does not list stay, unless their
/// table goes.
fn keep_used(table: &mut toml::Table, prefix: &str, all: &[&str], used: &HashSet<&str>) {
    table.retain(|key, value| {
        let path = if prefix.is_empty() { key.to_string() } else { format!("{prefix}.{key}") };
        if all.contains(&path.as_str()) {
            return used.contains(path.as_str());
        }
        let under = format!("{path}.");
        if !all.iter().any(|p| p.starts_with(&under)) {
            return true;
        }
        if !used.iter().any(|p| p.starts_with(&under)) {
            return false;
        }
        if let toml::Value::Table(sub) = value {
            keep_used(sub, &path, all, used);
        }
        true
    });
}
