//! What the DICOM folder scan found in each file, kept between scans, so a rescan of files that
//! have not changed only looks at their size and modification time.
//!
//! One cache file per scanned folder, in the user's cache directory (never in the DICOM folder,
//! which may be read-only or shared): `<cache>/qsmxt/dicom-scan/<hash of the folder>.json`. Each
//! file of the folder is recorded by its path within the folder, size and modification time (to
//! the nanosecond where the file system keeps it), with the header record the scan made of it,
//! or none for a file that is not DICOM. A file whose size or time differs is read again; a file
//! that is gone drops out the next time the cache is written. A cache that cannot be read, or was
//! written by another QSMxT version or [`SCHEMA`], is ignored and rebuilt.
//!
//! Turned off by `qsmxt dicom-convert --no-scan-cache` ([`disable`]) or by setting
//! `QSMXT_NO_SCAN_CACHE`; the browser build has no cache.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use qsmxt_engine::dicom::FileMeta;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// What a cache file holds. Bump it when what the scan extracts from a file changes
/// (`file_meta`, `FileMeta`'s fields, which files count as DICOM): older caches are then ignored.
pub const SCHEMA: u32 = 1;

/// A cache file not used for this long is deleted.
const MAX_AGE: Duration = Duration::from_secs(60 * 24 * 3600);
/// The cache folder is kept under this size, oldest files deleted first.
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
/// A file changed this recently is not recorded: a change within the file system's time
/// resolution would not change its time, so the next scan reads it again instead.
const SETTLE: Duration = Duration::from_secs(2);

static DISABLED: AtomicBool = AtomicBool::new(false);

/// Turns the cache off for this process (`--no-scan-cache`).
pub fn disable() {
    DISABLED.store(true, Ordering::Relaxed);
}

/// Where scans are cached: `None` when the cache is off or there is no cache directory.
pub fn cache_dir() -> Option<PathBuf> {
    // This crate's tests give their scans a cache folder of their own.
    if cfg!(target_os = "wasi") || cfg!(test) || DISABLED.load(Ordering::Relaxed) {
        return None;
    }
    if std::env::var_os("QSMXT_NO_SCAN_CACHE").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    crate::home::cache_dir().map(|d| d.join("dicom-scan"))
}

/// A file's size and modification time (seconds and nanoseconds since the Unix epoch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Stamp {
    size: u64,
    secs: u64,
    nanos: u32,
}

impl Stamp {
    /// `None` when the time is unavailable or before 1970: such a file is always read.
    pub(super) fn of(m: &std::fs::Metadata) -> Option<Stamp> {
        let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Stamp { size: m.len(), secs: t.as_secs(), nanos: t.subsec_nanos() })
    }

    fn settled(&self, now: Duration) -> bool {
        now.saturating_sub(Duration::new(self.secs, self.nanos)) >= SETTLE
    }
}

/// One file as the scan found it: its header record, or `None` for a file that is not DICOM.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry {
    stamp: Stamp,
    meta: Option<FileMeta>,
}

#[derive(Serialize, Deserialize)]
struct CacheFile {
    schema: u32,
    qsmxt: String,
    /// The folder, canonical, so two folders whose names hash alike never share entries.
    root: PathBuf,
    files: HashMap<String, Entry>,
}

/// One folder's cache, for one scan.
pub(super) struct FolderCache {
    file: PathBuf,
    dir: PathBuf,
    root: PathBuf,
    old: HashMap<String, Entry>,
    misses: AtomicUsize,
}

impl FolderCache {
    /// The cache of `dir` in `cache`, empty when there is none or it cannot be used.
    pub(super) fn open(cache: &Path, dir: &Path) -> Option<FolderCache> {
        let root = std::fs::canonicalize(dir).ok()?;
        let hash = Sha256::digest(root.to_string_lossy().as_bytes());
        let name: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
        let file = cache.join(format!("{name}.json"));
        let old = std::fs::read(&file).ok()
            .and_then(|bytes| serde_json::from_slice::<CacheFile>(&bytes).ok())
            .filter(|c| c.schema == SCHEMA && c.qsmxt == env!("CARGO_PKG_VERSION") && c.root == root)
            .map(|c| c.files)
            .unwrap_or_default();
        Some(FolderCache { file, dir: dir.to_path_buf(), root, old, misses: AtomicUsize::new(0) })
    }

    /// `path`'s key: its path within the folder (`None` for one that is not valid Unicode).
    fn key(&self, path: &Path) -> Option<String> {
        path.strip_prefix(&self.dir).ok()?.to_str().map(str::to_string)
    }

    /// What the last scan found in `path`, if it has not changed since (`Some(None)`: not DICOM).
    pub(super) fn get(&self, path: &Path, stamp: Option<Stamp>) -> Option<Option<FileMeta>> {
        let hit = stamp.and_then(|stamp| {
            let entry = self.old.get(&self.key(path)?)?;
            (entry.stamp == stamp).then(|| entry.meta.clone().map(|m| FileMeta { path: path.to_path_buf(), ..m }))
        });
        if hit.is_none() {
            self.misses.fetch_add(1, Ordering::Relaxed);
        }
        hit
    }

    /// Records what this scan found (each file's stamp and record, `None` for one that is not
    /// DICOM), dropping files that are gone, and keeps the cache folder within its limits.
    /// Writes nothing when nothing changed. Failures are ignored: the next scan reads the files.
    pub(super) fn save<'a>(self, found: impl Iterator<Item = (&'a Path, Option<Stamp>, Option<&'a FileMeta>)>) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let files: HashMap<String, Entry> = found
            .filter_map(|(path, stamp, meta)| {
                let stamp = stamp.filter(|s| s.settled(now))?;
                Some((self.key(path)?, Entry { stamp, meta: meta.cloned() }))
            })
            .collect();
        let Some(cache) = self.file.parent() else { return };
        if files.is_empty() && self.old.is_empty() {
            return;
        }
        if self.misses.load(Ordering::Relaxed) == 0 && files.len() == self.old.len() {
            // Unchanged: only mark it used, for pruning.
            let _ = std::fs::File::options().write(true).open(&self.file).and_then(|f| f.set_modified(SystemTime::now()));
            return;
        }
        let record = CacheFile { schema: SCHEMA, qsmxt: env!("CARGO_PKG_VERSION").to_string(), root: self.root, files };
        let Ok(bytes) = serde_json::to_vec(&record) else { return };
        if std::fs::create_dir_all(cache).is_err() {
            return;
        }
        // Written beside it and renamed over it, so a scan running at the same time reads the
        // old cache or the new one, never part of one.
        let tmp = self.file.with_extension(format!("{}-{}.tmp", crate::process_tag(), now.as_nanos()));
        if std::fs::write(&tmp, bytes).is_err() || std::fs::rename(&tmp, &self.file).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        prune(cache);
    }
}

/// Deletes cache files not used for [`MAX_AGE`] (and temporary files left by a scan that
/// stopped), then the oldest until the folder is under [`MAX_TOTAL_BYTES`].
pub(super) fn prune(cache: &Path) {
    let Ok(entries) = std::fs::read_dir(cache) else { return };
    let now = SystemTime::now();
    let mut kept: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        let used = m.modified().unwrap_or(now);
        let age = now.duration_since(used).unwrap_or_default();
        let tmp = path.extension().is_some_and(|x| x == "tmp");
        if age > MAX_AGE || (tmp && age > Duration::from_secs(3600)) {
            let _ = std::fs::remove_file(&path);
        } else if !tmp {
            kept.push((used, m.len(), path));
        }
    }
    let mut total: u64 = kept.iter().map(|k| k.1).sum();
    kept.sort();
    for (_, len, path) in kept {
        if total <= MAX_TOTAL_BYTES {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}
