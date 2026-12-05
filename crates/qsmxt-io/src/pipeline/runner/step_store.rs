//! The step store shared by a dataset's named variants ([`crate::variants`]):
//! `derivatives/qsmxt-variants/steps/<run>/<step>/<key16>/`, one folder per step and chained key
//! ([`qsmxt_engine::cache::chained_key`]), holding the step's outputs, `key.json` (the full key,
//! what each file is and the step's provenance record) and a `done` marker written last.
//!
//! A variant's run writes each step's outputs into the step's folder and keeps its published maps
//! as hard links to them in its own `anat/` (a copy where the file system cannot link); sidecars
//! are copied, so what a variant's dataset-level steps add to them stays its own. A second variant
//! reaching a step with the same chained key finds the folder done and reuses it. While a step is
//! computed its folder is locked (`<key16>.lock`), so a variant reaching it at the same time waits
//! for it. Nothing in the store is ever rewritten: the return to the acquired grid writes its own
//! files, in its own folder.
//!
//! A variant's state file records each step's folder beside its outputs (`store`), and its
//! `provenance.json` names both the files in the store and the maps published from them, so its
//! BIDS-Prov records and sidecars say which step made each published map, whether the variant
//! computed the step or reused it.
//!
//! `qsmxt variants gc` (and `rm`) remove the folders no variant's state file refers to.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use qsmxt_engine::store::Item;

/// The store's folder under a variants container.
pub const STEPS: &str = "steps";

/// The marker of a complete folder, written last.
const DONE: &str = "done";

/// A step folder's record of itself.
const KEY: &str = "key.json";

/// A step found done in the store: its folder, its files, what it decided, what it kept beside its
/// files and its provenance record, for the variant's state file and `provenance.json`.
#[derive(Debug)]
pub(crate) struct Reused {
    pub(crate) dir: PathBuf,
    pub(crate) files: Vec<PathBuf>,
    /// Each output and where it is.
    pub(crate) items: Vec<(Item, PathBuf)>,
    pub(crate) decisions: Vec<qsmxt_engine::record::Decision>,
    pub(crate) metadata: Option<serde_json::Value>,
    /// The `provenance.json` of the run that computed it, naming only the files in the store;
    /// `None` for a folder written before it was kept.
    pub(crate) provenance: Option<serde_json::Value>,
}

/// The step store of one run of one variant.
#[derive(Debug)]
pub(crate) struct StepStore {
    /// `steps/<run>/`.
    root: PathBuf,
    /// Where each item the run has written or reused is, by [`Item::key`].
    located: HashMap<String, PathBuf>,
    /// The folder of the step being computed, and its lock.
    pub(crate) current: Option<PathBuf>,
    lock: Option<std::fs::File>,
}

impl StepStore {
    /// The store for a run whose outputs go to `output_dir`, when that is a variant's folder in a
    /// variants container; `None` for `derivatives/qsmxt/` (plain runs keep their own files).
    pub(crate) fn for_output(output_dir: &Path, run: &str) -> Option<StepStore> {
        let container = output_dir.parent()?;
        (container.file_name()? == crate::variants::CONTAINER).then(|| StepStore {
            root: container.join(STEPS).join(run), located: HashMap::new(), current: None, lock: None,
        })
    }

    /// The folder of `step` under chained key `key`.
    fn dir(&self, step: &str, key: &str) -> PathBuf {
        self.root.join(step).join(qsmxt_engine::cache::key_hash(key))
    }

    /// Where `item` is, if the run has written or reused it.
    pub(crate) fn located(&self, item: &Item) -> Option<&PathBuf> {
        self.located.get(&item.key())
    }

    /// Where the step being computed writes `item`, named `name`; recorded as where it is.
    pub(crate) fn write_path(&mut self, item: &Item, name: &std::ffi::OsStr) -> Option<PathBuf> {
        let path = self.current.as_ref()?.join(name);
        self.located.insert(item.key(), path.clone());
        Some(path)
    }

    /// `item` is at `path`, made by another results set's step ([`crate::sources`]).
    pub(crate) fn locate(&mut self, item: &Item, path: PathBuf) {
        self.located.insert(item.key(), path);
    }

    /// Forget where `item` is (its step no longer applies).
    pub(crate) fn forget(&mut self, item: &Item) {
        self.located.remove(&item.key());
    }

    /// Whether `step` is in the store under `key`: its folder is done and its `key.json` holds this
    /// very key (the folder's name is only a hash of it). When it is, what it wrote is located
    /// and returned. When it is
    /// not, the folder is taken for computing it: locked (waiting for a variant computing it
    /// now, which may finish it), emptied of anything a crashed run left, and made current.
    pub(crate) fn cached(&mut self, step: &str, key: &str) -> Option<Reused> {
        self.release();
        let dir = self.dir(step, key);
        if let Some(found) = self.reuse(&dir, key) {
            return Some(found);
        }
        let _ = fs_err::create_dir_all(dir.parent().unwrap_or(&dir));
        let lock = std::fs::File::create(dir.with_extension("lock")).ok();
        // Where locking is not supported, the race is the scheduler's to avoid (one job per run).
        if let Some(l) = &lock {
            let _ = l.lock();
        }
        if let Some(found) = self.reuse(&dir, key) {
            return Some(found);
        }
        if dir.exists() {
            let _ = fs_err::remove_dir_all(&dir);
        }
        let _ = fs_err::create_dir_all(&dir);
        self.current = Some(dir);
        self.lock = lock;
        None
    }

    /// The folder's outputs, located, when it is done under `key`.
    fn reuse(&mut self, dir: &Path, key: &str) -> Option<Reused> {
        if !dir.join(DONE).is_file() {
            return None;
        }
        let record: serde_json::Value = serde_json::from_str(&fs_err::read_to_string(dir.join(KEY)).ok()?).ok()?;
        if record["key"].as_str() != Some(key) {
            return None;
        }
        let (mut files, mut items) = (Vec::new(), Vec::new());
        for entry in record["outputs"].as_array()? {
            let (key, name) = (entry.get(0)?.as_str()?, entry.get(1)?.as_str()?);
            let path = dir.join(name);
            if !path.exists() {
                return None;
            }
            items.push((Item::from_key(key)?, path.clone()));
            files.push(path);
        }
        for (item, path) in &items {
            self.located.insert(item.key(), path.clone());
        }
        let decisions = serde_json::from_value(record["decisions"].clone()).unwrap_or_default();
        let metadata = Some(record["metadata"].clone()).filter(|m| !m.is_null());
        let provenance = Some(record["provenance"].clone()).filter(|p| p.is_object());
        Some(Reused { dir: dir.to_path_buf(), files, items, decisions, metadata, provenance })
    }

    /// The step being computed is complete under `key`, having written `outputs`: its `key.json`
    /// and its `done` marker, then the lock goes. `provenance` is the step's `provenance.json`;
    /// the store keeps it naming only the files in the folder, for the variants that reuse it.
    /// Returns the folder, which the variant's state file records.
    pub(crate) fn complete(
        &mut self, step: &str, key: &str, outputs: &[(Item, PathBuf)], decisions: &[qsmxt_engine::record::Decision],
        metadata: Option<&serde_json::Value>, provenance: Option<serde_json::Value>,
    ) -> crate::Result<Option<PathBuf>> {
        let Some(dir) = self.current.take() else { return Ok(None) };
        let in_dir = |p: &Path| p.parent() == Some(dir.as_path());
        let files: Vec<serde_json::Value> = outputs.iter()
            .filter(|(_, p)| in_dir(p))
            .filter_map(|(i, p)| Some(serde_json::json!([i.key(), p.file_name()?.to_string_lossy()])))
            .collect();
        let provenance = provenance.map(|mut prov| {
            if let Some(outs) = prov["outputs"].as_array_mut() {
                outs.retain(|o| o.as_str().is_some_and(|o| in_dir(Path::new(o))));
            }
            prov
        });
        let record = serde_json::json!({
            "step": step, "key": key, "outputs": files, "decisions": decisions, "metadata": metadata,
            "provenance": provenance,
        });
        fs_err::write(dir.join(KEY), serde_json::to_string_pretty(&record).unwrap_or_default())?;
        fs_err::write(dir.join(DONE), "")?;
        self.release();
        Ok(Some(dir))
    }

    /// Let go of the folder being computed (the step finished, or the run ended).
    pub(crate) fn release(&mut self) {
        if let Some(l) = self.lock.take() {
            let _ = l.unlock();
        }
        self.current = None;
    }
}

/// `published` as a hard link to `stored` (replacing what is there), or a copy where the file
/// system cannot link; its JSON sidecar copied.
pub(crate) fn publish(stored: &Path, published: &Path) -> crate::Result<()> {
    if stored == published || !stored.exists() {
        return Ok(());
    }
    if let Some(parent) = published.parent() {
        fs_err::create_dir_all(parent)?;
    }
    if published.exists() {
        fs_err::remove_file(published)?;
    }
    if std::fs::hard_link(stored, published).is_err() {
        log::info!("{}: copied from the step store (the file system cannot link it)", published.display());
        fs_err::copy(stored, published)?;
    }
    if let (Some(from), Some(to)) = (crate::bids::entities::sidecar_path(stored), crate::bids::entities::sidecar_path(published)) {
        if from.is_file() {
            fs_err::copy(from, to)?;
        }
    }
    Ok(())
}

/// The step-store folders under `container` that no state file in `referenced` names, which
/// [`crate::variants::gc`] removes.
pub(crate) fn unreferenced(container: &Path, referenced: &std::collections::HashSet<PathBuf>) -> Vec<PathBuf> {
    let pattern = format!("{}/{STEPS}/*/*/*", glob::Pattern::escape(&container.display().to_string()));
    glob::glob(&pattern).map(|g| g.filter_map(|p| p.ok()).filter(|p| p.is_dir() && !referenced.contains(p)).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &Path) -> StepStore {
        StepStore::for_output(&dir.join("qsmxt-variants/a"), "sub-1").expect("a variant's folder")
    }

    /// A step is reused only when its folder is done under the very same key; a folder whose
    /// `key.json` holds another key (a hash collision, or a corrupt file) is not, and is redone.
    #[test]
    fn a_step_is_reused_only_under_the_same_full_key() {
        let dir = tempfile::tempdir().unwrap();
        assert!(StepStore::for_output(&dir.path().join("derivatives/qsmxt"), "sub-1").is_none(), "plain runs have none");
        let mut s = store(dir.path());
        assert!(s.cached("invert", "k1").is_none());
        let out = s.write_path(&Item::Chi, "chi.nii".as_ref()).unwrap();
        fs_err::write(&out, "x").unwrap();
        let prov = serde_json::json!({ "step": "invert", "outputs": [out.display().to_string(), "/v/anat/chi.nii"] });
        let folder = s.complete("invert", "k1", &[(Item::Chi, out.clone())], &[], None, Some(prov)).unwrap();
        assert_eq!(folder.as_deref(), out.parent());

        let mut other = store(dir.path());
        let found = other.cached("invert", "k1").expect("reused");
        assert_eq!(found.files, vec![out.clone()], "the step's data only, not the store's own files");
        assert_eq!(found.provenance.unwrap()["outputs"], serde_json::json!([out.display().to_string()]),
                   "the provenance kept names the store's files, not one variant's published maps");
        assert_eq!(other.located(&Item::Chi), Some(&out));
        assert!(other.cached("invert", "k2").is_none(), "another key is another folder");
        other.release();

        let key_json = out.with_file_name(KEY);
        fs_err::write(&key_json, r#"{"key": "something else", "outputs": []}"#).unwrap();
        let mut third = store(dir.path());
        assert!(third.cached("invert", "k1").is_none(), "a key.json with another key is not reused");
        assert!(!out.exists(), "and the folder is emptied to be computed again");
    }

    #[test]
    fn publishing_links_the_file_and_copies_its_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let stored = dir.path().join("store/chi.nii");
        fs_err::create_dir_all(stored.parent().unwrap()).unwrap();
        fs_err::write(&stored, "x").unwrap();
        fs_err::write(stored.with_extension("json"), "{}").unwrap();
        let published = dir.path().join("anat/chi.nii");
        publish(&stored, &published).unwrap();
        assert_eq!(fs_err::read_to_string(&published).unwrap(), "x");
        fs_err::write(published.with_extension("json"), "{\"own\": 1}").unwrap();
        assert_eq!(fs_err::read_to_string(stored.with_extension("json")).unwrap(), "{}", "the sidecar is the variant's own");
    }
}
