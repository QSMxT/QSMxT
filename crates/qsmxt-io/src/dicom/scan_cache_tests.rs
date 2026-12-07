//! The scan cache's wiring: a rescan of unchanged files reads none of them and finds the same,
//! and changed, deleted and corrupt entries are handled.

use std::path::Path;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::synth::write_fixture;
use super::*;

/// Every file under `dir` dated `ago` in the past (files written just now are not recorded).
fn age(dir: &Path, ago: Duration) {
    let mut files = Vec::new();
    collect_files(dir, &mut files);
    for f in files {
        fs_err::File::options().write(true).open(&f).unwrap().set_modified(SystemTime::now() - ago).unwrap();
    }
}

/// A scan of `dir` with the cache in `cache`: what it found (as text) and how many files it read.
fn scan(dir: &Path, cache: &Path) -> (String, usize) {
    let (session, reads) = scan_with_cache(&[dir.to_path_buf()], Arc::new(AtomicUsize::new(0)), Some(cache)).unwrap();
    (format!("{session:?}"), reads)
}

/// A folder of DICOM files and a text file, dated a minute ago, with its file count.
fn folder() -> (tempfile::TempDir, usize) {
    let dir = tempfile::tempdir().unwrap();
    write_fixture("swi_qsm_and_magnitude", dir.path());
    fs_err::write(dir.path().join("notes.txt"), "hello").unwrap();
    age(dir.path(), Duration::from_secs(60));
    let mut files = Vec::new();
    collect_files(dir.path(), &mut files);
    (dir, files.len())
}

fn cache_files(cache: &Path) -> Vec<std::path::PathBuf> {
    fs_err::read_dir(cache).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

#[test]
fn a_rescan_of_an_unchanged_folder_reads_no_file_and_finds_the_same() {
    let (dir, n) = folder();
    let cache = tempfile::tempdir().unwrap();
    let (first, reads) = scan(dir.path(), cache.path());
    assert_eq!(reads, n);
    assert_eq!(cache_files(cache.path()).len(), 1);
    let (again, reads) = scan(dir.path(), cache.path());
    assert_eq!(reads, 0);
    assert_eq!(again, first);
    // The same as without a cache.
    let (session, _) = scan_with_cache(&[dir.path().to_path_buf()], Arc::new(AtomicUsize::new(0)), None).unwrap();
    assert_eq!(format!("{session:?}"), first);
}

#[test]
fn a_changed_file_is_read_again() {
    let (dir, _) = folder();
    let cache = tempfile::tempdir().unwrap();
    scan(dir.path(), cache.path());
    let mut files = Vec::new();
    collect_files(dir.path(), &mut files);
    files.sort();
    fs_err::File::options().write(true).open(&files[0]).unwrap().set_modified(SystemTime::now() - Duration::from_secs(30)).unwrap();
    assert_eq!(scan(dir.path(), cache.path()).1, 1);
    assert_eq!(scan(dir.path(), cache.path()).1, 0);
}

#[test]
fn a_file_changed_just_now_is_not_recorded() {
    let (dir, _) = folder();
    let cache = tempfile::tempdir().unwrap();
    scan(dir.path(), cache.path());
    fs_err::write(dir.path().join("notes.txt"), "changed").unwrap();
    assert_eq!(scan(dir.path(), cache.path()).1, 1);
    assert_eq!(scan(dir.path(), cache.path()).1, 1);
}

#[test]
fn a_deleted_file_drops_out() {
    let (dir, n) = folder();
    let cache = tempfile::tempdir().unwrap();
    let (first, _) = scan(dir.path(), cache.path());
    let mut files = Vec::new();
    collect_files(dir.path(), &mut files);
    let gone = files.iter().find(|f| f.extension().is_none_or(|x| x != "txt")).unwrap().clone();
    fs_err::remove_file(&gone).unwrap();
    let (after, reads) = scan(dir.path(), cache.path());
    assert_eq!(reads, 0);
    assert_ne!(after, first);
    assert!(!after.contains(&*gone.to_string_lossy()));
    let text = fs_err::read_to_string(&cache_files(cache.path())[0]).unwrap();
    let record: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(record["files"].as_object().unwrap().len(), n - 1);
}

#[test]
fn a_corrupt_cache_is_ignored_and_rebuilt() {
    let (dir, n) = folder();
    let cache = tempfile::tempdir().unwrap();
    let (first, _) = scan(dir.path(), cache.path());
    let file = cache_files(cache.path())[0].clone();
    fs_err::write(&file, b"{not json").unwrap();
    let (again, reads) = scan(dir.path(), cache.path());
    assert_eq!((again.as_str(), reads), (first.as_str(), n));
    assert_eq!(scan(dir.path(), cache.path()).1, 0);
}

#[test]
fn another_schema_is_ignored() {
    let (dir, n) = folder();
    let cache = tempfile::tempdir().unwrap();
    scan(dir.path(), cache.path());
    let file = cache_files(cache.path())[0].clone();
    let mut record: serde_json::Value = serde_json::from_str(&fs_err::read_to_string(&file).unwrap()).unwrap();
    record["schema"] = (scan_cache::SCHEMA + 1).into();
    fs_err::write(&file, record.to_string()).unwrap();
    assert_eq!(scan(dir.path(), cache.path()).1, n);
}

#[test]
fn pruning_deletes_unused_and_leftover_files() {
    let cache = tempfile::tempdir().unwrap();
    let old = cache.path().join("old.json");
    let tmp = cache.path().join("a.1-2.tmp");
    let fresh = cache.path().join("fresh.json");
    for f in [&old, &tmp, &fresh] {
        fs_err::write(f, "{}").unwrap();
    }
    fs_err::File::options().write(true).open(&old).unwrap().set_modified(SystemTime::now() - Duration::from_secs(90 * 24 * 3600)).unwrap();
    fs_err::File::options().write(true).open(&tmp).unwrap().set_modified(SystemTime::now() - Duration::from_secs(7200)).unwrap();
    scan_cache::prune(cache.path());
    assert_eq!(cache_files(cache.path()), vec![fresh]);
}
