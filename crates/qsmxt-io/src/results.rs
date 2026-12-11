//! A dataset's results as a front end shows them (`crates/qsmxt-protocol/PROTOCOL.md` §7): its
//! reconstructions (the plain `derivatives/qsmxt` and each variant's folder), each with its name,
//! kind, status and times, and each run's steps, outputs and resources. Read from QSMxT's own
//! files here, once, so no front end parses them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use qsmxt_engine::bids::entities::parse_entities;
use qsmxt_engine::plan::{Pass, Stage};
use qsmxt_engine::store::Item;
use qsmxt_protocol::events::{OutputInfo, OutputKind};
use qsmxt_protocol::results::*;
use qsmxt_protocol::status::{FolderStatus, RunState};
use qsmxt_protocol::DataPath;

use crate::pipeline::graph::PipelineState;

/// The folder a front end's data paths are in: `--root` natively, `/data` in the browser.
#[derive(Debug, Clone)]
pub struct Root(pub PathBuf);

impl Root {
    /// `path` (under the root) as a data path; `None` outside it.
    pub fn data(&self, path: &Path) -> Option<DataPath> {
        DataPath::under(&self.0.display().to_string(), &path.display().to_string())
    }

    /// A data path's file here (its text already checked; links are the caller's to check).
    pub fn native(&self, path: &DataPath) -> PathBuf {
        path.segments().fold(self.0.clone(), |p, s| p.join(s))
    }

    /// A path a QSMxT file records (absolute, or relative to where the run started), as a data
    /// path when it is under the root.
    fn recorded(&self, path: &Path) -> Option<DataPath> {
        if path.is_absolute() { self.data(path) } else { DataPath::new(&path.display().to_string().replace('\\', "/")).ok() }
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Whether `item` is the one a file with an `echo-` entity (`echo`) that `step` wrote can be,
/// among the items sharing its BIDS name: a per-echo item only for a file with an echo, the
/// two-pass combination only from the step that combines the passes, and a pass's item only from
/// that pass's step. `step` is the step's id as recorded, or else the workflow folder the file
/// is in.
fn fits(item: &Item, echo: bool, step: &str) -> bool {
    let reliable = step.ends_with(qsmxt_engine::cache::RELIABLE_SUFFIX);
    match item {
        Item::CombinedRawChi => step == Stage::TwoPassCombination.name(),
        Item::LocalField(p) | Item::LocalFieldMask(p) | Item::RawChi(p) =>
            !echo && (*p == Pass::Reliable) == reliable && step != Stage::TwoPassCombination.name(),
        Item::QsmartIntermediate(p, _) => step.starts_with("qsmart") && (*p == Pass::Reliable) == reliable,
        Item::VesselMagnitude => !step.starts_with("qsmart"),
        _ => item.echo().is_some() == echo,
    }
}

/// The per-echo image a file is, for the echo images whose names the generic `part-phase` /
/// `part-mag` don't tell apart: the coil combination's published echoes (`rec-mcpc3ds`), phase
/// scaling's per-coil phase (`desc-coilN`) and the acquired-grid echoes (`desc-acquiredgrid`), by
/// the folder the step wrote them in.
fn echo_image(stem: &str, folder: &str, echo: usize, coil: Option<u32>) -> Option<Item> {
    let phase = stem.contains("_part-phase");
    if !phase && !stem.contains("_part-mag") {
        return None;
    }
    if stem.contains("_rec-mcpc3ds_") {
        return Some(if phase { Item::CombinedEchoPhase(echo) } else { Item::CombinedEchoMagnitude(echo) });
    }
    if let Some(c) = coil.filter(|_| phase && stem.contains("_desc-coil")) {
        return Some(Item::ScaledCoilPhase(c as usize, echo));
    }
    if !stem.contains("_desc-acquiredgrid") {
        return None;
    }
    Some(match (folder, phase) {
        ("complex_to_mag_phase", true) => Item::ConvertedPhase(echo),
        ("complex_to_mag_phase", false) => Item::ConvertedMagnitude(echo),
        ("scale_phase", true) => Item::ScaledPhase(echo),
        ("combine_coils", true) => Item::CoilCombinedPhase(echo),
        ("combine_coils", false) => Item::CoilCombinedMagnitude(echo),
        ("tukey_window", true) => Item::WindowedPhase(echo),
        ("tukey_window", false) => Item::WindowedMagnitude(echo),
        _ => return None,
    })
}

/// A file's receive coil: an uncombined input's `coil-NN`, or a per-coil intermediate's `desc-coilN`.
fn coil_of(stem: &str, entity: Option<u32>) -> Option<u32> {
    entity.or_else(|| stem.split('_').find_map(|t| t.strip_prefix("desc-coil")?.parse().ok()))
}

/// What a file a run wrote is, from its BIDS name ([`qsmxt_engine::items::Item::meta`]: the
/// item whose name it ends with, the longest such; of items sharing that name, the one the file's
/// echo and the step that wrote it fit, [`fits`]), for files on disk; `step` the step that wrote
/// it.
pub fn classify(path: &Path, step: Option<&str>) -> OutputInfo {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let stem = [".nii.gz", ".nii", ".json", ".tsv", ".csv", ".svg", ".png", ".txt"].iter()
        .find_map(|x| name.strip_suffix(x)).unwrap_or(&name).to_string();
    let entities = parse_entities(&format!("{stem}.nii"));
    let echo = entities.as_ref().and_then(|e| e.echo);
    let coil = coil_of(&stem, entities.as_ref().and_then(|e| e.coil));
    let folder = path.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let writer = step.unwrap_or(&folder);
    let mut best: Option<(usize, bool, qsmxt_engine::items::ItemMeta)> = None;
    for item in Item::one_of_each() {
        let meta = item.meta();
        let Some(b) = meta.bids_name.as_deref() else { continue };
        if !stem.ends_with(&format!("_{b}")) {
            continue;
        }
        let fit = fits(&item, echo.is_some(), writer);
        if best.as_ref().is_none_or(|(n, f, _)| (b.len(), fit) > (*n, *f)) {
            best = Some((b.len(), fit, meta));
        }
    }
    // The echo images the generic `part-` names would not tell apart.
    if let Some(item) = echo.and_then(|e| echo_image(&stem, &folder, e as usize, coil)) {
        best = Some((usize::MAX, true, item.meta()));
    }
    let info = |kind, label: String, units: Option<&str>, published| OutputInfo {
        path: path.display().to_string(), step: step.map(str::to_string), kind, label, units: units.map(str::to_string), published, echo, coil,
    };
    let published = !path.components().any(|c| c.as_os_str() == "workflow");
    let mut out = match best {
        Some((_, _, meta)) => {
            let mut o = crate::events::output_info(path, step, &meta);
            o.path = path.display().to_string();
            o.published = published;
            o.echo = echo;
            o.coil = coil;
            o
        }
        None if stem.contains("_part-phase") => info(OutputKind::Phase, "Phase".into(), Some("rad"), published),
        None if stem.contains("_part-mag") => info(OutputKind::Magnitude, "Magnitude".into(), None, published),
        None => {
            let suffix = stem.rsplit('_').next().unwrap_or(&stem);
            info(OutputKind::Other, suffix.trim_start_matches("desc-").to_string(), None, published)
        }
    };
    if step.is_some_and(|s| s.ends_with(qsmxt_engine::cache::RELIABLE_SUFFIX)) && !out.label.contains("(reliable pass)") {
        out.label.push_str(" (reliable pass)");
    }
    out
}

/// A file a step's record lists that is not an output: the shared step store's `key.json`.
fn bookkeeping(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "key.json")
}

/// A JSON sidecar of an image the same step recorded (a multi-orientation group's map's): the
/// image is the output, not its sidecar.
fn sidecar_of(path: &Path, outputs: &[PathBuf]) -> bool {
    let Some(stem) = path.to_str().and_then(|p| p.strip_suffix(".json")) else { return false };
    outputs.iter().any(|o| o.to_str().is_some_and(|o| o == format!("{stem}.nii") || o == format!("{stem}.nii.gz")))
}

/// A step recorded in a run's `.pipeline_state.json`: its outputs still on disk (paths as
/// recorded), and how long it took when it was computed (its `provenance.json`).
pub fn recorded_step(state_path: &Path, step: &str) -> (Vec<OutputInfo>, Option<f64>) {
    let Some(state) = read_json::<PipelineState>(state_path) else { return (Vec::new(), None) };
    let dir = state_path.parent().unwrap_or(Path::new(""));
    let outputs = state.completed_steps.get(step).map(|r| {
        r.outputs.iter().filter(|p| !bookkeeping(p) && p.exists()).map(|p| classify(p, Some(step))).collect()
    }).unwrap_or_default();
    (outputs, step_seconds(dir, step))
}

/// How long a step took when it was computed, from its `provenance.json`.
fn step_seconds(run_dir: &Path, step: &str) -> Option<f64> {
    read_json::<serde_json::Value>(&run_dir.join(step).join("provenance.json"))?.get("duration_secs")?.as_f64()
}

/// A dataset's results folders: the plain one first, then each variant's by slug.
pub fn folders(dataset: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let plain = dataset.join("derivatives").join("qsmxt");
    if plain.is_dir() {
        out.push(plain);
    }
    let container = crate::variants::container(dataset);
    let mut variants: Vec<PathBuf> = std::fs::read_dir(&container).map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
    variants.retain(|p| {
        p.is_dir() && p.file_name().is_some_and(|n| !crate::variants::RESERVED.contains(&n.to_string_lossy().as_ref()))
            // A folder left empty (a variant renamed or removed) is none.
            && std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_some())
    });
    variants.sort();
    out.extend(variants);
    out
}

/// A built-in pipeline's display name ("STI Suite · STAR-QSM"), by id.
fn pipeline_name(id: &str) -> Option<String> {
    qsmxt_engine::pipelines::pipeline(id).map(|p| p.name.to_string())
}

/// When a results folder's steps first started and last ended (Unix seconds), from its
/// provenance (`prov/prov-qsmxt_act.json`).
fn when_ran(folder: &Path) -> (Option<f64>, Option<f64>) {
    fn walk(v: &serde_json::Value, starts: &mut Vec<f64>, ends: &mut Vec<f64>) {
        match v {
            serde_json::Value::Object(o) => {
                for (k, x) in o {
                    let t = x.as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d| d.timestamp_millis() as f64 / 1000.0);
                    match (k.as_str(), t) {
                        ("StartedAtTime", Some(t)) => starts.push(t),
                        ("EndedAtTime", Some(t)) => ends.push(t),
                        _ => walk(x, starts, ends),
                    }
                }
            }
            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, starts, ends)),
            _ => {}
        }
    }
    let Some(v) = read_json::<serde_json::Value>(&folder.join("prov").join("prov-qsmxt_act.json")) else { return (None, None) };
    let (mut starts, mut ends) = (Vec::new(), Vec::new());
    walk(&v, &mut starts, &mut ends);
    (starts.into_iter().reduce(f64::min), ends.into_iter().reduce(f64::max))
}

/// The run records under a folder's `workflow/`: each run's folder and `.pipeline_state.json`.
fn run_dirs(folder: &Path) -> BTreeMap<String, (PathBuf, PipelineState)> {
    let mut out = BTreeMap::new();
    for path in crate::variants::state_files(folder) {
        if let Some(state) = read_json::<PipelineState>(&path) {
            let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
            out.insert(state.run_key.clone(), (dir, state));
        }
    }
    out
}

/// A run's steps in the order its record gives them (else its state's), each with its state and
/// times.
fn steps_of(dir: &Path, state: &PipelineState, status: Option<&qsmxt_protocol::status::RunEntry>) -> Vec<StepDetail> {
    let record: Option<crate::pipeline::runner::RunRecordFile> = std::fs::read_dir(dir).ok().and_then(|d| {
        d.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.to_string_lossy().ends_with("_runrecord.json"))
    }).and_then(|p| read_json(&p));
    let mut steps: Vec<StepDetail> = match &record {
        Some(r) => r.record.steps.iter().map(|s| {
            use qsmxt_engine::record::StepState as R;
            let seconds = step_seconds(dir, &s.id);
            let (st, secs, was) = match s.state {
                R::Computed => (StepState::Done, seconds, None),
                R::Cached => (StepState::Cached, Some(0.0), seconds),
                R::Skipped => (StepState::Skipped, None, None),
            };
            StepDetail { step: s.id.clone(), label: s.label.clone(), short: crate::events::step_short(&s.id, &s.label), state: st, seconds: secs, seconds_when_computed: was }
        }).collect(),
        None => {
            let mut ids: Vec<&String> = state.completed_steps.keys().collect();
            ids.sort();
            ids.into_iter().map(|id| {
                let label = crate::events::step_label(id);
                StepDetail { step: id.clone(), short: crate::events::step_short(id, &label), label, state: StepState::Done, seconds: step_seconds(dir, id), seconds_when_computed: None }
            }).collect()
        }
    };
    // The step a run is on now, or ended on.
    if let Some(e) = status {
        if let (Some(step), true) = (&e.step, matches!(e.state, RunState::Running | RunState::Failed | RunState::Interrupted)) {
            let now = if e.state == RunState::Running { StepState::Running } else { StepState::Failed };
            match steps.iter_mut().find(|s| &s.step == step) {
                Some(s) if s.state != StepState::Done => s.state = now,
                Some(_) => {}
                None => {
                    let label = e.label.clone().unwrap_or_else(|| crate::events::step_label(step));
                    steps.push(StepDetail { step: step.clone(), short: crate::events::step_short(step, &label), label, state: now, seconds: None, seconds_when_computed: None });
                }
            }
        }
    }
    steps
}

/// The plain results' name: "QSMxT defaults" when the settings they were made with
/// (`pipeline_config.toml`) are QSMxT's defaults, "QSMxT (custom settings)" when any setting
/// differs (a run given settings but no `--variant`), and "QSMxT results" while there is no
/// settings file to tell. Settings are compared as `pipelines.diff` compares them.
fn plain_name(folder: &Path) -> &'static str {
    let Ok(config) = crate::pipeline::config::load_config(&folder.join("pipeline_config.toml")) else { return "QSMxT results" };
    let defaults = qsmxt_engine::pipelines::target(&qsmxt_engine::PipelineConfig::default(), qsmxt_engine::pipelines::QSMXT_DEFAULTS, &Default::default());
    match defaults {
        Ok(d) if qsmxt_engine::saved_pipeline::differences(&d, &config).is_empty() => "QSMxT defaults",
        Ok(_) => "QSMxT (custom settings)",
        Err(_) => "QSMxT results",
    }
}

/// One results folder as a reconstruction.
pub fn reconstruction(root: &Root, folder: &Path, also_alive: &dyn Fn(&str) -> bool) -> Option<Reconstruction> {
    let data = root.data(folder)?;
    let status = crate::status::folder_status(folder, data.clone(), also_alive);
    let record = crate::variants::read(folder);
    let plain = record.is_none() && folder.file_name().is_some_and(|n| n == "qsmxt");
    let (slug, name, kind) = match &record {
        None if plain => (None, plain_name(folder).to_string(), ReconKind::Unnamed),
        None => {
            let slug = folder.file_name()?.to_string_lossy().to_string();
            (Some(slug.clone()), pipeline_name(&slug).unwrap_or(slug), ReconKind::Saved)
        }
        Some(r) => {
            let given = if r.name.is_empty() { r.slug.clone() } else { r.name.clone() };
            let named_after_base = r.base_pipeline.as_deref().filter(|b| given == r.slug && given == *b);
            let name = pipeline_name(&given).or_else(|| named_after_base.and_then(pipeline_name)).unwrap_or(given);
            let kind = match (&r.sweep, r.base_pipeline.as_deref()) {
                (Some(_), _) => ReconKind::Sweep,
                (None, Some("qsmxt-defaults" | "qsmxt")) => ReconKind::BuiltIn,
                (None, Some(b)) if pipeline_name(b).is_some() => ReconKind::Toolbox,
                _ => ReconKind::Saved,
            };
            (Some(r.slug.clone()), name, kind)
        }
    };
    let seconds: f64 = run_dirs(folder).values().map(|(dir, state)| {
        steps_of(dir, state, None).iter().filter(|s| s.state == StepState::Done).filter_map(|s| s.seconds).sum::<f64>()
    }).sum();
    let (started, finished) = when_ran(folder);
    let config = folder.join("pipeline_config.toml");
    let methods = folder.join("methods.md");
    let r = record.as_ref();
    Some(Reconstruction {
        folder: data, slug, name, kind,
        base_pipeline: r.and_then(|r| r.base_pipeline.clone()),
        from_pipeline: r.and_then(|r| r.pipeline.clone()),
        sweep: r.and_then(|r| r.sweep.clone()),
        axes: r.map(|r| r.axis_values.iter().map(|(k, v)| AxisValue { key: k.clone(), value: v.clone() }).collect()).unwrap_or_default(),
        status, seconds, started, finished,
        config: config.is_file().then(|| root.data(&config)).flatten(),
        methods: methods.is_file().then(|| root.data(&methods)).flatten().map(|path| MethodsRef {
            path,
            provisional: std::fs::read_to_string(&methods).is_ok_and(|t| t.starts_with(crate::dataset::PROVISIONAL)),
        }),
        created: r.map(|r| r.created.clone()).filter(|c| !c.is_empty()),
        sources: r.zip(folder.parent().and_then(Path::parent).and_then(Path::parent))
            .map(|(r, base)| crate::sources::status(base, r).into_iter().map(source_info).collect()).unwrap_or_default(),
    })
}

/// A source's status, as the protocol says it.
fn source_info(s: crate::sources::SourceStatus) -> qsmxt_protocol::compose::SourceInfo {
    use crate::sources::SourceState as S;
    use qsmxt_protocol::compose::SourceState as P;
    qsmxt_protocol::compose::SourceInfo {
        need: s.need, slug: s.set, name: s.name, detail: s.detail,
        state: match s.state { S::Current => P::Current, S::Stale => P::Stale, S::Orphaned => P::Orphaned },
    }
}

/// `results.list`: a dataset's reconstructions.
pub fn list(root: &Root, dataset: &DataPath, also_alive: &dyn Fn(&str) -> bool) -> ResultsList {
    let dir = root.native(dataset);
    let reconstructions = folders(&dir).iter().filter_map(|f| reconstruction(root, f, also_alive)).collect();
    ResultsList { dataset: dataset.clone(), reconstructions }
}

#[derive(serde::Deserialize)]
struct ResourcesFile {
    #[serde(default)]
    interval_s: f64,
    #[serde(default)]
    samples: Vec<ResourceSample>,
    #[serde(default)]
    steps: Vec<ResourceStep>,
    #[serde(default)]
    process_file: Option<String>,
    #[serde(default)]
    process_t0: Option<f64>,
}

/// A run's resource timeline: its `resources.json`, or, for a run that shared its process, its
/// window of the process's samples.
fn resources(folder: &Path, run_dir: &Path) -> Option<Resources> {
    let r: ResourcesFile = read_json(&run_dir.join("resources.json"))?;
    let mut samples = r.samples;
    if samples.is_empty() {
        if let Some(p) = r.process_file.as_deref().and_then(|f| read_json::<ResourcesFile>(&folder.join("workflow").join(f))) {
            let t0 = r.process_t0.unwrap_or(0.0);
            let end = t0 + r.steps.iter().map(|s| s.end).fold(0.0, f64::max);
            samples = p.samples.into_iter().filter(|s| s.t >= t0 && s.t <= end).map(|s| ResourceSample { t: s.t - t0, ..s }).collect();
        }
    }
    Some(Resources { interval_s: r.interval_s, samples, steps: r.steps })
}

/// `results.get`: one reconstruction and its runs (`runs`: only those).
pub fn detail(root: &Root, folder: &DataPath, runs: Option<&[String]>, also_alive: &dyn Fn(&str) -> bool) -> Option<ResultsDetail> {
    let dir = root.native(folder);
    let reconstruction = reconstruction(root, &dir, also_alive)?;
    let on_disk = run_dirs(&dir);
    let status: &FolderStatus = &reconstruction.status;
    let mut out = Vec::new();
    for s in &status.runs {
        if runs.is_some_and(|only| !only.contains(&s.key)) {
            continue;
        }
        let entities = parse_entities(&format!("{}.nii", s.key)).map(|e| Entities {
            subject: e.subject, session: e.session, acquisition: e.acquisition, reconstruction: e.reconstruction, inversion: e.inversion,
            run: e.run, suffix: e.suffix,
        }).unwrap_or_default();
        let (steps, outputs, workflow_dir, res) = match on_disk.get(&s.key) {
            Some((run_dir, state)) => {
                let steps = steps_of(run_dir, state, Some(&s.entry));
                let mut outputs = Vec::new();
                for step in &steps {
                    let Some(rec) = state.completed_steps.get(&step.step) else { continue };
                    for p in rec.outputs.iter().filter(|p| !bookkeeping(p) && !sidecar_of(p, &rec.outputs) && p.exists()) {
                        let mut o = classify(p, Some(&step.step));
                        match root.recorded(p) {
                            Some(d) => o.path = d.to_string(),
                            None => continue,
                        }
                        outputs.push(o);
                    }
                }
                (steps, outputs, root.data(run_dir), resources(&dir, run_dir))
            }
            None => (Vec::new(), Vec::new(), None, None),
        };
        let peak_bytes = res.as_ref().map(|r| r.samples.iter().filter_map(|s| s.rss_bytes).fold(0.0, f64::max)).filter(|p| *p > 0.0);
        out.push(RunDetail {
            key: s.key.clone(), kind: s.kind, group: s.group.clone(), entities, state: s.entry.state, error: s.entry.error.clone(), workflow_dir, steps, outputs, resources: res, peak_bytes,
        });
    }
    Some(ResultsDetail { reconstruction, runs: out })
}

/// `variants.list`: a dataset's variants.
pub fn variants(root: &Root, dataset: &DataPath, also_alive: &dyn Fn(&str) -> bool) -> Vec<VariantInfo> {
    let base = root.native(dataset);
    crate::variants::list(&base).into_iter().filter_map(|r| {
        let dir = crate::variants::container(&base).join(&r.slug);
        let folder = root.data(&dir)?;
        Some(VariantInfo {
            status: crate::status::folder_status(&dir, folder.clone(), also_alive),
            folder, slug: r.slug, name: r.name, base_pipeline: r.base_pipeline, from_pipeline: r.pipeline, sweep: r.sweep,
            axes: r.axis_values.into_iter().map(|(key, value)| AxisValue { key, value }).collect(), created: r.created,
        })
    }).collect()
}

#[cfg(test)]
#[path = "results_tests.rs"]
mod tests;
