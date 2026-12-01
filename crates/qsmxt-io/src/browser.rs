//! The browser build (`target_os = "wasi"`, run by the QSMxT web page's WASI host): what a native
//! build does with other programs and the network, the page does for it through host imports
//! (`qsmxt-browser-host`).
//!
//! - [`download`] / [`get`]: an HTTP GET through the browser's `fetch`, written straight into the
//!   page's file system. Subject to CORS: hosts that do not allow cross-origin reads (OSF) fail.
//! - [`dcm2niix`]: dcm2niix compiled to WebAssembly (`@niivue/dcm2niix`), run by the page on the
//!   same files.
//! - [`open`]: hand a file to the page to show in a tab (the pipeline SVG).
//!
//! Paths are as this process sees them; the page resolves relative ones against its working
//! directory, as the WASI file system does.

use std::path::Path;

use qsmxt_browser_host as host;

/// GET `url` into `dest`, or say why not.
pub fn download(url: &str, dest: &Path) -> Result<(), String> {
    match host::get_to_file(url, &dest.to_string_lossy()) {
        Ok(status) if (200..300).contains(&status) => Ok(()),
        Ok(status) => Err(format!("HTTP {status} fetching {url}")),
        Err(e) => Err(format!("fetching {url}: {e}")),
    }
}

/// GET `url` and return its body.
pub fn get(url: &str) -> Result<Vec<u8>, String> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = crate::temp_dir().join(format!("qsmxt-fetch-{n}"));
    download(url, &tmp)?;
    let bytes = std::fs::read(&tmp).map_err(|e| format!("{}: {e}", tmp.display()));
    let _ = std::fs::remove_file(&tmp);
    bytes
}

/// Run dcm2niix with `args`; its exit code and everything it printed.
pub fn dcm2niix(args: &[String], log: &Path) -> Result<(i32, String), String> {
    let json = serde_json::to_string(args).map_err(|e| e.to_string())?;
    let code = host::run_dcm2niix(&json, &log.to_string_lossy());
    let printed = std::fs::read_to_string(log).unwrap_or_default();
    let _ = std::fs::remove_file(log);
    if code < 0 {
        return Err(format!("dcm2niix could not start in the browser{}", if printed.is_empty() { String::new() } else { format!(": {}", printed.trim()) }));
    }
    Ok((code, printed))
}

/// Show `path` in a tab of the page.
pub fn open(path: &Path) {
    host::open(&path.to_string_lossy());
}

/// The error for a command the browser build does not have.
pub fn unavailable(what: &str, why: &str) -> crate::error::QsmxtError {
    crate::error::QsmxtError::Config(unavailable_message(what, why))
}

/// What [`unavailable`] says.
pub fn unavailable_message(what: &str, why: &str) -> String {
    format!(
        "{what} is not available in the browser build of QSMxT: {why}. Install QSMxT on your computer \
         for it (https://qsmxt.github.io/)."
    )
}
