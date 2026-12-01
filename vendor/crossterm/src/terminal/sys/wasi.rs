//! WASI: there is no termios or ioctl, so the host terminal (xterm.js in the browser, or the
//! terminal Wasmtime runs in) owns raw mode. The size starts from `COLUMNS`/`LINES` and is then
//! kept current by the host's `CSI 8 ; rows ; cols t` reports on stdin (see `parse.rs`).

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::terminal::WindowSize;

static RAW: AtomicBool = AtomicBool::new(false);
/// cols << 16 | rows; 0 until set.
static SIZE: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_size_from_host(cols: u16, rows: u16) {
    SIZE.store(((cols as u32) << 16) | rows as u32, Ordering::Relaxed);
}

pub(crate) fn is_raw_mode_enabled() -> bool {
    RAW.load(Ordering::Relaxed)
}

pub(crate) fn enable_raw_mode() -> io::Result<()> {
    RAW.store(true, Ordering::Relaxed);
    Ok(())
}

pub(crate) fn disable_raw_mode() -> io::Result<()> {
    RAW.store(false, Ordering::Relaxed);
    Ok(())
}

fn env_u16(name: &str) -> Option<u16> {
    std::env::var(name).ok()?.trim().parse().ok()
}

pub(crate) fn size() -> io::Result<(u16, u16)> {
    let s = SIZE.load(Ordering::Relaxed);
    if s != 0 {
        return Ok(((s >> 16) as u16, (s & 0xffff) as u16));
    }
    Ok((env_u16("COLUMNS").unwrap_or(80), env_u16("LINES").unwrap_or(24)))
}

pub(crate) fn window_size() -> io::Result<WindowSize> {
    let (columns, rows) = size()?;
    Ok(WindowSize { rows, columns, width: 0, height: 0 })
}

#[cfg(feature = "events")]
pub fn supports_keyboard_enhancement() -> io::Result<bool> {
    Ok(false)
}
