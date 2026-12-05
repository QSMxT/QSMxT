//! `qsmxt pipelines`: the saved-pipeline library ([`qsmxt_io::library`]).

use std::path::Path;

use qsmxt_engine::saved_pipeline::{differences, Difference};
use qsmxt_engine::PipelineConfig;
use qsmxt_io::library::{self, Found, Place, Saved};

use crate::cli::{PipelinesCommand, PipelinesSaveArgs};

pub fn execute(command: PipelinesCommand) -> qsmxt_io::Result<()> {
    match command {
        PipelinesCommand::List { bids } => print!("{}", list_text(bids.as_deref())?),
        PipelinesCommand::Show { name, diff, bids, run, methods, graph, json } => {
            let (bids, run) = (bids.as_deref(), run.as_deref());
            if json {
                print!("{}", details::json_text(&name, bids, run)?);
            } else if methods || graph.is_some() {
                let config = library::config_of(&library::find(&name, bids)?)?;
                let d = details::details(&config, bids, run)?;
                match graph {
                    Some(format) => print!("{}", details::graph_text(&d.graph, format)),
                    None => print!("{}", d.methods),
                }
            } else {
                print!("{}", show_text(&name, diff.as_deref(), bids)?);
            }
        }
        PipelinesCommand::New { tui: _, from, bids } => design(qsmxt_tui::TaskSpec::NewPipeline { bids, from })?,
        PipelinesCommand::Edit { name, tui: _, bids } => design(qsmxt_tui::TaskSpec::EditPipeline { name, bids })?,
        PipelinesCommand::Save(args) => save(args)?,
        PipelinesCommand::Rename { name, new_name } => {
            let s = library::rename(&name, &new_name)?;
            println!("Renamed '{name}' to '{}' ({})", s.name(), s.path.display());
        }
        PipelinesCommand::Copy { name, new_name, bids } => {
            let s = library::copy(&name, &new_name, bids.as_deref())?;
            println!("Copied '{name}' to '{}' ({})", s.name(), s.path.display());
        }
        PipelinesCommand::Rm { name } => {
            let path = library::remove(&name)?;
            println!("Removed '{name}' ({})", path.display());
        }
        PipelinesCommand::Export { name, file, bids } => {
            library::export(&name, &file, bids.as_deref())?;
            println!("Wrote '{name}' to {}", file.display());
        }
        PipelinesCommand::Import { file, name, replace } => {
            let (s, dropped) = library::import(&file, name.as_deref(), replace)?;
            println!("Saved '{}' to {}", s.name(), s.path.display());
            say_dropped(&dropped);
        }
        PipelinesCommand::SaveToDataset { name, bids_dir, replace } => {
            let path = library::save_to_dataset(&name, &bids_dir, replace)?;
            println!("Wrote '{name}' to {}", path.display());
        }
    }
    Ok(())
}

/// `qsmxt pipelines new|edit --tui`: the TUI's Design task. Saved: say where (status 0).
/// Discarded: say so, and leave with status 3 ([`qsmxt_tui::EXIT_DISCARDED`]), so a script or the
/// page can tell it from an error (1).
fn design(spec: qsmxt_tui::TaskSpec) -> qsmxt_io::Result<()> {
    match qsmxt_tui::run_task(std::sync::Arc::new(super::update::TuiInstaller), spec)? {
        qsmxt_tui::Outcome::PipelineSaved { name, path } => {
            println!("Saved '{name}' to {}", path.display());
            Ok(())
        }
        _ => {
            println!("Discarded: nothing was saved");
            std::process::exit(qsmxt_tui::EXIT_DISCARDED);
        }
    }
}

fn say_dropped(dropped: &[&str]) {
    if !dropped.is_empty() {
        println!("Left out, as they belong to a dataset: {}", dropped.join(", "));
    }
}

fn save(args: PipelinesSaveArgs) -> qsmxt_io::Result<()> {
    let PipelinesSaveArgs { name, description, replace, config, pipeline } = args;
    let config = super::run::build_config(config.as_deref(), None, &pipeline)?;
    let (s, dropped) = library::save(&name, description.as_deref().unwrap_or_default(), &config, replace)?;
    println!("Saved '{}' to {}", s.name(), s.path.display());
    say_dropped(&dropped);
    println!("Run it with: qsmxt run <bids_dir> --pipeline {}", s.slug);
    Ok(())
}

/// How a saved pipeline reads against QSMxT's defaults: the toolbox pipeline it follows, with its
/// departures, or how many settings it changes.
fn from_text(config: &PipelineConfig) -> String {
    let status = qsmxt_engine::pipelines::status(config, &Default::default());
    if status.pipeline.is_some() {
        return status.text();
    }
    match differences(&PipelineConfig::default(), config).len() {
        1 => "1 setting differs from QSMxT defaults".into(),
        n => format!("{n} settings differ from QSMxT defaults"),
    }
}

/// Rows of `cells`, each column padded to its widest cell.
fn table(rows: &[Vec<String>]) -> String {
    let widths: Vec<usize> = (0..rows.first().map_or(0, Vec::len))
        .map(|i| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0)).collect();
    rows.iter().map(|r| {
        let line: Vec<String> = r.iter().zip(&widths).map(|(c, w)| format!("{c:<w$}")).collect();
        format!("  {}\n", line.join("  ").trim_end())
    }).collect()
}

fn saved_rows(saved: &[Saved]) -> Vec<Vec<String>> {
    saved.iter().map(|s| {
        let modified = s.header.modified.split('T').next().unwrap_or_default().to_string();
        vec![s.slug.clone(), s.name().to_string(), modified, from_text(&s.config)]
    }).collect()
}

/// `qsmxt pipelines list`.
pub(crate) fn list_text(bids: Option<&Path>) -> qsmxt_io::Result<String> {
    let mut out = String::from("Built in:\n");
    let built_in: Vec<Vec<String>> = qsmxt_engine::pipelines::pipelines().iter()
        .map(|p| vec![p.id.to_string(), p.name.to_string()]).collect();
    out.push_str(&table(&built_in));
    if let Some(b) = bids {
        let dir = library::dataset_dir(b);
        out.push_str(&format!("\nThis dataset ({}):\n", dir.display()));
        let saved = library::list(&dir, Place::Dataset);
        out.push_str(&if saved.is_empty() { "  none\n".into() } else { table(&saved_rows(&saved)) });
    }
    let dir = library::library_dir()?;
    out.push_str(&format!("\nYour library ({}):\n", dir.display()));
    let saved = library::list(&dir, Place::Library);
    out.push_str(&if saved.is_empty() {
        "  none: save one with `qsmxt pipelines save <name>`\n".into()
    } else {
        table(&saved_rows(&saved))
    });
    Ok(out)
}

fn name_of(found: &Found) -> String {
    match found {
        Found::BuiltIn(id) => qsmxt_engine::pipelines::pipeline(id).map_or(id.to_string(), |p| p.name.to_string()),
        Found::Saved(s) => s.name().to_string(),
    }
}

/// `qsmxt pipelines show`.
pub(crate) fn show_text(name: &str, diff: Option<&str>, bids: Option<&Path>) -> qsmxt_io::Result<String> {
    let found = library::find(name, bids)?;
    let config = library::config_of(&found)?;
    let mut out = format!("{}\n", name_of(&found));
    match &found {
        Found::BuiltIn(id) => out.push_str(&format!("  built in ({id})\n")),
        Found::Saved(s) => {
            if !s.header.description.is_empty() {
                out.push_str(&format!("  {}\n", s.header.description));
            }
            out.push_str(&format!("  {}\n", s.path.display()));
        }
    }
    let (base_name, base) = match diff {
        Some(other) => {
            let f = library::find(other, bids)?;
            (name_of(&f), library::config_of(&f)?)
        }
        None => ("QSMxT defaults".to_string(), PipelineConfig::default()),
    };
    let d = differences(&base, &config);
    if d.is_empty() {
        out.push_str(&format!("\nThe same settings as {base_name}.\n"));
        return Ok(out);
    }
    out.push_str(&format!("\nSettings that differ from {base_name}:\n"));
    let rows: Vec<Vec<String>> = d.iter()
        .map(|Difference { label, from, to, .. }| vec![label.to_string(), format!("{from} → {to}")]).collect();
    out.push_str(&table(&rows));
    Ok(out)
}

pub(crate) mod details;

#[cfg(test)]
mod tests;
