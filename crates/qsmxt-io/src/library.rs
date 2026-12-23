//! The pipeline library: saved pipelines as files ([`qsmxt_engine::saved_pipeline`] decides their
//! names, format and contents).
//!
//! - The user's library: `~/.qsmxt/pipelines/<slug>.toml`, or `$QSMXT_PIPELINES_DIR`.
//! - A dataset's copies: `<bids>/code/qsmxt/pipelines/<slug>.toml`, which travel with the dataset.
//!
//! A name is looked up among the built-in pipelines, then the dataset's copies, then the library.
//! A dataset copy and a library entry with the same slug and different settings is an error that
//! names both files: it is never settled silently.

use std::path::{Path, PathBuf};

use qsmxt_engine::saved_pipeline::{self as saved, Header};
use qsmxt_engine::PipelineConfig;

use crate::error::QsmxtError;
use crate::settings::RunSettings;

/// The environment variable that moves the library (the browser page keeps it in its storage).
pub const DIR_VAR: &str = "QSMXT_PIPELINES_DIR";

/// The environment variable that moves the saved sweeps.
pub const SWEEPS_DIR_VAR: &str = "QSMXT_SWEEPS_DIR";

/// Where a saved pipeline was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The user's library.
    Library,
    /// The dataset's `code/qsmxt/pipelines/`.
    Dataset,
    /// A file named directly.
    File,
}

/// A saved pipeline as read from its file.
#[derive(Debug, Clone)]
pub struct Saved {
    pub slug: String,
    pub header: Header,
    pub config: PipelineConfig,
    pub path: PathBuf,
    pub place: Place,
}

impl Saved {
    /// Its name: the header's, else the slug.
    pub fn name(&self) -> &str {
        if self.header.name.is_empty() { &self.slug } else { &self.header.name }
    }
}

/// A pipeline a name or file stands for.
#[derive(Debug, Clone)]
pub enum Found {
    /// A built-in pipeline's id ([`qsmxt_engine::pipelines::ids`]).
    BuiltIn(&'static str),
    Saved(Box<Saved>),
}

fn err(msg: String) -> QsmxtError {
    QsmxtError::Config(msg)
}

/// The user's saved sweeps (`qsmxt run --sweep-file`), as the TUI's Variants tab saves them:
/// `$QSMXT_SWEEPS_DIR`, else `~/.qsmxt/sweeps`.
pub fn sweeps_dir() -> crate::Result<PathBuf> {
    if let Some(d) = std::env::var_os(SWEEPS_DIR_VAR).filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(d));
    }
    crate::home::qsmxt_dir().map(|d| d.join("sweeps"))
        .ok_or_else(|| err(format!("No home directory to keep saved sweeps in: set {SWEEPS_DIR_VAR}")))
}

thread_local! {
    /// The library this thread answers from, while [`with_library_dir`] sets one.
    static SCOPED_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` with [`library_dir`] answering `dir` on this thread (`None`: as before, from the
/// environment). A server answering for a root (`qsmxt web`) uses the root's library this way,
/// the one it gives its processes, without changing its own environment.
pub fn with_library_dir<T>(dir: Option<&Path>, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<PathBuf>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCOPED_DIR.with(|d| *d.borrow_mut() = self.0.take());
        }
    }
    let Some(dir) = dir else { return f() };
    let _restore = Restore(SCOPED_DIR.with(|d| d.borrow_mut().replace(dir.to_path_buf())));
    f()
}

/// The user's library folder: the one [`with_library_dir`] set on this thread, else
/// `$QSMXT_PIPELINES_DIR`, else `~/.qsmxt/pipelines`.
pub fn library_dir() -> crate::Result<PathBuf> {
    if let Some(d) = SCOPED_DIR.with(|d| d.borrow().clone()) {
        return Ok(d);
    }
    if let Some(d) = std::env::var_os(DIR_VAR).filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(d));
    }
    crate::home::qsmxt_dir().map(|d| d.join("pipelines"))
        .ok_or_else(|| err(format!("No home directory to keep saved pipelines in: set {DIR_VAR}")))
}

/// A dataset's pipelines folder: `<bids>/code/qsmxt/pipelines`.
pub fn dataset_dir(bids: &Path) -> PathBuf {
    bids.join("code").join("qsmxt").join("pipelines")
}

/// The saved pipeline in `path`.
pub fn read(path: &Path, place: Place) -> crate::Result<Saved> {
    let text = fs_err::read_to_string(path)?;
    let (header, config, notes) = saved::parse(&text).map_err(|e| err(format!("{}: {e}", path.display())))?;
    for w in notes.warnings {
        log::warn!("{}: {w}", path.display());
    }
    let header = header.unwrap_or_default();
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let slug = match place {
        Place::File if !header.name.is_empty() => saved::slug(&header.name).map_err(err)?,
        _ => saved::slug(&stem).map_err(err)?,
    };
    Ok(Saved { slug, header, config, path: path.to_path_buf(), place })
}

/// Every saved pipeline in `dir`, by slug. A file that cannot be read is skipped with a warning.
pub fn list(dir: &Path, place: Place) -> Vec<Saved> {
    let Ok(entries) = fs_err::read_dir(dir) else { return vec![] };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    paths.sort();
    paths.iter().filter_map(|p| read(p, place).map_err(|e| log::warn!("Skipped {}: {e}", p.display())).ok()).collect()
}

/// Whether `arg` names a file rather than a pipeline.
fn is_file_arg(arg: &str) -> bool {
    arg.ends_with(".toml") || arg.contains('/') || arg.contains(std::path::MAIN_SEPARATOR)
}

/// The pipeline `arg` names: a built-in id or name, a saved pipeline's name or slug (the dataset's
/// copy, then the library), or a file.
pub fn find(arg: &str, bids: Option<&Path>) -> crate::Result<Found> {
    if is_file_arg(arg) {
        let path = crate::home::expand_tilde(arg);
        if !path.is_file() {
            return Err(err(format!("Pipeline file {} does not exist", path.display())));
        }
        return Ok(Found::Saved(Box::new(read(&path, Place::File)?)));
    }
    // A built-in by its id or its display name: the name's slug is not always the id
    // ("STI Suite · STAR-QSM" is `sti-suite-star`).
    if let Some(id) = qsmxt_engine::pipelines::id_of(arg) {
        return Ok(Found::BuiltIn(id));
    }
    if let Some(block) = qsmxt_engine::compose::Block::from_id(arg) {
        return Ok(Found::BuiltIn(block.id()));
    }
    let slug = saved::slug(arg).map_err(err)?;
    if let Some(id) = qsmxt_engine::pipelines::ids().into_iter().find(|id| *id == slug) {
        return Ok(Found::BuiltIn(id));
    }
    let in_dataset = bids.map(|b| dataset_dir(b).join(format!("{slug}.toml"))).filter(|p| p.is_file());
    let in_library = library_dir().ok().map(|d| d.join(format!("{slug}.toml"))).filter(|p| p.is_file());
    match (in_dataset, in_library) {
        (Some(d), Some(l)) => {
            let (d, l) = (read(&d, Place::Dataset)?, read(&l, Place::Library)?);
            if qsmxt_engine::cache::config_hash(&d.config) != qsmxt_engine::cache::config_hash(&l.config) {
                return Err(err(format!(
                    "Pipeline '{arg}' is saved twice with different settings: {} (this dataset) and {} (your \
                     library). Rename one (`qsmxt pipelines rename`), or copy the one you want over the other",
                    d.path.display(), l.path.display())));
            }
            Ok(Found::Saved(Box::new(d)))
        }
        (Some(d), None) => Ok(Found::Saved(Box::new(read(&d, Place::Dataset)?))),
        (None, Some(l)) => Ok(Found::Saved(Box::new(read(&l, Place::Library)?))),
        (None, None) => {
            let mut names: Vec<String> = qsmxt_engine::pipelines::ids().iter().map(|s| s.to_string()).collect();
            if let Some(b) = bids {
                names.extend(list(&dataset_dir(b), Place::Dataset).into_iter().map(|s| s.slug));
            }
            if let Ok(d) = library_dir() {
                names.extend(list(&d, Place::Library).into_iter().map(|s| s.slug));
            }
            Err(err(format!("No pipeline named '{arg}'. Choose one of: {} (`qsmxt pipelines list`), or give a \
                             pipeline file", names.join(", "))))
        }
    }
}

/// The settings pipeline `found` stands for: a built-in pipeline chosen on QSMxT's defaults, or a
/// saved pipeline's settings.
pub fn config_of(found: &Found) -> crate::Result<PipelineConfig> {
    match found {
        Found::BuiltIn(id) => qsmxt_engine::pipelines::target(&PipelineConfig::default(), id, &Default::default()).map_err(err),
        Found::Saved(s) => Ok(s.config.clone()),
    }
}

/// Where a run's settings start: a `--pipeline` naming a saved pipeline (or a file) gives the whole
/// configuration in place of `--config`; a built-in pipeline is left among the flags, which choose
/// it on top of `--config` as before. Returns the configuration, the flags still to apply and the
/// saved pipeline used.
pub fn run_base(
    config_file: Option<&Path>, bids: Option<&Path>, settings: &RunSettings,
) -> crate::Result<(PipelineConfig, RunSettings, Option<Saved>)> {
    let named = settings.given.iter().find(|g| g.flag.long == "pipeline").and_then(|g| g.values.first());
    let found = named.map(|n| find(n, bids)).transpose()?;
    let rest = |keep_pipeline: bool| RunSettings {
        given: settings.given.iter().filter(|g| keep_pipeline || g.flag.long != "pipeline").cloned().collect(),
        values: settings.values.clone(),
        reference_pipeline: settings.reference_pipeline.clone(),
    };
    let from_file = |path: Option<&Path>| path.map(crate::pipeline::config::load_config).transpose()
        .map(Option::unwrap_or_default);
    match found {
        Some(Found::Saved(s)) => {
            if let Some(f) = config_file {
                return Err(err(format!(
                    "--pipeline {} and --config {} both give the whole configuration: give one of them",
                    named.map_or("", String::as_str), f.display())));
            }
            log::info!("Pipeline: {} ({})", s.name(), s.path.display());
            Ok((s.config.clone(), rest(false), Some(*s)))
        }
        Some(Found::BuiltIn(id)) => {
            let mut settings = rest(true);
            // A built-in named by its display name or in another case is chosen by its id.
            for g in settings.given.iter_mut().filter(|g| g.flag.long == "pipeline") {
                g.values = vec![id.to_string()];
            }
            Ok((from_file(config_file)?, settings, None))
        }
        None => Ok((from_file(config_file)?, rest(true), None)),
    }
}

/// Now, as a saved pipeline's dates are written.
fn now() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// The library file a name is saved in, refusing a built-in pipeline's.
fn library_path(name: &str) -> crate::Result<(String, PathBuf)> {
    path_in(&library_dir()?, name)
}

/// The file a name is saved as in `dir`, refusing a built-in pipeline's.
fn path_in(dir: &Path, name: &str) -> crate::Result<(String, PathBuf)> {
    let slug = saved::slug(name).map_err(err)?;
    if saved::is_reserved(&slug) {
        return Err(err(format!("'{name}' is a built-in pipeline's name: choose another")));
    }
    Ok((slug.clone(), dir.join(format!("{slug}.toml"))))
}

/// Write `config` as saved pipeline `header` to `path` (through a temporary file, so a reader
/// never sees half a file). An existing file is refused unless `replace`.
fn write(path: &Path, header: &Header, config: &PipelineConfig, replace: bool) -> crate::Result<()> {
    if path.exists() && !replace {
        return Err(err(format!("{} already exists: choose another name, or pass --replace to replace it", path.display())));
    }
    if let Some(dir) = path.parent() {
        fs_err::create_dir_all(dir)?;
    }
    let text = saved::render(header, config)?;
    let tmp = path.with_extension("toml.tmp");
    fs_err::write(&tmp, text)?;
    fs_err::rename(&tmp, path)?;
    Ok(())
}

/// Save `config` to the library as `name`. The dataset settings are left out
/// ([`saved::for_library`]); their labels are returned for the front end to say so. Replacing
/// keeps the first save's date.
pub fn save(name: &str, description: &str, config: &PipelineConfig, replace: bool) -> crate::Result<(Saved, Vec<&'static str>)> {
    save_in(&library_dir()?, name, description, config, replace)
}

/// [`save`] into the library folder `dir` (a front end that keeps its own).
pub fn save_in(dir: &Path, name: &str, description: &str, config: &PipelineConfig, replace: bool) -> crate::Result<(Saved, Vec<&'static str>)> {
    let (slug, path) = path_in(dir, name)?;
    let (config, dropped) = saved::for_library(config);
    let created = path.is_file().then(|| read(&path, Place::Library).ok()).flatten()
        .map(|s| s.header.created).filter(|c| !c.is_empty()).unwrap_or_else(now);
    let header = Header {
        name: name.trim().to_string(), description: description.to_string(), created, modified: now(),
        qsmxt_version: crate::version::describe_version().to_string(),
    };
    write(&path, &header, &config, replace)?;
    Ok((Saved { slug, header, config, path, place: Place::Library }, dropped))
}

/// The library's saved pipeline called `name`.
pub fn get(name: &str) -> crate::Result<Saved> {
    let slug = saved::slug(name).map_err(err)?;
    let path = library_dir()?.join(format!("{slug}.toml"));
    if !path.is_file() {
        return Err(err(format!("Your library has no pipeline named '{name}' (`qsmxt pipelines list`)")));
    }
    read(&path, Place::Library)
}

/// Write `config` to saved pipeline `s`'s own file (the library's or a dataset's), as changed now:
/// what a front end's auto-save does. Returns it as written.
pub fn update(s: &Saved, config: &PipelineConfig) -> crate::Result<Saved> {
    let (config, _) = saved::for_library(config);
    let header = Header { modified: now(), qsmxt_version: crate::version::describe_version().to_string(), ..s.header.clone() };
    write(&s.path, &header, &config, true)?;
    Ok(Saved { header, config, ..s.clone() })
}

/// Rename saved pipeline `s` where it is (the library or a dataset's folder).
pub fn rename_saved(s: &Saved, new: &str) -> crate::Result<Saved> {
    let slug = saved::slug(new).map_err(err)?;
    if saved::is_reserved(&slug) {
        return Err(err(format!("'{new}' is a built-in pipeline's name: choose another")));
    }
    let path = s.path.with_file_name(format!("{slug}.toml"));
    let header = Header { name: new.trim().to_string(), modified: now(), ..s.header.clone() };
    write(&path, &header, &s.config, path == s.path)?;
    if path != s.path {
        fs_err::remove_file(&s.path)?;
    }
    Ok(Saved { slug, header, path, ..s.clone() })
}

/// Remove saved pipeline `s`'s file. Results made with it keep their own copy of its settings.
pub fn delete(s: &Saved) -> crate::Result<()> {
    fs_err::remove_file(&s.path)?;
    Ok(())
}

/// Write saved pipeline `s` to `file`, with its header.
pub fn export_saved(s: &Saved, file: &Path) -> crate::Result<()> {
    write(file, &s.header, &s.config, true)
}

/// Rename a library pipeline. Its settings, and any results made with them, are unchanged.
pub fn rename(old: &str, new: &str) -> crate::Result<Saved> {
    let s = get(old)?;
    let (slug, path) = library_path(new)?;
    let header = Header { name: new.trim().to_string(), modified: now(), ..s.header };
    write(&path, &header, &s.config, slug == s.slug)?;
    if path != s.path {
        fs_err::remove_file(&s.path)?;
    }
    Ok(Saved { slug, header, config: s.config, path, place: Place::Library })
}

/// Copy a pipeline (built-in, the dataset's or the library's) into the library as `new`.
pub fn copy(src: &str, new: &str, bids: Option<&Path>) -> crate::Result<Saved> {
    let found = find(src, bids)?;
    let description = match &found { Found::Saved(s) => s.header.description.clone(), Found::BuiltIn(_) => String::new() };
    save(new, &description, &config_of(&found)?, false).map(|(s, _)| s)
}

/// Remove a library pipeline. Results made with it keep their own copy of its settings.
pub fn remove(name: &str) -> crate::Result<PathBuf> {
    let s = get(name)?;
    fs_err::remove_file(&s.path)?;
    Ok(s.path)
}

/// Write pipeline `name` (any that [`find`] finds) to `file`, with its header.
pub fn export(name: &str, file: &Path, bids: Option<&Path>) -> crate::Result<()> {
    let found = find(name, bids)?;
    let header = match &found {
        Found::Saved(s) => Header { name: s.name().to_string(), ..s.header.clone() },
        Found::BuiltIn(id) => Header {
            name: qsmxt_engine::pipelines::pipeline(id).map_or(id.to_string(), |p| p.name.to_string()),
            ..Default::default()
        },
    };
    write(file, &header, &config_of(&found)?, true)
}

/// Add the pipeline in `file` to the library: under `name` if given, else its own. A file without a
/// `[saved_pipeline]` table (a `pipeline_config.toml`) needs a name.
pub fn import(file: &Path, name: Option<&str>, replace: bool) -> crate::Result<(Saved, Vec<&'static str>)> {
    import_in(&library_dir()?, file, name, replace)
}

/// [`import`] into the library folder `dir`.
pub fn import_in(dir: &Path, file: &Path, name: Option<&str>, replace: bool) -> crate::Result<(Saved, Vec<&'static str>)> {
    let s = read(file, Place::File)?;
    let name = match name {
        Some(n) => n.to_string(),
        None if !s.header.name.is_empty() => s.header.name.clone(),
        None => return Err(err(format!("{} has no [saved_pipeline] name: give one with --name", file.display()))),
    };
    save_in(dir, &name, &s.header.description, &s.config, replace)
}

/// Copy library pipeline `name` into the dataset's `code/qsmxt/pipelines/`.
pub fn save_to_dataset(name: &str, bids: &Path, replace: bool) -> crate::Result<PathBuf> {
    let s = get(name)?;
    let path = dataset_dir(bids).join(format!("{}.toml", s.slug));
    write(&path, &s.header, &s.config, replace)?;
    Ok(path)
}

#[cfg(test)]
mod tests;
