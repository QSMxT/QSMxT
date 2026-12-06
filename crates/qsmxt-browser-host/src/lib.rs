//! The `qsmxt` host imports of the browser build, behind safe functions. The QSMxT web page's
//! WASI host provides them; `qsmxt_io::browser` is what the rest of QSMxT calls.
//!
//! Every import takes `(pointer, length)` pairs of UTF-8 strings in this module's memory, which
//! the host reads (and, for the error buffer, writes) before it returns.

#[cfg(target_os = "wasi")]
#[link(wasm_import_module = "qsmxt")]
extern "C" {
    fn http_get(url: *const u8, url_len: usize, path: *const u8, path_len: usize, err: *mut u8, err_cap: usize) -> i32;
    fn dcm2niix(args: *const u8, args_len: usize, log: *const u8, log_len: usize) -> i32;
    fn open_file(path: *const u8, path_len: usize) -> i32;
    #[link_name = "event"]
    fn host_event(json: *const u8, json_len: usize) -> i32;
    #[link_name = "terminal_size"]
    fn host_terminal_size() -> u32;
    #[link_name = "page_command"]
    fn host_page_command(buf: *mut u8, cap: usize) -> i32;
}

/// GET `url` into the file at `path` (the page's `fetch`). `Ok` with the HTTP status (the file is
/// written only for a 2xx), or `Err` with why the request failed.
#[cfg(target_os = "wasi")]
pub fn get_to_file(url: &str, path: &str) -> Result<i32, String> {
    let mut err = vec![0u8; 2048];
    // SAFETY: the pointers and lengths describe live buffers for the duration of the call.
    let status = unsafe { http_get(url.as_ptr(), url.len(), path.as_ptr(), path.len(), err.as_mut_ptr(), err.len()) };
    if status < 0 {
        // Minus the error's length, written into `err`; a length past the buffer is not one of
        // those (a host error code), and says only that the request failed.
        let n = status.unsigned_abs() as usize;
        if n > err.len() {
            return Err(format!("the page's fetch failed (code {status})"));
        }
        return Err(String::from_utf8_lossy(&err[..n]).into_owned());
    }
    Ok(status)
}

/// Run the page's dcm2niix with `args_json` (a JSON array of strings), writing what it printed to
/// the file at `log`. Its exit code, or a negative number when it could not start.
#[cfg(target_os = "wasi")]
pub fn run_dcm2niix(args_json: &str, log: &str) -> i32 {
    // SAFETY: as in `get_to_file`.
    unsafe { dcm2niix(args_json.as_ptr(), args_json.len(), log.as_ptr(), log.len()) }
}

/// Show the file at `path` in a tab of the page.
#[cfg(target_os = "wasi")]
pub fn open(path: &str) {
    // SAFETY: as in `get_to_file`.
    unsafe { open_file(path.as_ptr(), path.len()) };
}

/// The page terminal's size now, `(columns, rows)`: it follows the browser window, which a WASI
/// program cannot otherwise see (no ioctl, and a command-line program does not read the resize
/// reports on stdin that the TUI reads).
#[cfg(target_os = "wasi")]
pub fn terminal_size() -> (u16, u16) {
    // SAFETY: no arguments; the host returns columns << 16 | rows.
    let size = unsafe { host_terminal_size() };
    ((size >> 16) as u16, (size & 0xffff) as u16)
}

/// Hand the page one of `qsmxt run`'s events (`qsmxt_io::events`), a JSON object, as it happens.
#[cfg(target_os = "wasi")]
pub fn event(json: &str) {
    // SAFETY: as in `get_to_file`. A page without the import answers ENOSYS, which is ignored.
    unsafe { host_event(json.as_ptr(), json.len()) };
}

/// The next message the page queued for the running TUI (a JSON object), without waiting:
/// `None` when there is none. The host answers with the message's length once it is written into
/// the buffer, 0 for none, or minus the length when the buffer is too small (the message stays
/// queued, and is asked for again with a buffer that fits). A negative answer that would fit the
/// buffer is not that: it is an error (a page without the import answers -ENOSYS), and is `None`
/// rather than asking again for ever.
#[cfg(target_os = "wasi")]
pub fn page_command() -> Option<Vec<u8>> {
    let mut buf = vec![0u8; 4096];
    loop {
        // SAFETY: the pointer and length describe a live buffer for the duration of the call.
        let n = unsafe { host_page_command(buf.as_mut_ptr(), buf.len()) };
        if n == 0 {
            return None;
        }
        if n < 0 {
            let need = n.unsigned_abs() as usize;
            if need <= buf.len() {
                return None;
            }
            buf = vec![0u8; need];
            continue;
        }
        buf.truncate((n as usize).min(buf.len()));
        return Some(buf);
    }
}
