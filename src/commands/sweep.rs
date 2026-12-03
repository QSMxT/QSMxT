//! Sweeps on the command line ([`qsmxt_engine::sweep`]): `qsmxt run --sweep`, `--sweep-file` and
//! `--variants`, the checks made before the first variant runs, the dry run's table, and
//! `qsmxt sweep init`.
//!
//! A sweep is a set of named variants ([`qsmxt_io::variants`]) of one base pipeline. Its folder,
//! `qsmxt-variants/sweeps/<name>/`, holds the sweep as given (`sweep.toml`), the variants it
//! expanded to (`variants.tsv`), its methods text and its log.

use std::collections::BTreeMap;
use std::path::Path;

use log::warn;

use qsmxt_engine::sweep::{self, SweepSpec, SweepVariant};
use qsmxt_engine::PipelineConfig;
use qsmxt_io::bids::discovery::QsmRun;
use qsmxt_io::error::QsmxtError;
use qsmxt_io::library::{self, Found};
use qsmxt_io::variants::{self, Variant};

use crate::cli::{DatasetArgs, SweepArgs, SweepCommand};

fn err(msg: impl Into<String>) -> QsmxtError {
    QsmxtError::Config(msg.into())
}

pub fn execute(command: SweepCommand) -> qsmxt_io::Result<()> {
    match command {
        SweepCommand::Init { output: None } => print!("{}", sweep::TEMPLATE),
        SweepCommand::Init { output: Some(path) } => {
            if path.exists() {
                return Err(err(format!("{} already exists: choose another file", path.display())));
            }
            fs_err::write(&path, sweep::TEMPLATE)?;
            println!("Wrote {}: edit it, then run it with qsmxt run <bids> --sweep-file {}", path.display(), path.display());
        }
    }
    Ok(())
}

/// One variant of a planned sweep: its name, and what the sweep made of it.
#[derive(Debug)]
pub(crate) struct PlannedVariant {
    pub variant: Variant,
    pub sweep: SweepVariant,
}

/// A sweep checked and ready to run: every variant the data can run, under a name that can take
/// its results, and what was left out.
#[derive(Debug)]
pub(crate) struct Planned {
    pub name: String,
    pub base: PipelineConfig,
    pub variants: Vec<PlannedVariant>,
    pub excluded: Vec<String>,
    /// Variants the data cannot run, with why (with `skip_invalid`; otherwise the sweep is refused).
    pub refused: Vec<(String, String)>,
    /// Variants that compute the same as an earlier one: (dropped, kept).
    pub duplicates: Vec<(String, String)>,
    /// The sweep as given (the file, or the flags written as one).
    pub spec_text: String,
}

/// The sweep's name, before anything else is read: the file's `name`, `--sweep-name`, `sweep` for
/// `--sweep` flags, and `variants` for `--variants`. The log goes into its folder.
pub(crate) fn sweep_name(args: &SweepArgs) -> qsmxt_io::Result<String> {
    if let Some(path) = &args.sweep_file {
        let text = fs_err::read_to_string(path)?;
        return SweepSpec::parse(&text).map(|s| s.name).map_err(|e| err(format!("{}: {e}", path.display())));
    }
    if !args.sweep.is_empty() {
        return Ok(args.sweep_name.clone().unwrap_or_else(|| "sweep".into()));
    }
    Ok("variants".into())
}

/// A TOML string.
fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// The sweep the arguments give, with its text, and the base it starts from: the file's `base`
/// when it names one (with the command line's settings on top), else `base`.
fn spec_of(args: &SweepArgs, dataset: &DatasetArgs, settings: &crate::cli_settings::SettingsArgs,
           base: &PipelineConfig) -> qsmxt_io::Result<(SweepSpec, String, PipelineConfig)> {
    if let Some(path) = &args.sweep_file {
        let text = fs_err::read_to_string(path)?;
        let spec = SweepSpec::parse(&text).map_err(|e| err(format!("{}: {e}", path.display())))?;
        let Some(name) = &spec.base else { return Ok((spec, text, base.clone())) };
        if dataset.config.is_some() || settings.given.iter().any(|g| g.flag.long == "pipeline") {
            return Err(err(format!(
                "{} names its base pipeline ({name}): leave --config and --pipeline out, or the base out of the file",
                path.display())));
        }
        let found = library::find(name, Some(&dataset.bids_dir))?;
        let from = library::config_of(&found)?;
        let base = crate::cli_settings::build_config(from, settings)?;
        return Ok((spec, text, base));
    }
    let mut spec = SweepSpec { max_variants: sweep::MAX_VARIANTS, ..Default::default() };
    let mut text;
    if !args.sweep.is_empty() {
        spec.name = sweep_name(args)?;
        spec.axes = args.sweep.iter().map(|a| sweep::axis_from_flag(a)).collect::<Result<_, _>>().map_err(err)?;
        text = format!("name = {}\nmode = \"product\"\n\n[axes]\n", quoted(&spec.name));
        for a in &spec.axes {
            let values: Vec<String> = a.values.iter().map(|v| v.value.to_string()).collect();
            text.push_str(&format!("{} = [{}]\n", quoted(&a.key), values.join(", ")));
        }
    } else {
        spec.name = "variants".into();
        text = format!("name = {}\n", quoted(&spec.name));
        for p in &args.variants {
            let label = match library::find(p, Some(&dataset.bids_dir))? {
                Found::BuiltIn(id) => id.to_string(),
                Found::Saved(s) => s.name().to_string(),
            };
            text.push_str(&format!("\n[[variant]]\nlabel = {}\npipeline = {}\n", quoted(&label), quoted(p)));
            spec.variants.push(sweep::ExplicitVariant { label: Some(label), pipeline: Some(p.clone()), ..Default::default() });
        }
    }
    Ok((spec, text, base.clone()))
}

/// Expand and check the sweep the arguments give, on the runs it will run on: every variant
/// applied ([`sweep::expand`]), duplicates run once ([`sweep::dedupe`], on the first run's scan),
/// each variant checked as a run is ([`qsmxt_io::pipeline::requirements::check_runs`]), the count
/// held to the limit, and each name checked against the results it may already hold. Nothing is
/// written.
pub(crate) fn plan(
    args: &SweepArgs, dataset: &DatasetArgs, settings: &crate::cli_settings::SettingsArgs, base: &PipelineConfig,
    runs: &[QsmRun],
) -> qsmxt_io::Result<Planned> {
    let (spec, spec_text, base) = spec_of(args, dataset, settings, base)?;
    let bids = dataset.bids_dir.clone();
    let lookup = move |config: &PipelineConfig, name: &str| -> Result<PipelineConfig, String> {
        match library::find(name, Some(&bids)).map_err(|e| e.to_string())? {
            Found::BuiltIn(id) => sweep::builtin_only(config, id),
            Found::Saved(s) => Ok(s.config.clone()),
        }
    };
    let expansion = sweep::expand(&spec, &base, &lookup);
    if !expansion.problems.is_empty() {
        return Err(err(format!("Sweep '{}' cannot be expanded:\n  {}", spec.name, expansion.problems.join("\n  "))));
    }
    let facts = runs.first().map(|r| qsmxt_io::pipeline::requirements::scan_facts(r, &base));
    let (variants, duplicates) = match &facts {
        Some(f) => sweep::dedupe(expansion.variants, f),
        None => (expansion.variants, vec![]),
    };
    let skip_invalid = args.skip_invalid || spec.skip_invalid;
    let mut refused = Vec::new();
    let mut kept = Vec::new();
    for v in variants {
        match qsmxt_io::pipeline::requirements::check_runs(runs, &v.config) {
            Ok(()) => kept.push(v),
            Err(e) => refused.push((v.slug.clone(), e.to_string().replace('\n', " "))),
        }
    }
    if !refused.is_empty() && !skip_invalid {
        let lines: Vec<String> = refused.iter().map(|(s, e)| format!("{s}: {e}")).collect();
        return Err(err(format!(
            "Sweep '{}': {} variant(s) cannot run on this data (pass --skip-invalid, or set skip_invalid = true, to run the others):\n  {}",
            spec.name, refused.len(), lines.join("\n  "))));
    }
    let max = args.max_variants.unwrap_or(spec.max_variants);
    if kept.len() > max {
        return Err(err(format!(
            "Sweep '{}' has {} variants × {} run(s), more than its limit of {max}: raise it with --max-variants (or max_variants in the sweep file)",
            spec.name, kept.len(), runs.len())));
    }
    if kept.len() > sweep::WARN_VARIANTS {
        warn!("Sweep '{}' has {} variants × {} run(s): {} runs to compute; check the dry run (--dry) first",
            spec.name, kept.len(), runs.len(), kept.len() * runs.len());
    }
    let mut planned = Vec::new();
    let mut conflicts = Vec::new();
    for v in kept {
        let variant = Variant::new(&v.slug)?;
        if let Err(e) = variants::check(dataset.base_dir(), &variant, &v.config, args.replace_variants) {
            conflicts.push(e.to_string());
        }
        planned.push(PlannedVariant { variant, sweep: v });
    }
    if !conflicts.is_empty() {
        return Err(err(format!("{}\n(pass --replace-variants to replace them)", conflicts.join("\n"))));
    }
    Ok(Planned { name: spec.name, base, variants: planned, excluded: expansion.excluded, refused, duplicates, spec_text })
}

/// The axis values of a variant as `variant.json` records them.
pub(crate) fn axis_values(v: &SweepVariant) -> BTreeMap<String, serde_json::Value> {
    v.axis_values.iter().cloned().collect()
}

/// Write the sweep's folder: the sweep as given, the variants it expanded to, and its methods.
pub(crate) fn write_files(base_dir: &Path, planned: &Planned) -> qsmxt_io::Result<std::path::PathBuf> {
    let dir = variants::sweep_dir(base_dir, &planned.name);
    fs_err::create_dir_all(&dir)?;
    fs_err::write(dir.join("sweep.toml"), &planned.spec_text)?;
    let mut tsv = String::from("variant\tconfig_hash\taxis_values\tstatus\n");
    for p in &planned.variants {
        let values = serde_json::to_string(&axis_values(&p.sweep)).unwrap_or_default();
        tsv.push_str(&format!("{}\t{}\t{values}\trun\n", p.variant.slug, qsmxt_engine::cache::config_hash(&p.sweep.config)));
    }
    for s in &planned.excluded {
        tsv.push_str(&format!("{s}\t\t\texcluded\n"));
    }
    for (s, why) in &planned.refused {
        tsv.push_str(&format!("{s}\t\t\trefused: {}\n", why.replace('\t', " ")));
    }
    for (s, kept) in &planned.duplicates {
        tsv.push_str(&format!("{s}\t\t\tduplicate of {kept}\n"));
    }
    fs_err::write(dir.join("variants.tsv"), tsv)?;
    fs_err::write(dir.join("methods.md"), methods(planned))?;
    Ok(dir)
}

/// The sweep's methods text ([`qsmxt_engine::methods::sweep::sweep_methods`]).
pub(crate) fn methods(planned: &Planned) -> String {
    let variants: Vec<SweepVariant> = planned.variants.iter().map(|p| p.sweep.clone()).collect();
    let refused: Vec<String> = planned.refused.iter().map(|(s, _)| s.clone()).collect();
    qsmxt_engine::methods::sweep::sweep_methods(&planned.base, &variants, &planned.excluded, &refused, &planned.duplicates, "qsmxt")
}

/// What `qsmxt run --dry` prints for a sweep: one row per variant (what it changes from the base,
/// its estimated peak on the first run, and whether it already holds results), what was left out,
/// and the sweep's methods text.
pub(crate) fn print_dry(base_dir: &Path, planned: &Planned, runs: &[QsmRun], n_procs: usize) {
    let profile = qsmxt_engine::memory::MemoryProfile::this_build(n_procs);
    let peak = |config: &PipelineConfig| runs.iter().map(|r| {
        let scan = qsmxt_engine::memory::RunScan {
            dims: r.dims, n_echoes: r.echoes.len(), n_coils: r.coils.as_ref().map_or(1, |c| c.len()), has_magnitude: r.has_magnitude,
        };
        qsmxt_engine::memory::run_peak_bytes(&scan, config, &profile)
    }).max().unwrap_or(0);
    let rows: Vec<[String; 4]> = planned.variants.iter().map(|p| {
        let d = qsmxt_engine::saved_pipeline::differences(&planned.base, &p.sweep.config);
        let mut differs: Vec<String> = d.iter().take(3).map(|d| format!("{} {}", d.label, d.to)).collect();
        if d.len() > 3 {
            differs.push(format!("{} more", d.len() - 3));
        }
        let differs = if differs.is_empty() { "—".to_string() } else { differs.join(", ") };
        let status = match variants::read(&p.variant.dir(base_dir)) {
            Some(r) if r.config_hash == qsmxt_engine::cache::config_hash(&p.sweep.config) => format!("{} (kept)", r.status),
            Some(_) => "replaced".to_string(),
            None => "new".to_string(),
        };
        [p.variant.slug.clone(), differs, qsmxt_engine::memory::format_bytes(peak(&p.sweep.config)), status]
    }).collect();
    let header = ["variant".to_string(), "differs from base".to_string(), "peak".to_string(), "status".to_string()];
    let width = |i: usize| rows.iter().chain(std::iter::once(&header)).map(|r| r[i].chars().count()).max().unwrap_or(0);
    let (w0, w1, w2) = (width(0), width(1), width(2));
    println!();
    println!("Sweep '{}' (a run writes its files to {}):", planned.name, variants::sweep_dir(base_dir, &planned.name).display());
    for r in std::iter::once(&header).chain(&rows) {
        println!("  {:<w0$}  {:<w1$}  {:>w2$}  {}", r[0], r[1], r[2], r[3]);
    }
    for s in &planned.excluded {
        println!("  {s}: excluded");
    }
    for (s, why) in &planned.refused {
        println!("  {s}: refused, {why}");
    }
    for (s, kept) in &planned.duplicates {
        println!("  {s}: computes the same as {kept}, run once");
    }
    let worst = planned.variants.iter().map(|p| peak(&p.sweep.config)).max().unwrap_or(0);
    println!("{} variant(s) × {} run(s), est. peak {}", planned.variants.len(), runs.len(), qsmxt_engine::memory::format_bytes(worst));
    println!();
    println!("Sweep methods (a run writes them to {}):", variants::sweep_dir(base_dir, &planned.name).join("methods.md").display());
    println!();
    print!("{}", methods(planned));
}

#[cfg(test)]
mod tests;
