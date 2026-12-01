//! WASI event source: stdin bytes through the unix ANSI parser. Waiting uses `poll(2)`, which
//! wasi-libc maps onto `poll_oneoff` (an fd_read subscription plus a clock subscription).

use std::collections::VecDeque;
use std::io::{self, Read};
use std::time::Duration;

use crate::event::sys::unix::parse::parse_event;
use crate::event::timeout::PollTimeout;
use crate::event::{source::EventSource, InternalEvent};

const BUF: usize = 1024;

pub(crate) struct WasiEventSource {
    buffer: Vec<u8>,
    events: VecDeque<InternalEvent>,
    tty: [u8; BUF],
}

impl WasiEventSource {
    pub fn new() -> io::Result<Self> {
        Ok(WasiEventSource { buffer: Vec::with_capacity(256), events: VecDeque::new(), tty: [0; BUF] })
    }

    fn advance(&mut self, n: usize) {
        for idx in 0..n {
            let more = idx + 1 < n;
            self.buffer.push(self.tty[idx]);
            match parse_event(&self.buffer, more) {
                Ok(Some(ie)) => {
                    self.events.push_back(ie);
                    self.buffer.clear();
                }
                Ok(None) => {}
                Err(_) => self.buffer.clear(),
            }
        }
    }
}

fn stdin_ready(timeout: Option<Duration>) -> io::Result<bool> {
    let mut fds = [libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 }];
    let ms = timeout.map_or(-1, |t| t.as_millis().min(i32::MAX as u128) as i32);
    let r = unsafe { libc::poll(fds.as_mut_ptr(), 1, ms) };
    if r < 0 {
        let e = io::Error::last_os_error();
        if e.kind() == io::ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(e);
    }
    Ok(r > 0 && fds[0].revents & libc::POLLIN != 0)
}

impl EventSource for WasiEventSource {
    fn try_read(&mut self, timeout: Option<Duration>) -> io::Result<Option<InternalEvent>> {
        let timeout = PollTimeout::new(timeout);
        loop {
            if let Some(ev) = self.events.pop_front() {
                return Ok(Some(ev));
            }
            if timeout.leftover().is_some_and(|t| t.is_zero()) {
                return Ok(None);
            }
            if !stdin_ready(timeout.leftover())? {
                if timeout.elapsed() {
                    return Ok(None);
                }
                continue;
            }
            let n = io::stdin().lock().read(&mut self.tty)?;
            if n == 0 {
                // EOF: nothing more will come.
                return Ok(None);
            }
            self.advance(n);
        }
    }
}
