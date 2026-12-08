//! The page protocol's query methods (`crates/qsmxt-protocol/PROTOCOL.md` §3), answered once,
//! here, for both servers: `qsmxt web` calls [`query`] in-process, and `qsmxt serve` (the
//! browser's) answers the same requests on its stdin. Every path in and out is a
//! [`DataPath`], resolved against the [`Ctx`]'s root; nothing here starts a process.

use std::path::{Path, PathBuf};

use qsmxt_io::library::{self, Found, Place};
use qsmxt_io::results::Root;
use qsmxt_protocol::methods::{PipelineRef, Reply, Request};
use qsmxt_protocol::results::*;
use qsmxt_protocol::{ApiError, DataPath, ErrorKind, SettingDiff};

/// What a query is answered against.
pub struct Ctx<'a> {
    /// The folder data paths are in (`--root`; `/data` in the browser).
    pub root: Root,
    /// Refuses a path that leads outside the root through a symbolic link (natively); `None`
    /// where the root is the whole file system the process sees (the browser).
    pub guard: Option<&'a dyn Fn(&Path) -> bool>,
    /// Invocations the caller knows are going (the server's jobs), by run id.
    pub also_alive: &'a dyn Fn(&str) -> bool,
    /// The saved-pipelines library to answer from (`qsmxt web`: the root's, the one its
    /// processes get); `None`: the process's own (`$QSMXT_PIPELINES_DIR`, else `~/.qsmxt/pipelines`).
    pub library: Option<PathBuf>,
}

type Result<T> = std::result::Result<T, ApiError>;

impl Ctx<'_> {
    /// A data path's file, refused outside the root.
    fn path(&self, p: &DataPath) -> Result<PathBuf> {
        let native = self.root.native(p);
        if self.guard.is_some_and(|inside| !inside(&native)) {
            return Err(ApiError::new(ErrorKind::OutsideRoot { path: p.clone() }, format!("{} leads outside the folder served", p.to_page())));
        }
        Ok(native)
    }

    /// A data path's file, which must exist.
    fn existing(&self, p: &DataPath) -> Result<PathBuf> {
        let native = self.path(p)?;
        if !native.exists() {
            return Err(ApiError::not_found(p));
        }
        Ok(native)
    }

    /// Every string in a JSON document that is a path under the root, as a data path.
    fn data_json(&self, v: &mut serde_json::Value) {
        let root = self.root.0.display().to_string();
        map_strings(v, &|s| DataPath::under(&root, s).map(|d| d.to_string()));
    }
}

fn map_strings(v: &mut serde_json::Value, f: &dyn Fn(&str) -> Option<String>) {
    match v {
        serde_json::Value::String(s) => {
            if let Some(n) = f(s) {
                *s = n;
            }
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(|x| map_strings(x, f)),
        serde_json::Value::Object(o) => o.values_mut().for_each(|x| map_strings(x, f)),
        _ => {}
    }
}

fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::internal(e.to_string())
}

/// Whether `request` is one [`query`] answers (else it is the server's own: processes, files,
/// the root).
pub fn is_query(request: &Request) -> bool {
    use Request as R;
    matches!(request,
        R::StatusGet { .. } | R::ResultsList { .. } | R::ResultsGet { .. } | R::ResultsRemove { .. } | R::VariantsList { .. } | R::VariantsRename { .. }
        | R::VariantsKeep { .. } | R::VariantsCheck { .. } | R::PipelinesList { .. } | R::PipelinesShow { .. } | R::PipelinesDiff { .. }
        | R::DatasetInspect { .. } | R::ComposeOffers { .. } | R::ConvertPlan { .. } | R::ConvertSaveMapping { .. })
}

/// Answer a query method. Every lookup of the saved-pipelines library inside it (listing,
/// `--pipeline` names, a run's settings) uses the [`Ctx`]'s library.
pub fn query(ctx: &Ctx<'_>, request: Request) -> Result<Reply> {
    library::with_library_dir(ctx.library.as_deref(), || answer(ctx, request))
}

fn answer(ctx: &Ctx<'_>, request: Request) -> Result<Reply> {
    use Request as R;
    Ok(match request {
        R::StatusGet { folder } => {
            let dir = ctx.existing(&folder)?;
            Reply::StatusGet(qsmxt_io::status::folder_status(&dir, folder, ctx.also_alive))
        }
        R::ResultsList { dataset } => {
            ctx.existing(&dataset)?;
            Reply::ResultsList(qsmxt_io::results::list(&ctx.root, &dataset, ctx.also_alive))
        }
        R::ResultsGet { folder, runs } => {
            ctx.existing(&folder)?;
            let d = qsmxt_io::results::detail(&ctx.root, &folder, runs.as_deref(), ctx.also_alive).ok_or_else(|| ApiError::not_found(&folder))?;
            Reply::ResultsGet(d)
        }
        R::ResultsRemove { folder, runs } => Reply::ResultsRemove(remove_runs(ctx, &folder, &runs)?),
        R::VariantsList { dataset } => {
            ctx.existing(&dataset)?;
            Reply::VariantsList(qsmxt_io::results::variants(&ctx.root, &dataset, ctx.also_alive))
        }
        R::VariantsRename { dataset, variant, name, dry, force } => Reply::VariantsRename(rename(ctx, &dataset, &variant, &name, dry, force)?),
        R::VariantsKeep { dataset, name } => {
            let base = ctx.existing(&dataset)?;
            let v = qsmxt_io::variants::Variant::new(&name).map_err(|e| ApiError::invalid_params(e.to_string()))?;
            qsmxt_io::variants::keep(&base, &v).map_err(internal)?;
            let info = qsmxt_io::results::variants(&ctx.root, &dataset, ctx.also_alive).into_iter().find(|i| i.slug == v.slug);
            Reply::VariantsKeep(info.ok_or_else(|| internal(format!("variant '{}' was not kept", v.slug)))?)
        }
        R::VariantsCheck { run } => Reply::VariantsCheck(check_variant(ctx, &run)?),
        R::PipelinesList { dataset } => Reply::PipelinesList(pipelines(ctx, dataset.as_ref())?),
        R::PipelinesShow { pipeline, dataset, run } => Reply::PipelinesShow(show(ctx, &pipeline, dataset.as_ref(), run.as_deref())?),
        R::PipelinesDiff { a, b, dataset } => {
            let bids = dataset.as_ref().map(|d| ctx.existing(d)).transpose()?;
            let (a, b) = (config_of(ctx, &a, bids.as_deref())?, config_of(ctx, &b, bids.as_deref())?);
            Reply::PipelinesDiff(qsmxt_engine::saved_pipeline::differences(&a, &b).into_iter()
                .map(|d| SettingDiff { path: d.path.into(), label: d.label.into(), from: d.from, to: d.to }).collect())
        }
        R::ComposeOffers { dataset, sets, runs } => {
            let dir = ctx.existing(&dataset)?;
            Reply::ComposeOffers(qsmxt_protocol::compose::Offers { offers: qsmxt_io::offers::offers(&dir, &sets, &runs), dataset })
        }
        R::DatasetInspect { dataset } => {
            let dir = ctx.existing(&dataset)?;
            let mut report = super::validate::report_json(&dir);
            ctx.data_json(&mut report);
            Reply::DatasetInspect(serde_json::from_value(report).map_err(internal)?)
        }
        R::ConvertPlan { from, inputs, target, mapping } => Reply::ConvertPlan(convert_plan(ctx, from, &inputs, target, mapping)?),
        R::ConvertSaveMapping { target, mapping } => {
            let path = ctx.path(&target)?;
            let mapping = native_mapping(ctx, mapping)?;
            let file = PathBuf::from(format!("{}.mapping.json", path.display()));
            let text = serde_json::to_string_pretty(&mapping).map_err(internal)?;
            qsmxt_io::write_atomic(&file, text + "\n").map_err(internal)?;
            Reply::ConvertSaveMapping(qsmxt_protocol::methods::Saved { path: ctx.root.data(&file).unwrap_or_default() })
        }
        other => return Err(ApiError::new(ErrorKind::Unsupported { method: other.method() }, format!("{} is not answered here", other.method()))),
    })
}

/// `results.remove`: refused by code while a run writes the folder.
fn remove_runs(ctx: &Ctx<'_>, folder: &DataPath, runs: &[String]) -> Result<qsmxt_protocol::results::RunsRemoved> {
    use qsmxt_io::variants as v;
    let dir = ctx.existing(folder)?;
    if runs.is_empty() {
        return Err(ApiError::invalid_params("runs: name at least one run"));
    }
    if v::running(&dir, runs) {
        let slug = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let name = v::read(&dir).map_or_else(|| slug.clone(), |r| r.name);
        return Err(ApiError::new(ErrorKind::VariantRunning { slug, name },
            "A run is writing these results: remove its runs once it has finished"));
    }
    let r = v::remove_runs(&dir, runs, false).map_err(|e| ApiError::invalid_params(e.to_string()))?;
    Ok(qsmxt_protocol::results::RunsRemoved {
        runs: r.runs, removed: r.removed.iter().filter_map(|p| ctx.root.data(p)).collect(), steps_freed: r.steps_freed.len() as u32,
    })
}

/// `variants.rename`, its refusals by code.
fn rename(ctx: &Ctx<'_>, dataset: &DataPath, variant: &str, name: &str, dry: bool, force: bool) -> Result<Renamed> {
    use qsmxt_io::variants as v;
    let base = ctx.existing(dataset)?;
    let old = qsmxt_engine::saved_pipeline::slug(variant).map_err(ApiError::invalid_params)?;
    let new = v::Variant::new(name).map_err(|e| ApiError::invalid_params(e.to_string()))?;
    let from = v::container(&base).join(&old);
    let record = v::read(&from).ok_or_else(|| ApiError::not_found(&dataset.join(&format!("derivatives/{}/{old}", v::CONTAINER)).unwrap_or_default()))?;
    if new.slug != old && new.dir(&base).exists() {
        return Err(ApiError::new(ErrorKind::VariantExists { slug: new.slug.clone(), name: new.name.clone() },
            format!("Variant '{}' already exists: choose another name", new.slug)));
    }
    // A run holds it, or (unless forced: the page has asked) its record says one is going.
    if v::in_use(&from) || (record.status == "running" && !force) {
        return Err(ApiError::new(ErrorKind::VariantRunning { slug: old.clone(), name: record.name.clone() },
            format!("Variant '{old}' is being run (or is recorded as running): rename it once its runs have finished")));
    }
    let r = v::rename(&base, variant, name, force, dry).map_err(internal)?;
    let data = |p: &PathBuf| ctx.root.data(&r.container.join(p));
    Ok(Renamed {
        updated: r.updated.iter().filter_map(data).collect(), stale_comparisons: r.stale_comparisons.iter().filter_map(data).collect(),
        old_slug: r.old_slug, old_name: r.old_name, slug: r.slug, name: r.name, moved: r.moved, dry: r.dry,
    })
}

/// A pipeline as `--pipeline` finds it (a file: its path here).
fn find(ctx: &Ctx<'_>, p: &PipelineRef, bids: Option<&Path>) -> Result<Found> {
    let arg = match p {
        PipelineRef::Name { name } => name.clone(),
        PipelineRef::File { path } => ctx.existing(path)?.display().to_string(),
    };
    library::find(&arg, bids).map_err(|e| ApiError::new(ErrorKind::InvalidParams { detail: e.to_string() }, e.to_string()))
}

fn config_of(ctx: &Ctx<'_>, p: &PipelineRef, bids: Option<&Path>) -> Result<qsmxt_engine::PipelineConfig> {
    library::config_of(&find(ctx, p, bids)?).map_err(internal)
}

fn kind_of(found: &Found) -> PipelineKind {
    match found {
        Found::BuiltIn(id) if qsmxt_engine::pipelines::pipeline(id).is_some_and(|p| p.is_toolbox()) => PipelineKind::Toolbox,
        Found::BuiltIn(_) => PipelineKind::BuiltIn,
        Found::Saved(_) => PipelineKind::Saved,
    }
}

/// `pipelines.list`: the built-in pipelines, the dataset's saved ones, then the library's.
fn pipelines(ctx: &Ctx<'_>, dataset: Option<&DataPath>) -> Result<Vec<PipelineSummary>> {
    let mut out: Vec<PipelineSummary> = qsmxt_engine::pipelines::pipelines().iter().map(|p| PipelineSummary {
        id: p.id.into(), name: p.name.into(), kind: kind_of(&Found::BuiltIn(p.id)), place: None, description: p.note.unwrap_or_default().into(), path: None,
    }).collect();
    let mut saved = Vec::new();
    if let Some(d) = dataset {
        saved.extend(library::list(&library::dataset_dir(&ctx.existing(d)?), Place::Dataset));
    }
    if let Ok(dir) = library::library_dir() {
        saved.extend(library::list(&dir, Place::Library));
    }
    out.extend(saved.into_iter().map(|s| PipelineSummary {
        id: s.slug.clone(), name: s.name().into(), kind: PipelineKind::Saved,
        place: Some(if s.place == Place::Dataset { PipelinePlace::Dataset } else { PipelinePlace::Library }),
        description: s.header.description.clone(), path: ctx.root.data(&s.path),
    }));
    Ok(out)
}

/// `pipelines.show`: `qsmxt pipelines show --json`, typed.
fn show(ctx: &Ctx<'_>, p: &PipelineRef, dataset: Option<&DataPath>, run: Option<&str>) -> Result<PipelineDetail> {
    let bids = dataset.map(|d| ctx.existing(d)).transpose()?;
    let found = find(ctx, p, bids.as_deref())?;
    let name = match p {
        PipelineRef::Name { name } => name.clone(),
        PipelineRef::File { path } => ctx.existing(path)?.display().to_string(),
    };
    let text = super::pipelines::details::json_text(&name, bids.as_deref(), run).map_err(|e| ApiError::invalid_params(e.to_string()))?;
    let mut v: serde_json::Value = serde_json::from_str(&text).map_err(internal)?;
    v["kind"] = serde_json::to_value(kind_of(&found)).map_err(internal)?;
    v["planned_on"] = match v["planned_on"].get("run").and_then(|r| r.as_str()) {
        Some(r) => serde_json::json!({ "on": "run", "run": r }),
        None => serde_json::json!({ "on": "typical_scan" }),
    };
    if let Some(path) = v["path"].as_str().map(PathBuf::from) {
        v["path"] = ctx.root.data(&path).map_or(serde_json::Value::Null, |d| d.to_string().into());
    }
    serde_json::from_value(v).map_err(internal)
}

/// A mapping from the page (its paths data paths) with its paths here.
fn native_mapping(ctx: &Ctx<'_>, mut mapping: serde_json::Value) -> Result<serde_json::Value> {
    if let Some(files) = mapping.get_mut("files").and_then(|f| f.as_array_mut()) {
        for f in files {
            for key in ["path", "sidecar"] {
                if let Some(p) = f.get(key).and_then(|p| p.as_str()) {
                    let d = DataPath::from_page(p).map_err(|e| ApiError::new(ErrorKind::InvalidPath { path: p.into() }, e))?;
                    f[key] = ctx.path(&d)?.display().to_string().into();
                }
            }
        }
    }
    Ok(mapping)
}

/// `convert.plan`: a conversion's dry run.
fn convert_plan(ctx: &Ctx<'_>, from: ConvertFrom, inputs: &[DataPath], target: DataPath, mapping: Option<serde_json::Value>) -> Result<ConvertPlan> {
    let out = ctx.path(&target)?;
    let mut plan = match from {
        ConvertFrom::Dicom => {
            let dir = inputs.first().ok_or_else(|| ApiError::invalid_params("give the DICOM folder"))?;
            super::dicom::plan_json(&ctx.existing(dir)?)
        }
        ConvertFrom::Nifti => {
            let mapping = mapping.map(|m| native_mapping(ctx, m)).transpose()?
                .map(|m| serde_json::from_value::<qsmxt_io::nifti::mapping::Mapping>(m).map_err(|e| ApiError::invalid_params(format!("mapping: {e}"))))
                .transpose()?;
            let files = inputs.iter().map(|i| ctx.existing(i)).collect::<Result<Vec<_>>>()?;
            if files.is_empty() && mapping.is_none() {
                return Err(ApiError::invalid_params("give the NIfTI images (or folders of them), or a mapping"));
            }
            super::nifti_convert::plan_json(&files, &out, mapping).map_err(|e| ApiError::invalid_params(e.to_string()))?
        }
    };
    ctx.data_json(&mut plan);
    Ok(ConvertPlan { from, target, plan })
}

/// `variants.check`: whether the run's variant can take its results, from the settings the run
/// would be given (the command line's rules, without running anything).
fn check_variant(ctx: &Ctx<'_>, run: &qsmxt_protocol::spawn::RunArgs) -> Result<VariantCheck> {
    use clap::Parser;
    let argv = run.argv(&|p| ctx.path(p).map(|p| p.display().to_string()).map_err(|e| e.message))
        .map_err(ApiError::invalid_params)?;
    let cli = crate::cli::Cli::try_parse_from(std::iter::once("qsmxt".to_string()).chain(argv))
        .map_err(|e| ApiError::invalid_params(e.to_string()))?;
    let crate::cli::Command::Run(args) = cli.command else { return Err(ApiError::internal("not a run")) };
    let dataset = args.dataset.absolute();
    let variant = super::variants::resolve(&args.variant, &args.pipeline, &dataset.bids_dir).map_err(|e| ApiError::invalid_params(e.to_string()))?
        .ok_or_else(|| ApiError::invalid_params("a variant check needs a variant"))?;
    let prepared = super::run::prepare(&dataset, &args.pipeline, &args.accept, None, false).map_err(|e| ApiError::invalid_params(e.to_string()))?;
    let base = dataset.base_dir();
    let free = qsmxt_io::variants::next_free(base, &variant.name).map_err(internal)?;
    let next_free = qsmxt_protocol::error::VariantName { slug: free.slug, name: free.name };
    let refusal = qsmxt_io::variants::refusal(base, &variant, &prepared.config).map(|e| *e.kind);
    let (state, differences) = match (qsmxt_io::variants::read(&variant.dir(base)), refusal) {
        (None, _) => (VariantCheckState::New, Vec::new()),
        (Some(_), None) => (VariantCheckState::Same, Vec::new()),
        (Some(_), Some(ErrorKind::VariantSettingsDiffer { differences, .. })) => (VariantCheckState::Differs, differences),
        (Some(_), Some(_)) => (VariantCheckState::Differs, Vec::new()),
    };
    Ok(VariantCheck { slug: variant.slug, name: variant.name, state, differences, next_free })
}

#[cfg(test)]
#[path = "api_tests.rs"]
mod tests;
