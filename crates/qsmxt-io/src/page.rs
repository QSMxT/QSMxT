//! The link to the QSMxT web page, for the running TUI's page messages and `qsmxt run`'s events
//! (`qsmxt-tui`'s `browser` module has the protocol). Two transports:
//!
//! - the browser build: the WASI host's imports ([`crate::browser`]);
//! - a native process started by `qsmxt web`: the Unix socket `QSMXT_PAGE` names, one JSON object
//!   per line each way, a reader thread queueing what the page sends.
//!
//! A native process without `QSMXT_PAGE` has no page: [`linked`] is false and nothing is sent.

/// Whether this process is linked to a page.
pub fn linked() -> bool {
    #[cfg(target_os = "wasi")]
    return true;
    #[cfg(unix)]
    return native::link().is_some();
    #[allow(unreachable_code)]
    false
}

/// The next message the page queued for the running TUI, if any (it does not wait).
pub fn page_command() -> Option<Vec<u8>> {
    #[cfg(target_os = "wasi")]
    return crate::browser::page_command();
    #[cfg(unix)]
    return native::link().and_then(native::Link::next);
    #[allow(unreachable_code)]
    None
}

/// Waits up to `timeout` for a message from the page (natively; elsewhere it does not wait):
/// true when one is queued. The TUI waits on its keys and on this in turn, so a page message is
/// handled at once rather than after the keyboard's wait.
pub fn page_wait(timeout: std::time::Duration) -> bool {
    #[cfg(unix)]
    if let Some(link) = native::link() {
        return link.wait(timeout);
    }
    let _ = timeout;
    false
}

/// Hand the page an event (a JSON object with `event`), whether or not a run is going.
pub fn send_event(json: &str) {
    #[cfg(target_os = "wasi")]
    crate::browser::send_event(json);
    #[cfg(unix)]
    if let Some(link) = native::link() {
        link.send(json);
    }
    #[cfg(not(any(unix, target_os = "wasi")))]
    let _ = json;
}

#[cfg(unix)]
mod native {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::{Mutex, OnceLock};

    pub(super) struct Link {
        /// Lines for the page, written by a thread of their own: the TUI never waits on the page.
        writer: Mutex<std::sync::mpsc::Sender<String>>,
        queue: Mutex<Receiver<Vec<u8>>>,
        /// A message taken off the queue by [`Link::wait`], not yet handled.
        held: Mutex<Option<Vec<u8>>>,
    }

    impl Link {
        pub(super) fn next(&self) -> Option<Vec<u8>> {
            if let Some(m) = self.held.lock().ok()?.take() {
                return Some(m);
            }
            self.queue.lock().ok()?.try_recv().ok()
        }

        pub(super) fn wait(&self, timeout: std::time::Duration) -> bool {
            let Ok(mut held) = self.held.lock() else { return false };
            if held.is_some() {
                return true;
            }
            *held = self.queue.lock().ok().and_then(|q| q.recv_timeout(timeout).ok());
            held.is_some()
        }

        pub(super) fn send(&self, json: &str) {
            if let Ok(w) = self.writer.lock() {
                let _ = w.send(json.to_string());
            }
        }
    }

    pub(super) fn link() -> Option<&'static Link> {
        static LINK: OnceLock<Option<Link>> = OnceLock::new();
        LINK.get_or_init(|| {
            let path = std::env::var_os("QSMXT_PAGE").filter(|p| !p.is_empty())?;
            let stream = UnixStream::connect(path).ok()?;
            // The link is this process's: processes it starts (scans, conversions) have none.
            std::env::remove_var("QSMXT_PAGE");
            let reader = stream.try_clone().ok()?;
            let (tx, rx) = channel();
            std::thread::Builder::new().name("qsmxt-page".into()).spawn(move || {
                for line in BufReader::new(reader).lines() {
                    let Ok(line) = line else { break };
                    if tx.send(line.into_bytes()).is_err() {
                        break;
                    }
                }
            }).ok()?;
            let (out_tx, out_rx) = channel::<String>();
            let mut out = stream;
            std::thread::Builder::new().name("qsmxt-page-out".into()).spawn(move || {
                for line in out_rx {
                    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                        break;
                    }
                }
            }).ok()?;
            Some(Link { writer: Mutex::new(out_tx), queue: Mutex::new(rx), held: Mutex::new(None) })
        }).as_ref()
    }
}
