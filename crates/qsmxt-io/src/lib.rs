//! QSMxT's file side, for the `qsmxt` binary: BIDS discovery and derivatives, DICOM and NIfTI
//! conversion and export, the run's file store, provenance and figures, multi-orientation runs,
//! example datasets and the local and SLURM executors.
//!
//! What runs and how is decided in `qsmxt-engine`, which has no file I/O; this crate reads and
//! writes the files. It has no terminal UI and no command-line parsing; with the `clap` feature,
//! its run options ([`run_options`]) are flags the binary flattens into its own.

pub mod bids;
#[cfg(target_os = "wasi")]
pub mod browser;
pub mod compare;
pub mod dataset;
pub mod dicom;
pub mod error;
pub mod events;
pub mod example;
pub mod executor;
pub mod home;
pub mod library;
pub mod nifti;
pub mod offers;
pub mod news;
pub mod page;
pub mod pipeline;
pub mod release;
pub mod results;
pub mod run_options;
pub mod settings;
pub mod sources;
pub mod status;
pub mod variants;
#[cfg(any(test, feature = "testutils"))]
pub mod testutils;
pub mod version;

pub use error::Result;

/// This process's id, or 0 where there are no process ids (the WebAssembly build, whose
/// `std::process::id` panics): status files then go by their heartbeat ([`status::alive`]).
#[allow(clippy::disallowed_methods)] // its one call is guarded: not on WASI
pub fn process_id() -> u32 {
    #[cfg(target_os = "wasi")]
    return 0;
    #[allow(unreachable_code)]
    std::process::id()
}

/// This process, for a file's name: its id, or where there are no process ids (the WebAssembly
/// build, whose `std::process::id` panics) the clock's nanoseconds when it first asks.
#[allow(clippy::disallowed_methods)] // its one call is guarded: not on WASI
pub fn process_tag() -> String {
    #[cfg(target_os = "wasi")]
    {
        // The same for the whole process, as an id is.
        static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        TAG.get_or_init(|| {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
            format!("w{nanos}")
        }).clone()
    }
    #[cfg(not(target_os = "wasi"))]
    {
        std::process::id().to_string()
    }
}

/// `std::env::temp_dir`, except on WASI, where std panics: `$TMPDIR`, else `/tmp`.
pub fn temp_dir() -> std::path::PathBuf {
    #[cfg(target_os = "wasi")]
    {
        std::env::var_os("TMPDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "/tmp".into())
    }
    #[cfg(not(target_os = "wasi"))]
    {
        std::env::temp_dir()
    }
}

/// Write `contents` to `path` through a temporary file of this process and call, so a reader (a
/// browser page watching the file, or another worker writing the same) never sees half a file.
pub fn write_atomic(path: &std::path::Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.tmp{}-{n}", process_tag()));
    fs_err::write(&tmp, contents)?;
    fs_err::rename(&tmp, path)
}

#[cfg(test)]
mod process_tag_tests {
    /// The tag names this process's files: the same every time it is asked for.
    #[test]
    #[allow(clippy::disallowed_methods)] // tests run natively
    fn the_process_tag_is_the_same_for_the_whole_process() {
        assert!(!super::process_tag().is_empty());
        assert_eq!(super::process_tag(), super::process_tag());
        assert_eq!(super::process_tag(), std::process::id().to_string());
    }
}
