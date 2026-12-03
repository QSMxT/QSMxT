//! `qsmxt variants rename`: give a variant a new name, moving its folder to the new name's slug and
//! updating every record that names it.
//!
//! The step store is keyed by run and step key, never by variant, so its folders stay as they are;
//! the variant's state files refer to them by their own paths, which do not change. What names the
//! variant is rewritten: its `variant.json`, `dataset_description.json` and the paths into its own
//! folder in its JSON files, the container's index, and the sweeps' `variants.tsv` and
//! `methods.md`. Comparisons (`qsmxt compare`) are not rewritten: they are listed, to be made again.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{container, err, read, Variant, RECORD};

/// What [`rename`] did, or with `dry`, would do.
#[derive(Debug, Clone, Serialize)]
pub struct Renamed {
    pub old_slug: String,
    pub old_name: String,
    pub slug: String,
    pub name: String,
    /// The variants' container (absolute).
    pub container: PathBuf,
    /// Whether the folder moves: false when the new name has the old slug.
    pub moved: bool,
    /// The files rewritten, relative to the container, where they are after the rename.
    pub updated: Vec<PathBuf>,
    /// The comparisons that name the old slug, relative to the container: run `qsmxt compare`
    /// again to remake them.
    pub stale_comparisons: Vec<PathBuf>,
    pub dry: bool,
}

/// Rename the variant `old` (its name or slug) under `base` to `new_name`. Refused when the new
/// slug is taken, reserved or invalid, while a run holds the variant ([`super::in_use`]), and,
/// unless `force`, while its `variant.json` says it is running. With `dry`, changes nothing.
pub fn rename(base: &Path, old: &str, new_name: &str, force: bool, dry: bool) -> crate::Result<Renamed> {
    let base = &std::path::absolute(base)?;
    let c = container(base);
    let old_slug = qsmxt_engine::saved_pipeline::slug(old).map_err(err)?;
    let from = c.join(&old_slug);
    let Some(mut record) = read(&from) else {
        return Err(err(format!("No variant '{old}' in {} (`qsmxt variants list`)", c.display())));
    };
    let new = Variant::new(new_name)?;
    let to = new.dir(base);
    let moved = new.slug != old_slug;
    if moved && to.exists() {
        return Err(err(format!("Variant '{}' already exists ({}): choose another name", new.slug, to.display())));
    }
    if !moved && new.name == record.name {
        return Err(err(format!("Variant '{old_slug}' is already called '{}'", record.name)));
    }
    if super::in_use(&from) {
        return Err(err(format!("Variant '{old_slug}' is being run: rename it once the run has finished")));
    }
    if record.status == "running" && !force {
        return Err(err(format!(
            "Variant '{old_slug}' is recorded as running: its runs may still be going (Slurm jobs, or on another computer), \
             or one stopped before finishing. Rename it once they have finished, or pass --force if none is running")));
    }
    let mut renamed = Renamed {
        old_slug: old_slug.clone(), old_name: record.name.clone(), slug: new.slug.clone(), name: new.name.clone(),
        container: c.clone(), moved, updated: Vec::new(), stale_comparisons: stale_comparisons(&c, &old_slug), dry,
    };
    if moved && !dry {
        fs_err::rename(&from, &to)?;
    }
    // Where the folder is now, for reading and writing.
    let here = if dry { &from } else { &to };
    let mut update = |path: PathBuf, text: Option<String>| -> crate::Result<()> {
        let Some(text) = text else { return Ok(()) };
        if !dry {
            super::write_atomic(&path, &text)?;
        }
        let rel = path.strip_prefix(&c).unwrap_or(&path);
        let rel = rel.strip_prefix(&old_slug).map(|r| Path::new(&new.slug).join(r)).unwrap_or_else(|_| rel.to_path_buf());
        renamed.updated.push(rel);
        Ok(())
    };

    record.slug = new.slug.clone();
    record.name = new.name.clone();
    update(here.join(RECORD), Some(serde_json::to_string_pretty(&record).map_err(|e| err(e.to_string()))?))?;
    let description = here.join("dataset_description.json");
    if let Ok(text) = fs_err::read_to_string(&description) {
        update(description, Some(super::described(&text, &new, &record.config_hash)?))?;
    }
    if moved {
        for path in json_files(here) {
            if path.file_name().is_some_and(|n| n == RECORD || n == "dataset_description.json") {
                continue;
            }
            update(path.clone(), repathed(&path, &from, &to)?)?;
        }
    }
    for (path, text) in sweep_records(&c, &old_slug, &new.slug) {
        update(path, Some(text))?;
    }
    if !dry {
        super::write_index(base)?;
    }
    renamed.updated.push(PathBuf::from(super::INDEX));
    Ok(renamed)
}

/// The JSON files in a variant's folder.
fn json_files(dir: &Path) -> Vec<PathBuf> {
    let pattern = format!("{}/**/*.json", glob::Pattern::escape(&dir.display().to_string()));
    let options = glob::MatchOptions { require_literal_leading_dot: false, ..Default::default() };
    glob::glob_with(&pattern, options).map(|g| g.filter_map(|p| p.ok()).filter(|p| p.is_file()).collect()).unwrap_or_default()
}

/// `path`'s JSON with its paths in `from` moved to `to`, when it has any.
fn repathed(path: &Path, from: &Path, to: &Path) -> crate::Result<Option<String>> {
    let Ok(text) = fs_err::read_to_string(path) else { return Ok(None) };
    let Ok(mut json) = serde_json::from_str::<serde_json::Value>(&text) else { return Ok(None) };
    let before = json.clone();
    super::rewrite_prefix(&mut json, from, to);
    if json == before {
        return Ok(None);
    }
    Ok(Some(serde_json::to_string_pretty(&json).map_err(|e| err(e.to_string()))?))
}

/// Each sweep's `variants.tsv` and `methods.md` that name `old`, with `new` in its place.
fn sweep_records(c: &Path, old: &str, new: &str) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let Ok(entries) = fs_err::read_dir(c.join("sweeps")) else { return out };
    for dir in entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let tsv = dir.join(super::INDEX);
        if let Ok(text) = fs_err::read_to_string(&tsv) {
            let duplicate = format!("duplicate of {old}");
            let lines: Vec<String> = text.lines().map(|line| {
                let mut cols: Vec<String> = line.split('\t').map(str::to_string).collect();
                if cols[0] == old {
                    cols[0] = new.to_string();
                }
                if cols.get(3).is_some_and(|s| *s == duplicate) {
                    cols[3] = format!("duplicate of {new}");
                }
                cols.join("\t")
            }).collect();
            let changed = lines.join("\n") + if text.ends_with('\n') { "\n" } else { "" };
            if changed != text {
                out.push((tsv, changed));
            }
        }
        let methods = dir.join("methods.md");
        if let Ok(text) = fs_err::read_to_string(&methods) {
            let changed = text.replace(&format!("`{old}`"), &format!("`{new}`"));
            if changed != text {
                out.push((methods, changed));
            }
        }
    }
    out
}

/// The comparisons under the container whose summary names `slug`.
fn stale_comparisons(c: &Path, slug: &str) -> Vec<PathBuf> {
    let mut dirs = vec![c.join("compare")];
    if let Ok(entries) = fs_err::read_dir(c.join("sweeps")) {
        dirs.extend(entries.flatten().map(|e| e.path()));
    }
    dirs.into_iter().filter(|d| {
        fs_err::read_to_string(d.join("desc-variants_summary.tsv"))
            .is_ok_and(|t| t.lines().skip(1).any(|l| l.split('\t').next() == Some(slug)))
    }).map(|d| d.strip_prefix(c).unwrap_or(&d).to_path_buf()).collect()
}
