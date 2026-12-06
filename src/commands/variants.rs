//! Named variants ([`qsmxt_io::variants`]): `--variant` on `run`, `slurm` and `aggregate`, and
//! `qsmxt variants`.

use std::path::Path;

use qsmxt_io::library::{self, Found};
use qsmxt_io::variants::{self, Variant};

use crate::cli::{VariantArgs, VariantsCommand};

/// The variant `--variant` names: the name given, or, bare, the name of the pipeline `--pipeline`
/// gives (a saved pipeline's, or a built-in's id). `None` without `--variant`.
pub(crate) fn resolve(
    args: &VariantArgs, settings: &crate::cli_settings::SettingsArgs, bids: &Path,
) -> qsmxt_io::Result<Option<Variant>> {
    let Some(name) = args.variant.as_deref() else { return Ok(None) };
    if !name.trim().is_empty() {
        let mut v = Variant::new(name)?;
        v.from_pipeline = args.from_pipeline.clone();
        return Ok(Some(v));
    }
    let pipeline = settings.given.iter().find(|g| g.flag.long == "pipeline").and_then(|g| g.values.first());
    let Some(pipeline) = pipeline else {
        return Err(qsmxt_io::error::QsmxtError::Config(
            "--variant without a name takes the name of the pipeline given with --pipeline: give a pipeline, \
             or name the variant (--variant <name>)".into()));
    };
    let name = match library::find(pipeline, Some(bids))? {
        Found::BuiltIn(id) => id.to_string(),
        Found::Saved(s) => s.name().to_string(),
    };
    Variant::new(&name).map(Some)
}

pub fn execute(command: VariantsCommand) -> qsmxt_io::Result<()> {
    match command {
        VariantsCommand::List { dir } => print!("{}", list_text(&dir)),
        VariantsCommand::Keep { dir, name } => {
            let r = variants::keep(&dir, &Variant::new(&name)?)?;
            println!("The results in {} are now variant '{}' ({})", dir.join("derivatives/qsmxt").display(), r.name,
                Variant::new(&name)?.dir(&dir).display());
        }
        VariantsCommand::Gc { dir, dry } => {
            let gone = variants::gc(&dir, dry)?;
            let verb = if dry { "Would remove" } else { "Removed" };
            println!("{verb} {} unused step(s) from the step store", gone.len());
            for d in gone {
                println!("  {}", d.display());
            }
        }
        VariantsCommand::Rename { dir, old, new, dry, force, json } => {
            let r = variants::rename(&dir, &old, &new, force, dry)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&r).map_err(|e| qsmxt_io::error::QsmxtError::Config(e.to_string()))?);
            } else {
                print!("{}", renamed_text(&r));
            }
        }
        VariantsCommand::RmRun { dir, name, runs, dry } => {
            let variant = Variant::new(&name)?;
            let folder = variant.dir(&dir);
            if variants::read(&folder).is_none() {
                return Err(qsmxt_io::error::QsmxtError::Config(format!("No variant '{name}' in {} (`qsmxt variants list`)",
                    variants::container(&dir).display())));
            }
            let r = variants::remove_runs(&folder, &runs, dry)?;
            println!("{} {} run(s) from variant '{}':", if dry { "Would remove" } else { "Removed" }, r.runs.len(), variant.slug);
            for p in &r.removed {
                println!("  {}", p.display());
            }
            if !r.steps_freed.is_empty() {
                println!("and {} unused step(s) from the step store", r.steps_freed.len());
            }
        }
        VariantsCommand::Rm { dir, name, dry, with_dependents, orphan } => {
            let deps = if with_dependents { variants::Dependents::Remove }
                else if orphan { variants::Dependents::Orphan } else { variants::Dependents::Refuse };
            let path = variants::remove_with(&dir, &name, dry, deps)?;
            println!("{} {}", if dry { "Would remove" } else { "Removed" }, path.display());
        }
    }
    Ok(())
}

/// What `qsmxt variants rename` prints.
pub(crate) fn renamed_text(r: &variants::Renamed) -> String {
    let (verb, update) = if r.dry { ("Would rename", "Would update") } else { ("Renamed", "Updated") };
    let mut out = format!("{verb} variant '{}' ({}) to '{}' ({})", r.old_name, r.old_slug, r.name, r.slug);
    if r.moved {
        out.push_str(&format!(": {} → {}", r.container.join(&r.old_slug).display(), r.container.join(&r.slug).display()));
    }
    out.push_str(&format!("\n{update}, in {}:\n", r.container.display()));
    for p in &r.updated {
        out.push_str(&format!("  {}\n", p.display()));
    }
    if !r.stale_comparisons.is_empty() {
        out.push_str(&format!("These comparisons still name it '{}': run `qsmxt compare` again to remake them\n", r.old_slug));
        for p in &r.stale_comparisons {
            out.push_str(&format!("  {}\n", p.display()));
        }
    }
    out
}

/// `qsmxt variants list`.
pub(crate) fn list_text(dir: &Path) -> String {
    let records = variants::list(dir);
    if records.is_empty() {
        return format!("No variants in {}\n", variants::container(dir).display());
    }
    let rows: Vec<[String; 4]> = records.iter().map(|r| {
        let mut runs = if r.runs_failed > 0 { format!("{} ok, {} failed", r.runs_ok, r.runs_failed) } else { format!("{} ok", r.runs_ok) };
        // The sets it builds on, and whether they still hold what it was made from.
        let sources = qsmxt_io::sources::status(dir, r);
        if !sources.is_empty() {
            let on: Vec<String> = sources.iter().map(|s| match s.state {
                qsmxt_io::sources::SourceState::Current => format!("{}: {}", s.need, s.set),
                qsmxt_io::sources::SourceState::Stale => format!("{}: {} (stale)", s.need, s.set),
                qsmxt_io::sources::SourceState::Orphaned => format!("{}: {} (removed)", s.need, s.set),
            }).collect();
            runs.push_str(&format!("  builds on {}", on.join(", ")));
        }
        [r.slug.clone(), r.name.clone(), r.status.clone(), runs]
    }).collect();
    let width = |i: usize| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0);
    let (w0, w1, w2) = (width(0), width(1), width(2));
    let mut out = format!("Variants in {}:\n", variants::container(dir).display());
    for r in rows {
        out.push_str(&format!("  {:<w0$}  {:<w1$}  {:<w2$}  {}\n", r[0], r[1], r[2], r[3]));
    }
    out
}

#[cfg(test)]
mod tests;
