//! Changing `qsmxt web`'s root from the page (`--browse <base>`): any folder under the base
//! (symlinks resolved first; never outside), refused while work (a run, a conversion, a check)
//! goes on in the current root. The page's own TUIs, shells and Mask preview end with the change:
//! every page reloads on it and starts what it needs in the new root. The picker warns before a
//! root that holds the home folder or network drives. The last root and a few recent ones are
//! kept in `~/.qsmxt/web.toml`.

use qsmxt_protocol::{ApiError, ErrorKind};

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
    // Tests never touch the home folder's list.
    if cfg!(test) {
        return;
    }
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

/// Where the page may move its root: `--browse <base>`, `home` (the home folder), `none`; by
/// default the root itself (folders under it) with the open policy, nowhere with the others.
pub(super) fn base(args: &WebArgs, policy: &Policy, root: &Path) -> Result<Option<PathBuf>, String> {
    let open = policy.name == "open";
    let given = match args.browse.as_deref() {
        Some("none") => return Ok(None),
        Some("home") => match std::env::var_os("HOME") {
            Some(h) => PathBuf::from(h),
            None => return Err("--browse home: HOME is not set".into()),
        },
        Some(b) => PathBuf::from(b),
        None if open => root.to_path_buf(),
        None => return Ok(None),
    };
    if !open && args.browse.is_some() {
        return Err(format!("--browse: the {} policy does not let the page change its folder", policy.name));
    }
    // A root outside the base can stay (given by --root), but the page moves only inside it.
    let base = std::fs::canonicalize(&given).map_err(|e| format!("--browse {}: {e}", given.display()))?;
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

/// The folders in `path` (inside the base): names, and which look like BIDS datasets; and a
/// warning when opening it would watch and scan the home folder or reach network drives.
pub(super) fn list_dirs(s: &Server, path: &str) -> Result<Value, String> {
    let dir = inside(s, path)?;
    let mut out: Vec<Value> = std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten()
        .filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| json!({ "name": e.file_name().to_string_lossy(), "bids": e.path().join("dataset_description.json").is_file() }))
        .collect();
    out.sort_by(|a, b| a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase()));
    let base = s.browse.as_ref().map(|b| b.display().to_string()).unwrap_or_default();
    let home = std::env::var_os("HOME").and_then(|h| std::fs::canonicalize(h).ok());
    let warn = warning(&dir, home.as_deref(), &network_mounts());
    Ok(json!({ "path": dir.display().to_string(), "base": base, "dirs": out, "warn": warn }))
}

/// Why `dir` is a poor root, if it is: it holds the home folder (`home`), or network or FUSE
/// drives (`mounts`, their mount points).
pub(super) fn warning(dir: &Path, home: Option<&Path>, mounts: &[PathBuf]) -> Option<String> {
    let under: Vec<String> = mounts.iter().filter(|m| m.starts_with(dir) && m.as_path() != dir)
        .map(|m| m.strip_prefix(dir).map_or_else(|_| m.display().to_string(), |r| r.display().to_string())).collect();
    let drives = match under.len() {
        0 => String::new(),
        1 => format!(" (network drive {})", under[0]),
        _ => format!(" (network drives {})", under.join(", ")),
    };
    if home.is_some_and(|h| h.starts_with(dir)) {
        let with = if under.is_empty() { String::new() } else { format!(", including network drives{drives}") };
        return Some(format!("This folder includes your whole home folder{with}; QSMxT will watch and scan everything under it. Choose a project folder instead?"));
    }
    (!under.is_empty()).then(|| format!(
        "This folder includes network drives{drives}; QSMxT skips them but will watch and scan everything else under it. Choose a project folder instead?"))
}

/// The mount points of network and FUSE filesystems (Linux: `/proc/self/mountinfo`; elsewhere
/// none are known).
fn network_mounts() -> Vec<PathBuf> {
    std::fs::read_to_string("/proc/self/mountinfo").map(|t| parse_mounts(&t)).unwrap_or_default()
}

/// The network and FUSE mount points in `mountinfo`'s text.
pub(super) fn parse_mounts(mountinfo: &str) -> Vec<PathBuf> {
    const NETWORK: [&str; 12] = ["nfs", "nfs4", "cifs", "smb3", "smbfs", "sshfs", "9p", "afs", "ceph", "glusterfs", "davfs", "virtiofs"];
    mountinfo.lines().filter_map(|line| {
        let (fields, rest) = line.split_once(" - ")?;
        let point = fields.split(' ').nth(4)?;
        let fstype = rest.split(' ').next()?;
        let network = fstype.starts_with("fuse") || NETWORK.contains(&fstype);
        // `fusectl` is the FUSE control filesystem, not a drive.
        (network && fstype != "fusectl").then(|| PathBuf::from(unescape(point)))
    }).collect()
}

/// A mountinfo path: spaces, tabs, newlines and backslashes are octal escapes there (`\040`).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What process `args` is, for a root change: `None` for the page's own interactive processes
/// (the TUI, a task's TUI, the Mask preview, a shell: they end with the change), else the work it
/// does, named for the person waiting on it (the change waits for it). `args` are `qsmxt`'s
/// (empty for a shell), `interactive` as the server started it.
pub(super) fn work(interactive: bool, args: &[String]) -> Option<String> {
    let first = args.first().map(String::as_str);
    let name = |p: &str| Path::new(p.trim_end_matches('/')).file_name().map_or_else(|| p.to_string(), |n| n.to_string_lossy().into_owned());
    match first {
        _ if interactive => None,
        None | Some("tui") => None,
        _ if args.iter().any(|a| a == "--tui") => None,
        Some("mask") if args.get(1).is_some_and(|a| a == "preview") => None,
        Some("run") => Some(match args.get(1).filter(|a| !a.starts_with('-')) {
            Some(d) => format!("a QSMxT run on {}", name(d)),
            None => "a QSMxT run".into(),
        }),
        Some(c @ ("dicom-convert" | "nifti-convert")) => Some(format!("a conversion (qsmxt {c})")),
        Some(c) => Some(format!("a check (qsmxt {c})")),
    }
}

/// The refusal while `going` (each a [`work`]'s name) goes on in the root.
pub(super) fn busy_text(going: &[String]) -> String {
    let (verb, it) = if going.len() == 1 { ("is", "it") } else { ("are", "them") };
    let list = going.join(", ");
    let mut chars = list.chars();
    let list = chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect());
    format!("{list} {verb} going in this folder: wait for {it} to finish, or stop {it} first")
}

/// Moves the root to `path`: refused while work goes on (saying what); the page's interactive
/// processes end; every page is told (and reloads).
pub(super) fn set_root(s: &Shared, path: &str) -> Result<Value, ApiError> {
    let dir = inside(s, path).map_err(ApiError::internal)?;
    // Checked and taken under one lock: nothing starts in between. The page's own TUIs, shells
    // and Mask preview are forgotten now (a page reloading on the change never finds one in the
    // old root) and stopped.
    let ended: Vec<Proc> = {
        let mut procs = s.procs.lock().unwrap_or_else(|e| e.into_inner());
        let mut going: Vec<String> = procs.values().filter_map(|p| p.work.clone()).collect();
        going.sort();
        going.dedup();
        if !going.is_empty() {
            return Err(ApiError::new(ErrorKind::Busy, busy_text(&going)));
        }
        procs.drain().map(|(_, p)| p).collect()
    };
    for mut p in ended {
        if let Some(k) = p.kill.as_mut() {
            let _ = k.kill();
        }
        if let Some(k) = &p.tokio_kill {
            let _ = k.send(());
        }
        if let Some(t) = p.link.take() {
            t.abort();
        }
    }
    *s.roots.write().unwrap_or_else(|e| e.into_inner()) = Roots::new(dir.clone());
    watch::rewatch(s, &dir);
    remember(&dir);
    s.policy.record("page", "root", &dir.display().to_string(), "");
    s.tell(json!({ "op": "root", "root": dir.display().to_string() }));
    Ok(json!({ "root": dir.display().to_string() }))
}
