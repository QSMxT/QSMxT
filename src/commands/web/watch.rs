//! `qsmxt web`'s file watcher: changes under the root, told to the pages as they happen. Each
//! folder is watched on its own ([`folders`]): never other filesystems mounted under the root (a
//! network drive, a FUSE mount) nor hidden folders (but the root's `.qsmxt`), and a folder that
//! appears is added.

use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;

use notify::{RecursiveMode, Watcher};

use super::*;

/// The watcher and the folders it watches.
pub(super) struct Watching {
    watcher: notify::RecommendedWatcher,
    dirs: HashSet<PathBuf>,
}

impl Watching {
    /// Watches `dir` and the folders under it ([`folders`] of `root`): the paths under the
    /// folders newly watched (to tell the pages; their changes so far were not seen).
    fn add(&mut self, root: &Path, dir: &Path) -> Vec<PathBuf> {
        // macOS's watcher (FSEvents) is recursive by nature and restarts with each path added: the
        // root alone, whole.
        if cfg!(target_os = "macos") {
            if self.dirs.insert(dir.to_path_buf()) {
                if let Err(e) = self.watcher.watch(dir, RecursiveMode::Recursive) {
                    log::warn!("Watching {}: {e}", dir.display());
                }
            }
            return vec![];
        }
        let mut seen = Vec::new();
        for d in folders(root, dir) {
            if self.dirs.contains(&d) {
                continue;
            }
            if let Err(e) = self.watcher.watch(&d, RecursiveMode::NonRecursive) {
                log::warn!("Watching {}: {e}", d.display());
                continue;
            }
            if d != dir {
                seen.push(d.clone());
            }
            seen.extend(std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| !p.is_dir()));
            self.dirs.insert(d);
        }
        seen
    }

    fn clear(&mut self) {
        for d in self.dirs.drain() {
            let _ = self.watcher.unwatch(&d);
        }
    }
}

/// Whether the walk under `root` (on device `dev`) goes into `path` (`m` its metadata, not
/// followed): a real folder on the root's filesystem, not hidden (but the root's `.qsmxt`).
pub(super) fn descends(root: &Path, dev: u64, path: &Path, m: &std::fs::Metadata) -> bool {
    if !m.is_dir() || m.file_type().is_symlink() || m.dev() != dev {
        return false;
    }
    let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
    !hidden || (path.parent() == Some(root) && path.file_name().is_some_and(|n| n == ".qsmxt"))
}

/// `dir` and the folders under it that the watch and the page's listing go into ([`descends`]).
pub(super) fn folders(root: &Path, dir: &Path) -> Vec<PathBuf> {
    let Ok(dev) = std::fs::metadata(root).map(|m| m.dev()) else { return vec![] };
    let mut out = vec![dir.to_path_buf()];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if std::fs::symlink_metadata(&p).is_ok_and(|m| descends(root, dev, &p, &m)) {
                out.push(p.clone());
                stack.push(p);
            }
        }
    }
    out
}

/// The watch moved to the root `new`.
pub(super) fn rewatch(s: &Server, new: &Path) {
    if let Some(w) = s.watcher.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        w.clear();
        w.add(new, new);
    }
}

/// Folders among `paths` (changed under `root`) that are not watched yet: watched, and the
/// paths found under them.
fn added(s: &Server, root: &Path, paths: &[PathBuf]) -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        return vec![];
    }
    let Ok(dev) = std::fs::metadata(root).map(|m| m.dev()) else { return vec![] };
    let mut guard = s.watcher.lock().unwrap_or_else(|e| e.into_inner());
    let Some(w) = guard.as_mut() else { return vec![] };
    let mut found = Vec::new();
    for p in paths {
        let Some(parent) = p.parent() else { continue };
        // A folder gone is no longer watched (one made again there is watched afresh).
        if std::fs::symlink_metadata(p).is_err() {
            if w.dirs.remove(p) {
                let _ = w.watcher.unwatch(p);
            }
            continue;
        }
        if w.dirs.contains(p) || !w.dirs.contains(parent) {
            continue;
        }
        if std::fs::symlink_metadata(p).is_ok_and(|m| descends(root, dev, p, &m)) {
            found.extend(w.add(root, p));
        }
    }
    found
}

/// Changes under the root, told to the pages (debounced: the paths changed in 50 ms).
pub(super) fn watch(s: Shared) {
    let (tx, mut rx) = mpsc::unbounded_channel::<PathBuf>();
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        // Reads are not changes (the server's own reads of a file's first bytes would loop).
        if let Ok(event) = res.as_ref() {
            if matches!(event.kind, notify::EventKind::Access(_)) {
                return;
            }
        }
        if let Ok(event) = res {
            for p in event.paths {
                let _ = tx.send(p);
            }
        }
    });
    let Ok(watcher) = watcher else {
        log::warn!("Changes to files under the root are not watched: the page sees them when it asks");
        return;
    };
    let root = s.roots().root;
    let mut watching = Watching { watcher, dirs: HashSet::new() };
    watching.add(&root, &root);
    *s.watcher.lock().unwrap_or_else(|e| e.into_inner()) = Some(watching);
    tokio::spawn(async move {
        loop {
            let Some(first) = rx.recv().await else { break };
            let mut paths = vec![first];
            tokio::time::sleep(Duration::from_millis(50)).await;
            while let Ok(p) = rx.try_recv() {
                paths.push(p);
            }
            // Folders that appeared are watched, and what is in them already told.
            let s2 = s.clone();
            let root = s.roots().root;
            let given = paths.clone();
            paths.extend(tokio::task::spawn_blocking(move || added(&s2, &root, &given)).await.unwrap_or_default());
            paths.sort();
            paths.dedup();
            let status_paths = paths.clone();
            let s2 = s.clone();
            let entries = tokio::task::spawn_blocking(move || changed(&s2, &paths)).await.unwrap_or_default();
            if !entries.is_empty() {
                s.tell(json!({ "op": "changed", "entries": entries }));
            }
            let s2 = s.clone();
            let _ = tokio::task::spawn_blocking(move || v1::status_changed(&s2, &status_paths)).await;
        }
    });
}

/// The entries the pages are told of for `paths` that changed: each as listed now, or gone.
fn changed(s: &Server, paths: &[PathBuf]) -> Vec<Value> {
    let root = s.roots().root;
    let heads = s.wants_nifti_heads();
    paths.iter()
        .filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".upload")))
        .filter_map(|p| {
            let page = s.page_path(&p.display().to_string());
            if !(page.starts_with("/data") || page.starts_with("/tmp")) {
                return None;
            }
            if !s.policy.visible(&page) || s.policy.is_log(p) {
                return None;
            }
            if std::fs::symlink_metadata(p).is_err() {
                return Some(json!({ "path": page, "gone": true }));
            }
            // A link out of the root is not shown (nor its contents inlined).
            paths::shown(&root, p).map(|(m, _)| {
                let mut e = entry(s, p, &m);
                // When a page asked for NIfTI headers in its changes.
                if heads && m.is_file() {
                    if let Some(h) = files::nifti_head(p) {
                        e["nifti_head"] = h.into();
                    }
                }
                e
            })
        }).collect()
}
