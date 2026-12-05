//! `qsmxt web`'s system calls, the same on Linux and macOS: whether a process lives and when it
//! started, its memory, the machine's memory and name, a folder's free space, signals to a run's
//! process group, and random bytes. Linux reads `/proc` where that is cheaper; elsewhere `ps`,
//! `sysctl` and the system's calls answer.

use std::path::Path;

use nix::sys::signal::Signal;
use nix::unistd::Pid;

fn pid(pid: u32) -> Option<Pid> {
    i32::try_from(pid).ok().filter(|p| *p > 0).map(Pid::from_raw)
}

/// A command's standard output, when it succeeds (macOS: what Linux reads in /proc).
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|t| !t.is_empty())
}

/// Whether process `p` is running (not gone, not a zombie). A process of another user counts.
pub(super) fn alive(p: u32) -> bool {
    let Some(id) = pid(p) else { return false };
    if !matches!(nix::sys::signal::kill(id, None), Ok(()) | Err(nix::errno::Errno::EPERM)) {
        return false;
    }
    #[cfg(target_os = "linux")]
    if let Ok(stat) = std::fs::read_to_string(format!("/proc/{p}/stat")) {
        // The state follows the command's closing parenthesis.
        return stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().next()).is_some_and(|s| s != "Z" && s != "X");
    }
    true
}

/// When process `pid` started, as an opaque text that differs for a later process given the same
/// pid: Linux's start time in clock ticks since boot (`/proc/<pid>/stat` field 22), else `ps`'s.
pub(super) fn start_time(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // Fields after the command: the state is field 3, so the start time (22) is the 20th.
        stat.rsplit_once(')')?.1.split_whitespace().nth(19).map(str::to_string)
    }
    #[cfg(not(target_os = "linux"))]
    output("ps", &["-o", "lstart=", "-p", &pid.to_string()])
}

/// Process `pid`'s resident memory in bytes.
pub(super) fn rss(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let kb: u64 = status.lines().find(|l| l.starts_with("VmRSS:"))?.split_whitespace().nth(1)?.parse().ok()?;
        Some(kb * 1024)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let kb: u64 = output("ps", &["-o", "rss=", "-p", &pid.to_string()])?.parse().ok()?;
        Some(kb * 1024)
    }
}

/// This computer's name.
pub(super) fn hostname() -> String {
    nix::unistd::gethostname().map_or_else(|_| "this computer".into(), |h| h.to_string_lossy().to_string())
}

/// A `/proc/meminfo` figure in bytes (Linux).
#[cfg(target_os = "linux")]
fn meminfo(key: &str) -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 = info.lines().find(|l| l.starts_with(key))?.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// The machine's memory in bytes.
pub(super) fn memory_total() -> Option<u64> {
    #[cfg(target_os = "linux")]
    return meminfo("MemTotal:");
    #[cfg(not(target_os = "linux"))]
    output("sysctl", &["-n", "hw.memsize"])?.parse().ok()
}

/// The memory available to new processes, in bytes (Linux; unknown elsewhere).
pub(super) fn memory_available() -> Option<u64> {
    #[cfg(target_os = "linux")]
    return meminfo("MemAvailable:");
    #[cfg(not(target_os = "linux"))]
    None
}

/// The free space (for an unprivileged user) of the file system `path` is on, in bytes.
#[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
pub(super) fn free_bytes(path: &Path) -> Option<u64> {
    let st = nix::sys::statvfs::statvfs(path).ok()?;
    Some(u64::from(st.blocks_available()) * u64::from(st.fragment_size()))
}

/// Process group `pid` (a run and everything it started): asked to stop, or (`kill`) stopped.
pub(super) fn signal_group(p: u32, kill: bool) {
    if let Some(id) = pid(p) {
        let _ = nix::sys::signal::killpg(id, if kill { Signal::SIGKILL } else { Signal::SIGTERM });
    }
}

/// `n` random bytes from the operating system, as hex; an error (never a weaker token) when it
/// has none to give.
pub(super) fn random_hex(n: usize) -> Result<String, String> {
    Ok(random_bytes(n)?.iter().map(|b| format!("{b:02x}")).collect())
}

/// `n` random bytes from the operating system.
pub(super) fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0u8; n];
    getrandom::getrandom(&mut bytes).map_err(|e| format!("no random numbers from the system: {e}"))?;
    Ok(bytes)
}

/// Reads a line from standard input, not echoed when it is a terminal (a password).
pub(super) fn read_secret_line() -> std::io::Result<String> {
    use nix::sys::termios::{tcgetattr, tcsetattr, LocalFlags, SetArg};
    use std::io::IsTerminal;
    let stdin = std::io::stdin();
    let old = if stdin.is_terminal() {
        eprint!("Password: ");
        tcgetattr(&stdin).ok().filter(|old| {
            let mut quiet = old.clone();
            quiet.local_flags.remove(LocalFlags::ECHO);
            tcsetattr(&stdin, SetArg::TCSANOW, &quiet).is_ok()
        })
    } else {
        None
    };
    let mut line = String::new();
    let read = stdin.read_line(&mut line);
    if let Some(old) = old {
        let _ = tcsetattr(&stdin, SetArg::TCSANOW, &old);
        eprintln!();
    }
    read?;
    Ok(line.trim_end_matches(['\n', '\r']).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This process is alive with a start time, memory and a file system; a pid that cannot be
    /// is not alive.
    #[test]
    #[allow(clippy::disallowed_methods)] // native only (qsmxt web is Unix-only)
    fn this_process_is_alive_with_a_start_time() {
        let me = std::process::id();
        assert!(alive(me));
        assert!(start_time(me).is_some());
        assert_eq!(start_time(me), start_time(me));
        assert!(!alive(u32::MAX));
        assert!(rss(me).is_some_and(|b| b > 0));
        assert!(free_bytes(Path::new("/")).is_some());
        assert!(memory_total().is_some_and(|b| b > 0));
        assert!(!hostname().is_empty());
        assert_eq!(random_hex(24).unwrap().len(), 48);
    }
}
