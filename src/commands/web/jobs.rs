//! `qsmxt web`'s runs that outlive it. A `qsmxt run` the page starts is not the server's child
//! in the usual sense: it runs in its own process group, its output going to a log file and its
//! events to an events file (`--events`), both under `<root>/.qsmxt/jobs/`, with a small record
//! (`<name>.json`: pid, command, files) beside them. The server follows those files and hands
//! the page what they gain as the process's `output` and `event` messages, as for any process.
//!
//! When the server stops (or restarts), the runs go on; a server started on the same root finds
//! them again from their records ([`rediscover`]) and follows them from where their files are.
//! TUIs, shells and checks are still the server's own and end with it.

use super::*;

/// A run's files and record.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(super) struct Job {
    pub pid: u32,
    /// The arguments (`run …`), as given to it (native paths).
    pub args: Vec<String>,
    pub log: PathBuf,
    pub events: PathBuf,
    /// Seconds since the epoch when it started.
    pub started: u64,
}

/// The events of each followed run so far (the page's view of one it did not start).
static HISTORY: Mutex<Vec<(u64, Job, Vec<String>)>> = Mutex::new(Vec::new());

/// Whether `args` start a run that should outlive the server (not a dry run).
pub(super) fn is_run(args: &[String]) -> bool {
    args.first().is_some_and(|a| a == "run") && !args.iter().any(|a| a == "--dry" || a == "--dry-run" || a == "--help" || a == "-h")
}

fn dir(s: &Server) -> PathBuf {
    s.roots().root.join(".qsmxt").join("jobs")
}

fn record_path(job: &Job) -> PathBuf {
    job.log.with_extension("json")
}

/// Starts `qsmxt <args>` detached: its own process group, output to a log, events to a file.
pub(super) fn spawn(s: &Shared, id: u64, args: &[String], cwd: &Path, env: &[(String, String)]) -> Result<Value, String> {
    use std::os::unix::process::CommandExt;
    let jobs = dir(s);
    std::fs::create_dir_all(&jobs).map_err(|e| format!("{}: {e}", jobs.display()))?;
    let started = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let name = format!("{started}-{id}");
    let log = jobs.join(format!("{name}.log"));
    let mut args = args.to_vec();
    // Its events: the file it was given, else one beside its log.
    let events = match args.iter().position(|a| a == "--events") {
        Some(i) if i + 1 < args.len() => PathBuf::from(&args[i + 1]),
        _ => {
            let path = jobs.join(format!("{name}.events"));
            args.push("--events".into());
            args.push(path.display().to_string());
            path
        }
    };
    let out = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(&s.exe);
    cmd.args(&args).current_dir(cwd).stdin(std::process::Stdio::null()).stdout(out).stderr(err).process_group(0);
    for (k, v) in env.iter().filter(|(k, _)| k != "QSMXT_PAGE") {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let job = Job { pid: child.id(), args, log, events, started };
    if let Ok(text) = serde_json::to_string_pretty(&job) {
        let _ = std::fs::write(record_path(&job), text);
    }
    let done = Arc::new(Mutex::new(None::<i64>));
    {
        let done = done.clone();
        std::thread::spawn(move || {
            let code = child.wait().ok().and_then(|st| st.code()).map_or(-1, i64::from);
            *done.lock().unwrap_or_else(|e| e.into_inner()) = Some(code);
        });
    }
    follow(s, id, job.clone(), Some(done));
    Ok(json!({ "proc": id, "pid": job.pid }))
}

/// Whether process `pid` is still running (not gone, not a zombie).
fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        // The state follows the command's closing parenthesis.
        stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().next()).is_some_and(|state| state != "Z" && state != "X")
    })
}

/// Registers run `job` as process `id` and follows its files until it ends; `done` (a run this
/// server started) has its exit code, else (a run found again) it ends when its pid is gone.
fn follow(s: &Shared, id: u64, job: Job, done: Option<Arc<Mutex<Option<i64>>>>) {
    let (kill_tx, mut kill_rx) = mpsc::unbounded_channel::<()>();
    s.procs.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Proc {
        stdin: None, master: None, kill: None, pid: Some(job.pid), page: None, tokio_kill: Some(kill_tx), interactive: false,
    });
    HISTORY.lock().unwrap_or_else(|e| e.into_inner()).push((id, job.clone(), Vec::new()));
    let pid = job.pid;
    tokio::spawn(async move {
        while kill_rx.recv().await.is_some() {
            // The whole group: the run and anything it started.
            let _ = std::process::Command::new("kill").args(["-TERM", &format!("-{pid}")]).status();
        }
    });
    let s = s.clone();
    tokio::spawn(async move {
        let (mut log_at, mut events_at) = (0u64, 0u64);
        let mut partial = String::new();
        loop {
            let ended = match &done {
                Some(d) => *d.lock().unwrap_or_else(|e| e.into_inner()),
                None => (!alive(job.pid)).then_some(-1),
            };
            // What the files gained (read once more after the end: its last lines).
            if let Some(bytes) = read_from(&job.log, &mut log_at) {
                let bytes = s.page_text(bytes);
                s.tell(json!({ "op": "output", "proc": id, "fd": 1, "data": base64::engine::general_purpose::STANDARD.encode(&bytes) }));
            }
            if let Some(bytes) = read_from(&job.events, &mut events_at) {
                partial.push_str(&String::from_utf8_lossy(&bytes));
                while let Some(i) = partial.find('\n') {
                    let line: String = partial.drain(..=i).collect();
                    let Ok(event) = serde_json::from_str::<Value>(line.trim()) else { continue };
                    let event = s.to_page(event);
                    if let Some(h) = HISTORY.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|h| h.0 == id) {
                        h.2.push(event.to_string());
                    }
                    s.tell(json!({ "op": "event", "proc": id, "event": event }));
                }
            }
            if let Some(code) = ended {
                // A run found again: its code from how its run finished.
                let code = if code >= 0 { code } else { finished_code(&job.events) };
                let _ = std::fs::remove_file(record_path(&job));
                HISTORY.lock().unwrap_or_else(|e| e.into_inner()).retain(|h| h.0 != id);
                tokio::time::sleep(Duration::from_millis(300)).await;
                super::finished(&s, id, code);
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    });
}

/// What `path` gained since `at` (moved on), if anything.
fn read_from(path: &Path, at: &mut u64) -> Option<Vec<u8>> {
    use std::io::Seek;
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len <= *at {
        return None;
    }
    f.seek(std::io::SeekFrom::Start(*at)).ok()?;
    let mut out = Vec::with_capacity((len - *at) as usize);
    f.take(len - *at).read_to_end(&mut out).ok()?;
    *at += out.len() as u64;
    Some(out)
}

/// A finished run's exit code from its events: 0 when its `run_finished` says ok, else 1.
fn finished_code(events: &Path) -> i64 {
    let text = std::fs::read_to_string(events).unwrap_or_default();
    let ok = text.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v.get("event").and_then(Value::as_str) == Some("run_finished"))
        .and_then(|v| v.get("ok").and_then(Value::as_bool));
    i64::from(ok != Some(true))
}

/// The runs going on under the root that this server did not start (a server before it did):
/// followed again, each as a new process. Records of runs that have ended are removed.
pub(super) fn rediscover(s: &Shared) {
    let Ok(entries) = std::fs::read_dir(dir(s)) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Some(job) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Job>(&t).ok()) else { continue };
        let ours = std::fs::read(format!("/proc/{}/cmdline", job.pid)).is_ok_and(|c| c.split(|b| *b == 0).any(|a| a == b"run"));
        if !alive(job.pid) || !ours {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let id = s.next.fetch_add(1, Ordering::Relaxed);
        log::info!("Following run {} again (pid {}): {}", id, job.pid, job.args.join(" "));
        follow(s, id, job, None);
    }
}

/// The runs followed now, for a page that did not start them: each one's process, command (as
/// the page sees it), events so far and the end of its log (64 KiB at most).
pub(super) fn list(s: &Server) -> Value {
    let jobs = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    Value::Array(jobs.iter().map(|(id, job, events)| {
        let log = std::fs::read(&job.log).unwrap_or_default();
        let tail = log[log.len().saturating_sub(65536)..].to_vec();
        json!({
            "proc": id,
            "args": job.args.iter().map(|a| s.page_path(a)).collect::<Vec<_>>(),
            "started": job.started,
            "events": events,
            "log": String::from_utf8_lossy(&s.page_text(tail)),
        })
    }).collect())
}

/// How many runs go on when the server stops (told in its log).
pub(super) fn running() -> usize {
    HISTORY.lock().unwrap_or_else(|e| e.into_inner()).len()
}
