//! The browser build (`target_os = "wasi"`, run by the QSMxT web page's WASI host): what a native
//! build does with other programs and the network, the page does for it through host imports
//! (`qsmxt-browser-host`).
//!
//! - [`download`] / [`get`]: an HTTP GET through the browser's `fetch`, written straight into the
//!   page's file system. Subject to CORS: hosts that do not allow cross-origin reads (OSF) fail.
//! - [`dcm2niix`]: dcm2niix compiled to WebAssembly (`@niivue/dcm2niix`), run by the page on the
//!   same files.
//! - [`open`]: hand a file to the page to show in a tab (the pipeline SVG).
//! - [`page_command`] / [`send_event`]: the running TUI's link to the page, which can change its
//!   settings (`qsmxt-tui`'s `browser` module has the protocol).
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
    // Other qsmxt processes on the page (the TUI, the mask preview) share the temporary folder and
    // count from 0 too: the time this process asked makes the name its own.
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let tmp = crate::temp_dir().join(format!("qsmxt-fetch-{nonce:x}-{n}"));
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

/// The next message the page queued for the running TUI, if any (it does not wait).
pub fn page_command() -> Option<Vec<u8>> {
    host::page_command()
}

/// Hand the page an event (a JSON object with `event`), as `qsmxt run`'s events are
/// ([`crate::events`]), whether or not a run is going.
pub fn send_event(json: &str) {
    host::event(json);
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

/// Progress bars on the page's terminal ([`crate::pipeline::runner::MULTI_PROGRESS`]).
///
/// indicatif draws through `console`, which on WASI cannot read the terminal's size and assumes
/// 80 columns, and it pads what it prints with spaces to that width, relying on the terminal to
/// wrap there. Here the width is the page's (asked on every draw), and the padding is left out:
/// the next text starts a new line itself, so line breaks do not depend on the width.
#[derive(Debug, Default)]
pub struct Terminal {
    state: std::sync::Mutex<TermState>,
}

#[derive(Debug, Default)]
struct TermState {
    pending: Vec<u8>,
    /// The filler was dropped: the cursor is still at the end of the last line printed.
    owes_newline: bool,
}

impl Terminal {
    fn state(&self) -> std::sync::MutexGuard<'_, TermState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A cursor movement or a clear: relative to the last line, where the cursor still is.
    fn control(&self, s: &str) -> std::io::Result<()> {
        if s.is_empty() {
            return Ok(());
        }
        let mut state = self.state();
        state.owes_newline = false;
        state.pending.extend_from_slice(s.as_bytes());
        Ok(())
    }

    fn text(&self, s: &str) -> std::io::Result<()> {
        let mut state = self.state();
        if !s.is_empty() && s.bytes().all(|b| b == b' ') {
            // The filler after the last line (see above).
            state.owes_newline = true;
            return Ok(());
        }
        if std::mem::take(&mut state.owes_newline) && !s.is_empty() {
            state.pending.extend_from_slice(b"\r\n");
        }
        state.pending.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

impl indicatif::TermLike for Terminal {
    fn width(&self) -> u16 {
        host::terminal_size().0.max(20)
    }
    fn height(&self) -> u16 {
        host::terminal_size().1.max(5)
    }
    fn move_cursor_up(&self, n: usize) -> std::io::Result<()> {
        self.control(&if n > 0 { format!("\x1b[{n}A") } else { String::new() })
    }
    fn move_cursor_down(&self, n: usize) -> std::io::Result<()> {
        self.control(&if n > 0 { format!("\x1b[{n}B") } else { String::new() })
    }
    fn move_cursor_right(&self, n: usize) -> std::io::Result<()> {
        self.control(&if n > 0 { format!("\x1b[{n}C") } else { String::new() })
    }
    fn move_cursor_left(&self, n: usize) -> std::io::Result<()> {
        self.control(&if n > 0 { format!("\x1b[{n}D") } else { String::new() })
    }
    fn write_line(&self, s: &str) -> std::io::Result<()> {
        self.text(s)?;
        self.control("\n")
    }
    fn write_str(&self, s: &str) -> std::io::Result<()> {
        if s == "\r" {
            return self.control(s);
        }
        self.text(s)
    }
    fn clear_line(&self) -> std::io::Result<()> {
        self.control("\r\x1b[2K")
    }
    fn flush(&self) -> std::io::Result<()> {
        use std::io::Write;
        let bytes = std::mem::take(&mut self.state().pending);
        let mut err = std::io::stderr().lock();
        err.write_all(&bytes)?;
        err.flush()
    }
}
