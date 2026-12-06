//! Named variants: the results of several pipelines kept side by side for one dataset.
//!
//! `qsmxt run … --variant <name>` writes to `<dir>/derivatives/qsmxt-variants/<slug>/`, a complete
//! derivatives dataset laid out as `derivatives/qsmxt/` is, instead of `derivatives/qsmxt/`. The
//! container holds one such folder per variant, and `variants.tsv`, an index rebuilt from each
//! variant's `variant.json` whenever one changes. The container's other names (`steps`, `sweeps`,
//! `compare`) are kept for the shared step store, sweeps and comparisons.
//!
//! A name keeps its results: a variant is identified by its slug and the hash of the settings it
//! was made with (`qsmxt_engine::cache::config_hash`), and a run with other settings under the
//! same name is refused before anything is computed, unless `--replace` is given.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use qsmxt_engine::PipelineConfig;

use crate::error::QsmxtError;

/// The container's folder name, under `derivatives/`.
pub const CONTAINER: &str = "qsmxt-variants";

/// Names in the container that are not variants.
pub const RESERVED: [&str; 3] = ["steps", "sweeps", "compare"];

/// A variant's own record of itself.
pub const RECORD: &str = "variant.json";

/// The container's index.
pub const INDEX: &str = "variants.tsv";

/// The file in a variant's folder that a run holds locked (shared, so a Slurm job's workers can all
/// hold it) from [`claim`] until [`finish`] or the end of the process; [`in_use`] tests it.
pub const LIVE: &str = ".running.lock";

fn err(msg: String) -> QsmxtError {
    QsmxtError::Config(msg)
}

/// A variant's name and slug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    pub slug: String,
    /// What it is called ("RTS, PDF, 7T"): the name given, or the pipeline's.
    pub name: String,
    /// The saved pipeline it was run from, when that is not its name (the TUI's "Keep both": "My
    /// pipeline (2)" from "My pipeline"), recorded in `variant.json`.
    pub from_pipeline: Option<String>,
}

impl Variant {
    /// The variant called `name`, with its slug ([`qsmxt_engine::saved_pipeline::slug`]).
    pub fn new(name: &str) -> crate::Result<Variant> {
        let slug = qsmxt_engine::saved_pipeline::slug(name).map_err(err)?;
        if RESERVED.contains(&slug.as_str()) {
            return Err(err(format!("'{name}' cannot name a variant: {} are QSMxT's own folders in {CONTAINER}/",
                RESERVED.join(", "))));
        }
        Ok(Variant { slug, name: name.trim().to_string(), from_pipeline: None })
    }

    /// Its folder under `base` (the BIDS directory, or the output directory given to `qsmxt run`).
    pub fn dir(&self, base: &Path) -> PathBuf {
        container(base).join(&self.slug)
    }
}

/// The variants' container under `base`.
pub fn container(base: &Path) -> PathBuf {
    base.join("derivatives").join(CONTAINER)
}

/// `variant.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub slug: String,
    pub name: String,
    /// The settings' identity: `qsmxt_engine::cache::config_hash`.
    pub config_hash: String,
    /// The toolbox pipeline the settings follow, if any (`reference_pipeline`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_pipeline: Option<String>,
    /// The saved pipeline it was run from, when that is not its own name ([`Variant::from_pipeline`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pipeline: Option<String>,
    /// The sweep that made it, and its axis values (sweeps).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sweep: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub axis_values: BTreeMap<String, serde_json::Value>,
    /// `running`, `done`, or `failed: <n> run(s)`.
    pub status: String,
    pub runs_ok: usize,
    pub runs_failed: usize,
    /// When it was first made (RFC 3339).
    pub created: String,
    /// The results sets it builds on ([`crate::sources`]), as they were when it was made.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<crate::sources::SourceRecord>,
}

/// A variant folder's record, if it has one.
pub fn read(dir: &Path) -> Option<Record> {
    serde_json::from_str(&fs_err::read_to_string(dir.join(RECORD)).ok()?).ok()
}

/// Write `text` to `path` through a temporary file of this process, so a reader (or another
/// worker writing the same) never sees half a file.
fn write_atomic(path: &Path, text: &str) -> crate::Result<()> {
    Ok(crate::write_atomic(path, text)?)
}

fn write(dir: &Path, record: &Record) -> crate::Result<()> {
    fs_err::create_dir_all(dir)?;
    let json = serde_json::to_string_pretty(record).map_err(|e| err(e.to_string()))?;
    write_atomic(&dir.join(RECORD), &json)
}

/// Every variant under `base`, by slug.
pub fn list(base: &Path) -> Vec<Record> {
    let Ok(entries) = fs_err::read_dir(container(base)) else { return vec![] };
    let mut records: Vec<Record> = entries.filter_map(|e| e.ok()).filter_map(|e| read(&e.path())).collect();
    records.sort_by(|a, b| a.slug.cmp(&b.slug));
    records
}

/// Rebuild `variants.tsv` from the variants' records.
pub fn write_index(base: &Path) -> crate::Result<()> {
    let dir = container(base);
    fs_err::create_dir_all(&dir)?;
    let mut tsv = String::from("slug\tname\tconfig_hash\tsweep\tstatus\truns_ok\truns_failed\tcreated\n");
    for r in list(base) {
        let clean = |s: &str| s.replace(['\t', '\n'], " ");
        tsv.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", r.slug, clean(&r.name), r.config_hash,
            r.sweep.as_deref().map(clean).unwrap_or_default(), clean(&r.status), r.runs_ok, r.runs_failed, r.created));
    }
    write_atomic(&dir.join(INDEX), &tsv)
}

/// Where `config` differs from the settings `dir`'s results were made with, as the refusal says it
/// ("Inversion: iLSQR → RTS"), when the variant's `pipeline_config.toml` can be read.
fn what_differs(dir: &Path, config: &PipelineConfig) -> String {
    let parts = differences_listed(dir, config);
    if parts.is_empty() { String::new() } else { format!(" ({parts})") }
}

/// Up to three settings `config` differs in from the variant in `dir`, as "QSM inversion: RTS →
/// TV; …; 2 more"; empty when its settings file cannot be read.
fn differences_listed(dir: &Path, config: &PipelineConfig) -> String {
    let Ok(old) = crate::pipeline::config::load_config(&dir.join("pipeline_config.toml")) else { return String::new() };
    let d = qsmxt_engine::saved_pipeline::differences(&old, config);
    let mut parts: Vec<String> = d.iter().take(3).map(|d| format!("{}: {} → {}", d.label, d.from, d.to)).collect();
    if d.len() > 3 {
        parts.push(format!("{} more", d.len() - 3));
    }
    parts.join("; ")
}

/// When `variant` under `base` holds results made with settings other than `config` (what
/// [`check`] refuses), what differs, as [`what_differs`] lists it (possibly empty); `None` when it
/// is new or holds results made with these settings. For a front end that asks rather than refuses.
pub fn conflict(base: &Path, variant: &Variant, config: &PipelineConfig) -> Option<String> {
    let dir = variant.dir(base);
    let record = read(&dir)?;
    (record.config_hash != qsmxt_engine::cache::config_hash(config)).then(|| differences_listed(&dir, config))
}

/// Why `variant` under `base` cannot take results made with `config` (what [`check`] refuses),
/// as a code a front end acts on: every setting that differs, and the name "Keep both" would
/// use. `None` when it can.
pub fn refusal(base: &Path, variant: &Variant, config: &PipelineConfig) -> Option<qsmxt_protocol::ApiError> {
    let dir = variant.dir(base);
    let record = read(&dir)?;
    if record.config_hash == qsmxt_engine::cache::config_hash(config) {
        return None;
    }
    let differences = crate::pipeline::config::load_config(&dir.join("pipeline_config.toml")).map(|old| {
        qsmxt_engine::saved_pipeline::differences(&old, config).into_iter()
            .map(|d| qsmxt_protocol::SettingDiff { path: d.path.into(), label: d.label.into(), from: d.from, to: d.to }).collect()
    }).unwrap_or_default();
    let free = next_free(base, &record.name).ok()?;
    Some(qsmxt_protocol::ApiError::new(
        qsmxt_protocol::ErrorKind::VariantSettingsDiffer {
            slug: variant.slug.clone(), name: record.name.clone(), differences,
            next_free: qsmxt_protocol::error::VariantName { slug: free.slug, name: free.name },
        },
        format!("Variant '{}' holds results made with other settings{}", variant.slug, what_differs(&dir, config)),
    ))
}

/// The first of "`name` (2)", "`name` (3)", … that names no variant under `base` yet.
pub fn next_free(base: &Path, name: &str) -> crate::Result<Variant> {
    for n in 2.. {
        let v = Variant::new(&format!("{} ({n})", name.trim()))?;
        if read(&v.dir(base)).is_none() {
            return Ok(v);
        }
    }
    unreachable!("an unbounded range ends only by returning")
}

/// Check that `variant` under `base` can take results made with `config`: it is new, or holds
/// results made with the same settings. Writes nothing.
pub fn check(base: &Path, variant: &Variant, config: &PipelineConfig, replace: bool) -> crate::Result<()> {
    let dir = variant.dir(base);
    let Some(record) = read(&dir) else { return Ok(()) };
    if replace || record.config_hash == qsmxt_engine::cache::config_hash(config) {
        return Ok(());
    }
    Err(err(format!(
        "Variant '{}' holds results made with other settings{}. Choose another name, or pass --replace to replace them",
        variant.slug, what_differs(&dir, config))))
}

/// Take the variant's folder for a run with `config`: [`check`], then, with `replace` and other
/// settings recorded, remove its results; record the variant (when new or replaced) and index it.
/// Returns its folder.
pub fn claim(base: &Path, variant: &Variant, config: &PipelineConfig, replace: bool) -> crate::Result<PathBuf> {
    check(base, variant, config, replace)?;
    let dir = variant.dir(base);
    let hash = qsmxt_engine::cache::config_hash(config);
    let existing = read(&dir);
    if let Some(r) = &existing {
        if r.config_hash == hash {
            hold(&dir);
            return Ok(dir);
        }
        // Everything but this invocation's own log, already open.
        log::info!("Replacing variant '{}' (made with other settings): removing its results in {}", variant.slug, dir.display());
        for entry in fs_err::read_dir(&dir)?.flatten() {
            let path = entry.path();
            if path.file_name().is_some_and(|n| n == "qsmxt.log" || n == LIVE) {
                continue;
            }
            if path.is_dir() { fs_err::remove_dir_all(&path)? } else { fs_err::remove_file(&path)? }
        }
    }
    let record = Record {
        slug: variant.slug.clone(), name: variant.name.clone(), config_hash: hash,
        base_pipeline: config.reference_pipeline.clone(), pipeline: variant.from_pipeline.clone(), status: "running".into(),
        created: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        ..Default::default()
    };
    write(&dir, &record)?;
    write_index(base)?;
    hold(&dir);
    Ok(dir)
}

/// The [`LIVE`] locks this process holds, by variant folder.
static HELD: std::sync::Mutex<Vec<(PathBuf, std::fs::File)>> = std::sync::Mutex::new(Vec::new());

/// Hold `dir`'s [`LIVE`] lock until [`release`] or the end of the process. Where the file system
/// cannot lock, nothing is held and [`in_use`] sees no run.
fn hold(dir: &Path) {
    let Ok(file) = std::fs::File::create(dir.join(LIVE)) else { return };
    if file.lock_shared().is_ok() {
        HELD.lock().unwrap_or_else(|e| e.into_inner()).push((dir.to_path_buf(), file));
    }
}

/// Let go of `dir`'s [`LIVE`] lock (closing the file unlocks it).
fn release(dir: &Path) {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).retain(|(d, _)| d != dir);
}

/// Whether a run (in any process on a file system that locks) is writing the variant in `dir`.
pub fn in_use(dir: &Path) -> bool {
    let Ok(file) = std::fs::File::open(dir.join(LIVE)) else { return false };
    matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

/// Record how a variant's runs ended, once its dataset-level steps are done, and let go of it.
pub fn finish(base: &Path, variant: &Variant, runs_ok: usize, runs_failed: usize) -> crate::Result<()> {
    let dir = variant.dir(base);
    release(&dir);
    let mut r = read(&dir).unwrap_or_default();
    r.runs_ok = runs_ok;
    r.runs_failed = runs_failed;
    r.status = if runs_failed == 0 { "done".into() } else { format!("failed: {runs_failed} run(s)") };
    write(&dir, &r)?;
    write_index(base)
}

/// Record the results sets `variant` builds on, as they are now (`variant.json`'s `sources`).
pub fn set_sources(base: &Path, variant: &Variant, sources: Vec<crate::sources::SourceRecord>) -> crate::Result<()> {
    let dir = variant.dir(base);
    let mut r = read(&dir).unwrap_or_default();
    if r.sources == sources {
        return Ok(());
    }
    r.sources = sources;
    write(&dir, &r)?;
    write_index(base)
}

/// Record that `variant` was made by sweep `sweep`, with the values its axes took (`variant.json`'s
/// `sweep` and `axis_values`), and index it.
pub fn tag_sweep(base: &Path, variant: &Variant, sweep: &str, axis_values: BTreeMap<String, serde_json::Value>) -> crate::Result<()> {
    let dir = variant.dir(base);
    let mut r = read(&dir).unwrap_or_default();
    r.sweep = Some(sweep.to_string());
    r.axis_values = axis_values;
    write(&dir, &r)?;
    write_index(base)
}

/// The folder of sweep `name` under `base`: its spec, the variants it expanded to and its methods.
pub fn sweep_dir(base: &Path, name: &str) -> PathBuf {
    container(base).join("sweeps").join(name)
}

/// Name the variant in its `dataset_description.json`, so a tool reading the outputs can tell
/// variants apart: `GeneratedBy[0].Description`, and a top-level `QSMxTVariant` (a custom key, which
/// BIDS allows in a derivatives dataset).
pub fn describe(dir: &Path, variant: &Variant, config: &PipelineConfig) -> crate::Result<()> {
    let path = dir.join("dataset_description.json");
    let Ok(text) = fs_err::read_to_string(&path) else { return Ok(()) };
    let text = described(&text, variant, &qsmxt_engine::cache::config_hash(config))?;
    fs_err::write(path, text)?;
    Ok(())
}

/// `dataset_description.json`'s `text` naming `variant`, made with the settings `config_hash`.
fn described(text: &str, variant: &Variant, config_hash: &str) -> crate::Result<String> {
    let mut json: serde_json::Value = serde_json::from_str(text).map_err(|e| err(e.to_string()))?;
    if let Some(first) = json.pointer_mut("/GeneratedBy/0").and_then(|v| v.as_object_mut()) {
        first.insert("Description".into(), format!("QSMxT variant '{}'", variant.name).into());
    }
    json["QSMxTVariant"] = serde_json::json!({ "slug": variant.slug, "name": variant.name, "config_hash": config_hash });
    serde_json::to_string_pretty(&json).map_err(|e| err(e.to_string()))
}

/// Every string in `value` that is a path in folder `from`, rewritten to the same path in `to`. By
/// whole components: `from` = `…/qsmxt` leaves `…/qsmxt-variants/…` alone.
fn rewrite_prefix(value: &mut serde_json::Value, from: &Path, to: &Path) {
    match value {
        serde_json::Value::String(s) => {
            if let Ok(rest) = Path::new(s.as_str()).strip_prefix(from) {
                *s = if rest.as_os_str().is_empty() { to.display().to_string() } else { to.join(rest).display().to_string() };
            }
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(|v| rewrite_prefix(v, from, to)),
        serde_json::Value::Object(m) => m.values_mut().for_each(|v| rewrite_prefix(v, from, to)),
        _ => {}
    }
}

/// The `.pipeline_state.json` files under `dir`.
pub fn state_files(dir: &Path) -> Vec<PathBuf> {
    let pattern = format!("{}/workflow/**/.pipeline_state.json", glob::Pattern::escape(&dir.display().to_string()));
    glob::glob(&pattern).map(|g| g.filter_map(|p| p.ok()).collect()).unwrap_or_default()
}

/// `qsmxt variants keep`: make the results in `derivatives/qsmxt/` the variant `variant`, moving
/// them into the container. The state files record outputs by absolute path; those under the old
/// folder are rewritten to the new one. They are not in the shared step store: a later run of the
/// variant computes its steps again, into it.
pub fn keep(base: &Path, variant: &Variant) -> crate::Result<Record> {
    // The state files record absolute paths: rewrite them from the absolute folder, whatever
    // directory `base` was given relative to.
    let base = &std::path::absolute(base)?;
    let from = base.join("derivatives").join("qsmxt");
    let config = crate::pipeline::config::load_config(&from.join("pipeline_config.toml")).map_err(|_| err(format!(
        "{} holds no results to keep: it has no pipeline_config.toml", from.display())))?;
    let to = variant.dir(base);
    if to.exists() {
        return Err(err(format!("Variant '{}' already exists ({}): choose another name", variant.slug, to.display())));
    }
    fs_err::create_dir_all(container(base))?;
    fs_err::rename(&from, &to)?;
    let (old, new) = (&from, &to);
    for state in state_files(&to) {
        let text = fs_err::read_to_string(&state)?;
        let mut json: serde_json::Value = serde_json::from_str(&text).map_err(|e| err(format!("{}: {e}", state.display())))?;
        rewrite_prefix(&mut json, old, new);
        let text = serde_json::to_string_pretty(&json).map_err(|e| err(e.to_string()))?;
        write_atomic(&state, &text)?;
    }
    let done = state_files(&to).len();
    let record = Record {
        slug: variant.slug.clone(), name: variant.name.clone(), config_hash: qsmxt_engine::cache::config_hash(&config),
        base_pipeline: config.reference_pipeline.clone(), status: "done".into(), runs_ok: done,
        created: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        ..Default::default()
    };
    write(&to, &record)?;
    describe(&to, variant, &config)?;
    write_index(base)?;
    Ok(record)
}

/// The step-store folders no variant's state file refers to: what [`gc`] removes.
fn unreferenced_steps(base: &Path) -> Vec<PathBuf> {
    let c = container(base);
    let steps = c.join(crate::pipeline::runner::step_store::STEPS);
    let mut referenced = std::collections::HashSet::new();
    for r in list(base) {
        // What a set built on others took from them stays while it names it (`rm --orphan`).
        referenced.extend(r.sources.iter().flat_map(|s| s.folders.iter().cloned()));
        for state in state_files(&c.join(&r.slug)) {
            let Ok(text) = fs_err::read_to_string(&state) else { continue };
            let Ok(s) = serde_json::from_str::<crate::pipeline::graph::PipelineState>(&text) else { continue };
            for r in s.completed_steps.values() {
                referenced.extend(r.store.iter().cloned());
                // A state file written before `store` was kept names the folder by its files.
                for p in &r.outputs {
                    if let (true, Some(dir)) = (p.starts_with(&steps), p.parent()) {
                        referenced.insert(dir.to_path_buf());
                    }
                }
            }
        }
    }
    crate::pipeline::runner::step_store::unreferenced(&c, &referenced)
}

/// `qsmxt variants gc`: remove the step-store folders no variant refers to (and their locks).
/// With `dry`, only say which. Returns them.
pub fn gc(base: &Path, dry: bool) -> crate::Result<Vec<PathBuf>> {
    let gone = unreferenced_steps(base);
    if !dry {
        for dir in &gone {
            fs_err::remove_dir_all(dir)?;
            let lock = dir.with_extension("lock");
            if lock.exists() {
                fs_err::remove_file(lock)?;
            }
        }
    }
    Ok(gone)
}

/// `qsmxt variants rm`: remove a variant's folder and its line in the index, then the step-store
/// folders only it referred to ([`gc`]). Refused while a run holds it ([`in_use`]). With `dry`,
/// only say what would go.
pub fn remove(base: &Path, slug: &str, dry: bool) -> crate::Result<PathBuf> {
    remove_with(base, slug, dry, Dependents::Refuse)
}

/// What [`remove_with`] does with the sets that build on the one removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dependents {
    /// Refuse, naming them.
    Refuse,
    /// Remove them too.
    Remove,
    /// Keep them, orphaned: their results stay, and the store keeps what they took.
    Orphan,
}

/// [`remove`], with what to do with the sets that build on it (D7: refused unless asked).
pub fn remove_with(base: &Path, slug: &str, dry: bool, dependents: Dependents) -> crate::Result<PathBuf> {
    let variant = Variant::new(slug)?;
    let dir = variant.dir(base);
    if read(&dir).is_none() {
        return Err(err(format!("No variant '{slug}' in {} (`qsmxt variants list`)", container(base).display())));
    }
    let deps = crate::sources::dependents(base, &variant.slug);
    if !deps.is_empty() {
        let names: Vec<String> = deps.iter().map(|d| format!("'{}'", d.name)).collect();
        match dependents {
            Dependents::Refuse => return Err(err(format!(
                "Variant '{slug}' is built on by {}: remove them too with --with-dependents, or keep them \
                 (orphaned) with --orphan", names.join(", ")))),
            Dependents::Remove if !dry => {
                for d in &deps {
                    remove_with(base, &d.slug, false, Dependents::Remove)?;
                }
            }
            _ => {}
        }
    }
    if in_use(&dir) {
        return Err(err(format!("Variant '{slug}' is being run: remove it once the run has finished")));
    }
    if !dry {
        fs_err::remove_dir_all(&dir)?;
        write_index(base)?;
        gc(base, false)?;
    }
    Ok(dir)
}

mod remove_runs;
mod rename;
pub use remove_runs::{remove_runs, running, RunsRemoved};
pub use rename::{rename, Renamed};

#[cfg(test)]
mod tests;
