//! `qsmxt web`'s processes: `qsmxt <args>` in a terminal (a pty) or with pipes, their page links,
//! their ends and their memory. Runs that outlive the server are [`super::jobs`]'.

use tokio::io::AsyncBufReadExt;

use super::*;

pub(super) fn pty_size(cols: u16, rows: u16) -> portable_pty::PtySize {
    portable_pty::PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }
}

/// A process to start ([`spawn`]): `qsmxt <args>` (paths the page's, `/data/…`), or a login shell
/// (`shell`, only with `--shell full`); in a terminal of size `pty` or with pipes; with a page
/// link when `link` asks; with the variables `env` (only those [`env_of`] lets through).
pub(super) struct Launch {
    pub args: Vec<String>,
    pub shell: bool,
    pub link: bool,
    pub pty: Option<portable_pty::PtySize>,
    pub env: Vec<(String, String)>,
}

/// Whether a process gets a page link: the TUI and what runs in a terminal (a run's events, a
/// TUI started there), or when the page asks (`link`). Quiet checks on pipes have none.
fn wants_link(l: &Launch, args: &[String]) -> bool {
    l.pty.is_some() || l.link || args.first().is_some_and(|a| a == "tui")
}

/// Starts `qsmxt <args>` (this executable), in a pty or with pipes, with its page link if it
/// has one: its id and pid.
pub(super) async fn spawn(s: &Shared, l: &Launch) -> Result<(u64, Option<u32>), String> {
    let args: Vec<String> = l.args.iter().map(|a| s.native_arg(a)).collect();
    if args.first().is_some_and(|a| a == "web") {
        return Err("qsmxt web does not start itself".into());
    }
    let cwd = s.roots().root;
    let id = s.next.fetch_add(1, Ordering::Relaxed);
    // The environment: the allowed variables, the page link, a terminal type.
    let mut env = env_of(s, &l.env);
    // A real login shell: only with --shell full.
    if l.shell && s.policy.shell != policy::Shell::Full {
        return Err("a shell is not offered on this server (qsmxt web --shell full)".into());
    }
    // A run goes on without the server (jobs.rs): its files, not a page link, carry it.
    if jobs::is_run(&args) {
        return Ok((id, jobs::spawn(s, id, &args, &cwd, &env)?));
    }
    let link = if wants_link(l, &args) {
        let (sock, page_tx, task) = page_link(s, id)?;
        env.push(("QSMXT_PAGE".into(), sock.display().to_string()));
        // The page's root: a TUI shows paths under it as the page does (`/data/…`), and its run
        // events carry data paths (PROTOCOL.md §4.4).
        env.push(("QSMXT_DATA_ROOT".into(), s.roots().root_text));
        Some((page_tx, task))
    } else {
        None
    };
    let pid = match l.pty {
        Some(size) => spawn_pty(s, l.shell, size, id, &args, &cwd, &env, link)?,
        None => spawn_pipes(s, id, &args, &cwd, &env, link)?,
    };
    if !l.shell {
        if let Some(p) = s.procs.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&id) {
            p.args = l.args.clone();
        }
    }
    Ok((id, pid))
}

/// The variables a process may be given, their paths as here (the root now).
pub(super) fn env_of(s: &Server, given: &[(String, String)]) -> Vec<(String, String)> {
    given.iter().filter(|(k, _)| matches!(k.as_str(), "QSMXT_PIPELINES_DIR" | "RAYON_NUM_THREADS" | "NO_COLOR"))
        .map(|(k, v)| (k.clone(), s.native_arg(v))).collect()
}

type Link = Option<(mpsc::UnboundedSender<String>, tokio::task::JoinHandle<()>)>;

/// Process `id`'s page link: a socket it connects to (named in its `QSMXT_PAGE`), what the page
/// sends it, and the task that serves it (aborted when the process ends, with its listener).
fn page_link(s: &Shared, id: u64) -> Result<(PathBuf, mpsc::UnboundedSender<String>, tokio::task::JoinHandle<()>), String> {
    let sock_path = s.sockets.path().join(format!("p{id}.sock"));
    let listener = tokio::net::UnixListener::bind(&sock_path).map_err(|e| e.to_string())?;
    let (page_tx, mut page_rx) = mpsc::unbounded_channel::<String>();
    let s = s.clone();
    let task = tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else { return };
        drop(listener);
        let (r, mut w) = stream.into_split();
        let mut lines = tokio::io::BufReader::new(r).lines();
        let writer = tokio::spawn(async move {
            while let Some(line) = page_rx.recv().await {
                if let Err(e) = w.write_all(format!("{line}\n").as_bytes()).await {
                    log::warn!("process {id}'s page link: {e}");
                    break;
                }
            }
        });
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    if let Ok(event) = serde_json::from_str::<Value>(&line) {
                        s.tell(json!({ "op": "event", "proc": id, "event": s.to_page(event) }));
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    log::warn!("process {id}'s page link: {e}");
                    break;
                }
            }
        }
        log::debug!("process {id}'s page link closed");
        writer.abort();
    });
    Ok((sock_path, page_tx, task))
}

/// `spawn` in a terminal (a pty): a real shell with `--shell full`, else `qsmxt <args>`.
#[allow(clippy::too_many_arguments)]
fn spawn_pty(s: &Shared, shell: bool, size: portable_pty::PtySize, id: u64, args: &[String], cwd: &Path, env: &[(String, String)], link: Link)
    -> Result<Option<u32>, String> {
    let system = portable_pty::native_pty_system();
    let pair = system.openpty(size).map_err(|e| e.to_string())?;
    let mut cmd = if shell {
        let mut c = portable_pty::CommandBuilder::new(std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into()));
        c.arg("-l");
        c
    } else {
        let mut c = portable_pty::CommandBuilder::new(&s.exe);
        c.args(args);
        c
    };
    cmd.cwd(cwd);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let mut pty_in = pair.master.take_writer().map_err(|e| e.to_string())?;
    // What the page types goes to the terminal from a thread of its own: a write that waits (a
    // process not reading) never holds up the server.
    let (in_tx, in_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        for data in in_rx {
            if pty_in.write_all(&data).and_then(|()| pty_in.flush()).is_err() {
                break;
            }
        }
    });
    let pid = child.process_id();
    let killer = child.clone_killer();
    let (page, link) = link.unzip();
    let interactive = shell || args.first().is_some_and(|a| a == "tui");
    s.procs.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Proc {
        stdin: Some(Box::new(ChannelWriter(move |d| in_tx.send(d).is_ok()))), master: Some(pair.master), kill: Some(killer), pid, page, link,
        tokio_kill: None, interactive, args: Vec::new(), terminal: true, work: browse::work(interactive, args),
    });
    let s2 = s.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 16384];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => s2.tell(json!({ "op": "output", "proc": id, "fd": 1, "data": base64::engine::general_purpose::STANDARD.encode(&buf[..n]) })),
            }
        }
    });
    let s3 = s.clone();
    std::thread::spawn(move || {
        let code = child.wait().map(|st| st.exit_code() as i64).unwrap_or(-1);
        // The last output and the files it wrote first.
        std::thread::sleep(Duration::from_millis(300));
        finished(&s3, id, code);
    });
    Ok(pid)
}

/// `spawn` with pipes (quiet checks, servers the page talks to line by line).
fn spawn_pipes(s: &Shared, id: u64, args: &[String], cwd: &Path, env: &[(String, String)], link: Link) -> Result<Option<u32>, String> {
    let mut cmd = tokio::process::Command::new(&s.exe);
    cmd.args(args).current_dir(cwd).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdin = child.stdin.take();
    let (kill_tx, mut kill_rx) = mpsc::unbounded_channel::<()>();
    // Stdin: written from the page through a blocking writer over a channel.
    let (in_tx, mut in_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    if let Some(mut stdin) = stdin {
        tokio::spawn(async move {
            while let Some(d) = in_rx.recv().await {
                if stdin.write_all(&d).await.is_err() {
                    break;
                }
            }
        });
    }
    let (page, link) = link.unzip();
    s.procs.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Proc {
        stdin: Some(Box::new(ChannelWriter(move |d| in_tx.send(d).is_ok()))), master: None, kill: None, pid, page, link, tokio_kill: Some(kill_tx),
        interactive: false, args: Vec::new(), terminal: false, work: browse::work(false, args),
    });
    for (fd, pipe) in [(1, stdout.map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Unpin + Send>)), (2, stderr.map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Unpin + Send>))] {
        let Some(pipe) = pipe else { continue };
        tokio::spawn(forward_lines(s.clone(), id, fd, pipe));
    }
    let s3 = s.clone();
    tokio::spawn(async move {
        let code = tokio::select! {
            st = child.wait() => st.ok().and_then(|st| st.code()).map_or(-1, i64::from),
            _ = kill_rx.recv() => { let _ = child.kill().await; 130 }
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        finished(&s3, id, code);
    });
    Ok(pid)
}

/// A pipe's output to the pages: whole lines, their paths as the page sees them (a line split
/// between reads waits for its end, up to 64 KiB).
async fn forward_lines(s: Shared, id: u64, fd: u8, mut pipe: Box<dyn tokio::io::AsyncRead + Unpin + Send>) {
    let mut buf = vec![0u8; 16384];
    let mut held: Vec<u8> = Vec::new();
    let send = |bytes: Vec<u8>| {
        let bytes = s.page_text(bytes);
        s.tell(json!({ "op": "output", "proc": id, "fd": fd, "data": base64::engine::general_purpose::STANDARD.encode(&bytes) }));
    };
    loop {
        match pipe.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                held.extend_from_slice(&buf[..n]);
                let cut = if held.len() > 65536 { held.len() } else { held.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1) };
                if cut > 0 {
                    let rest = held.split_off(cut);
                    send(std::mem::replace(&mut held, rest));
                }
            }
        }
    }
    if !held.is_empty() {
        send(held);
    }
}

/// A writer that hands each write to `F` (a channel's sender); an error once that is closed.
struct ChannelWriter<F: FnMut(Vec<u8>) -> bool>(F);

impl<F: FnMut(Vec<u8>) -> bool> Write for ChannelWriter<F> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if !(self.0)(buf.to_vec()) {
            return Err(std::io::Error::other("closed"));
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Process `id` has ended with `code`: forgotten, its page link closed, the pages told.
pub(super) fn finished(s: &Server, id: u64, code: i64) {
    let gone = s.procs.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    if let Some(task) = gone.and_then(|p| p.link) {
        task.abort();
    }
    let _ = std::fs::remove_file(s.sockets.path().join(format!("p{id}.sock")));
    s.tell(json!({ "op": "exit", "proc": id, "code": code }));
}

/// Each running process's resident memory, every second.
pub(super) fn memory(s: Shared) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let pids: Vec<(u64, u32)> = s.procs.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|(id, p)| Some((*id, p.pid?))).collect();
            let s2 = s.clone();
            let _ = tokio::task::spawn_blocking(move || {
                for (id, pid) in pids {
                    if let Some(bytes) = sys::rss(pid) {
                        s2.tell(json!({ "op": "memory", "proc": id, "bytes": bytes }));
                    }
                }
            }).await;
        }
    });
}
