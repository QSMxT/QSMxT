//! `qsmxt web`'s file watcher: changes under the root, told to the pages as they happen.

use super::*;

/// Changes under the root, told to the pages (debounced: the paths changed in 50 ms).
pub(super) fn watch(s: Shared) {
    use notify::{RecursiveMode, Watcher};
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
    let Ok(mut watcher) = watcher else {
        log::warn!("Changes to files under the root are not watched: the page sees them when it asks");
        return;
    };
    let root = s.roots().root;
    if let Err(e) = watcher.watch(&root, RecursiveMode::Recursive) {
        log::warn!("Watching {}: {e}", root.display());
    }
    *s.watcher.lock().unwrap_or_else(|e| e.into_inner()) = Some(watcher);
    tokio::spawn(async move {
        loop {
            let Some(first) = rx.recv().await else { break };
            let mut paths = vec![first];
            tokio::time::sleep(Duration::from_millis(50)).await;
            while let Ok(p) = rx.try_recv() {
                paths.push(p);
            }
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
                // A v1 page that asked for NIfTI headers gets them (legacy pages ignore it).
                if heads && m.is_file() {
                    if let Some(h) = files::nifti_head(p) {
                        e["nifti_head"] = h.into();
                    }
                }
                e
            })
        }).collect()
}
