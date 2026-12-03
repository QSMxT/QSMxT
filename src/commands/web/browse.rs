//! Changing `qsmxt web`'s root from the page (`--browse <base>`): any folder under the base
//! (symlinks resolved first; never outside), refused while something runs in the current root.
//! The last root and a few recent ones are kept in `~/.qsmxt/web.toml`.

use super::*;
use crate::cli::WebArgs;

const RECENT: usize = 8;

fn state_file() -> Option<PathBuf> {
    qsmxt_io::home::qsmxt_dir().map(|d| d.join("web.toml"))
}

/// `~/.qsmxt/web.toml`'s roots: the last first.
fn roots_kept() -> Vec<String> {
    let Some(text) = state_file().and_then(|f| std::fs::read_to_string(f).ok()) else { return vec![] };
    let value: toml::Value = toml::from_str(&text).unwrap_or(toml::Value::Table(Default::default()));
    value.get("recent").and_then(|r| r.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// The root used last (when it is still there).
pub(super) fn last_root() -> Option<PathBuf> {
    roots_kept().into_iter().map(PathBuf::from).find(|p| p.is_dir())
}

/// The recent roots, the last first, for the page's picker.
pub(super) fn recent() -> Vec<String> {
    roots_kept().into_iter().filter(|p| Path::new(p).is_dir()).collect()
}

/// `root` as the last one used.
pub(super) fn remember(root: &Path) {
    let Some(file) = state_file() else { return };
    let mut list = roots_kept();
    let text = root.display().to_string();
    list.retain(|r| *r != text);
    list.insert(0, text);
    list.truncate(RECENT);
    let mut table = toml::map::Map::new();
    table.insert("recent".into(), toml::Value::Array(list.into_iter().map(toml::Value::String).collect()));
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(file, toml::to_string(&toml::Value::Table(table)).unwrap_or_default());
}

/// Where the page may move its root: `--browse <base>`, `none`; by default the home folder with
/// the open policy, nowhere with the others.
pub(super) fn base(args: &WebArgs, policy: &Policy, root: &Path) -> Result<Option<PathBuf>, String> {
    let open = policy.name == "open";
    let given = match args.browse.as_deref() {
        Some("none") => return Ok(None),
        Some(b) => PathBuf::from(b),
        None if open => match std::env::var_os("HOME") {
            Some(h) => PathBuf::from(h),
            None => return Ok(None),
        },
        None => return Ok(None),
    };
    if !open && args.browse.is_some() {
        return Err(format!("--browse: the {} policy does not let the page change its folder", policy.name));
    }
    let base = std::fs::canonicalize(&given).map_err(|e| format!("--browse {}: {e}", given.display()))?;
    // A root outside the base can stay (given by --root), but the page moves only inside it.
    let _ = root;
    Ok(Some(base))
}

fn inside(s: &Server, path: &str) -> Result<PathBuf, String> {
    let base = s.browse.as_ref().ok_or("changing the folder is off on this server")?;
    let real = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
    if !real.starts_with(base) || !real.is_dir() {
        return Err(format!("{path}: not a folder under {}", base.display()));
    }
    Ok(real)
}

/// The folders in `path` (inside the base): names, and which look like BIDS datasets.
pub(super) fn list_dirs(s: &Server, path: &str) -> Result<Value, String> {
    let dir = inside(s, path)?;
    let mut out: Vec<Value> = std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten()
        .filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| json!({ "name": e.file_name().to_string_lossy(), "bids": e.path().join("dataset_description.json").is_file() }))
        .collect();
    out.sort_by(|a, b| a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase()));
    let base = s.browse.as_ref().map(|b| b.display().to_string()).unwrap_or_default();
    Ok(json!({ "path": dir.display().to_string(), "base": base, "dirs": out }))
}

/// Moves the root to `path`: refused while something runs; every page is told (and reloads).
pub(super) fn set_root(s: &Shared, path: &str) -> Result<Value, String> {
    let dir = inside(s, path)?;
    let running = s.procs.lock().unwrap_or_else(|e| e.into_inner()).len();
    if running > 0 {
        return Err(format!("busy: {running} QSMxT process{} still running in this folder", if running == 1 { " is" } else { "es are" }));
    }
    let old = s.roots().root;
    *s.roots.write().unwrap_or_else(|e| e.into_inner()) = Roots::new(dir.clone());
    if let Some(w) = s.watcher.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        use notify::{RecursiveMode, Watcher};
        let _ = w.unwatch(&old);
        if let Err(e) = w.watch(&dir, RecursiveMode::Recursive) {
            log::warn!("Watching {}: {e}", dir.display());
        }
    }
    remember(&dir);
    s.policy.record("page", "root", &dir.display().to_string(), "");
    s.tell(json!({ "op": "root", "root": dir.display().to_string() }));
    Ok(json!({ "root": dir.display().to_string() }))
}
