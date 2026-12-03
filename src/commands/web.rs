//! `qsmxt web`: the QSMxT web page served with QSMxT running here, natively (the Jupyter model).
//! One origin: the page's files (`--ui`), one WebSocket (`/api/ws`) for processes, their page links
//! and file operations, and `/api/file` for bytes (ranged GET, PUT). Design:
//! `work/handovers/2026-12-03-qsmxt-web-design.md`.
//!
//! - **Paths.** The page works in `/data`; it is `--root` here. `/data/…` in what the page sends
//!   (arguments, page messages, file paths) becomes `<root>/…`, and `<root>/…` in what goes back
//!   (events, notifications) becomes `/data/…`. A path outside `--root` is refused.
//! - **Processes.** Only this executable's own subcommands (`qsmxt …`), never a shell: in a
//!   terminal (a pty) or with pipes (quiet checks). Each gets a Unix socket (`QSMXT_PAGE`) for its
//!   page link ([`qsmxt_io::page`]): `tui_*` and run events come back as `event` messages, and the
//!   page's messages to the TUI go out on it.
//! - **Security.** 127.0.0.1 by default; a random token in the printed address, kept as a cookie
//!   after the first load, checked on every request.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::sync::{broadcast, mpsc};

use crate::cli::WebArgs;

mod browse;
mod files;
mod jobs;
mod pages;

use pages::{auth, embedded, login, open_browser, random_token};
mod policy;
mod slices;

use files::{entry, list, read_file, stat, write_file};
use policy::Policy;

const COOKIE: &str = "qsmxt_token";

/// A process the page started.
struct Proc {
    stdin: Option<Box<dyn Write + Send>>,
    master: Option<Box<dyn portable_pty::MasterPty + Send>>,
    kill: Option<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
    pid: Option<u32>,
    /// Lines for its page link (the TUI's messages from the page).
    page: Option<mpsc::UnboundedSender<String>>,
    tokio_kill: Option<mpsc::UnboundedSender<()>>,
    /// The TUI or a shell: it ends when no page has been connected for a while (runs go on).
    interactive: bool,
}

/// The folder the page works in (its /data), switchable from the page (`--browse`).
#[derive(Clone)]
struct Roots {
    root: PathBuf,
    root_text: String,
    /// The page's /tmp: `<root>/.qsmxt/tmp` (plans, exports the page reads back).
    tmp_text: String,
}

impl Roots {
    fn new(root: PathBuf) -> Roots {
        let tmp = root.join(".qsmxt").join("tmp");
        let _ = std::fs::create_dir_all(&tmp);
        Roots { tmp_text: tmp.display().to_string(), root_text: root.display().to_string(), root }
    }
}

struct Server {
    roots: std::sync::RwLock<Roots>,
    /// Where the page may move its root (`--browse`), if anywhere.
    browse: Option<PathBuf>,
    /// The file watcher (moved with the root).
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
    token: String,
    exe: PathBuf,
    sockets: tempfile::TempDir,
    procs: Mutex<HashMap<u64, Proc>>,
    policy: Policy,
    /// Sessions of people who gave the password (cookie values).
    sessions: Mutex<std::collections::HashSet<String>>,
    next: AtomicU64,
    /// Everything the server tells the pages (output, events, exits, file changes).
    tx: broadcast::Sender<String>,
    /// Pages connected now.
    sessions_open: AtomicU64,
}

type Shared = Arc<Server>;

pub fn execute(args: WebArgs) -> qsmxt_io::Result<()> {
    let err = |e: String| qsmxt_io::error::QsmxtError::Config(e);
    if args.hash_password {
        return policy::hash_password(random_token().as_bytes().get(..16).unwrap_or_default()).map_err(|e| err(e.to_string()));
    }
    let policy = Policy::from_args(&args).map_err(err)?;
    if policy.shell == policy::Shell::Full {
        log::warn!("--shell full: anyone who can open the page gets a shell on this computer as you");
    }
    let given = args.root.clone().or_else(|| browse::last_root().filter(|_| args.root.is_none())).unwrap_or_else(|| PathBuf::from("."));
    let root = std::fs::canonicalize(&given).map_err(|e| err(format!("--root {}: {e}", given.display())))?;
    let browse_base = browse::base(&args, &policy, &root).map_err(err)?;
    let ui = args.ui.as_ref().map(|dir| std::fs::canonicalize(dir).map_err(|e| err(format!("--ui {}: {e}", dir.display())))).transpose()?;
    let token = args.token.clone().unwrap_or_else(random_token);
    let sockets = tempfile::Builder::new().prefix("qsmxt-web-").tempdir().map_err(|e| err(e.to_string()))?;
    let (tx, _) = broadcast::channel(8192);
    browse::remember(&root);
    let server = Arc::new(Server {
        roots: std::sync::RwLock::new(Roots::new(root)),
        browse: browse_base,
        watcher: Mutex::new(None),
        token: token.clone(),
        exe: std::env::current_exe().map_err(|e| err(e.to_string()))?,
        sockets,
        procs: Mutex::new(HashMap::new()),
        policy,
        sessions: Mutex::new(std::collections::HashSet::new()),
        sessions_open: AtomicU64::new(0),
        next: AtomicU64::new(1),
        tx,
    });
    let loopback = args.bind == "127.0.0.1" || args.bind == "::1" || args.bind == "localhost";
    if !loopback {
        log::warn!("Listening on {}: anyone who can reach it and has the token can run QSMxT as you. Prefer an SSH tunnel to 127.0.0.1", args.bind);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| err(e.to_string()))?;
    runtime.block_on(async move {
        watch(server.clone());
        memory(server.clone());
        jobs::rediscover(&server);
        let api = Router::new()
            .route("/api/ws", get(ws))
            .route("/api/file", get(read_file).put(write_file))
            .route("/api/slice", get(slices::slice))
            .route("/api/hello", get(hello_http))
            .route("/api/login", axum::routing::post(login));
        let api = match &ui {
            Some(dir) => api.fallback_service(tower_http::services::ServeDir::new(dir)),
            None => api.fallback(embedded),
        };
        let app = api
            .layer(middleware::from_fn_with_state(server.clone(), auth))
            .with_state(server.clone());
        let listener = tokio::net::TcpListener::bind((args.bind.as_str(), args.port)).await
            .map_err(|e| err(format!("{}:{}: {e}", args.bind, args.port)))?;
        let host = if loopback { "127.0.0.1".to_string() } else { args.bind.clone() };
        let url = format!("http://{host}:{}/?token={token}", args.port);
        println!("QSMxT web: {} as /data\n\n    {url}\n", server.roots().root.display());
        if !args.no_browser {
            open_browser(&url);
        }
        // Stopping it (Ctrl-C, SIGTERM): its runs go on (jobs.rs), and it says so.
        tokio::spawn(async {
            let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = async { match term.as_mut() { Some(t) => { t.recv().await; } None => std::future::pending::<()>().await } } => {}
            }
            let n = jobs::running();
            if n > 0 {
                log::warn!("qsmxt web is stopping: {n} run{} going on (a qsmxt web started on this folder follows them again)", if n == 1 { " keeps" } else { "s keep" });
            }
            std::process::exit(0);
        });
        axum::serve(listener, app).await.map_err(|e| err(e.to_string()))
    })
}








impl Server {
    /// The root now (it can change: `--browse`).
    fn roots(&self) -> Roots {
        self.roots.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// A page path (`/data/…`) as a path under `--root`, refused outside it.
    fn native(&self, page: &str) -> Result<PathBuf, String> {
        let r = self.roots();
        let (base, rest) = match (page.strip_prefix("/data"), page.strip_prefix("/tmp")) {
            (Some(rest), _) if rest.is_empty() || rest.starts_with('/') => (r.root.clone(), rest),
            (_, Some(rest)) if rest.is_empty() || rest.starts_with('/') => (PathBuf::from(&r.tmp_text), rest),
            _ => return Err(format!("{page}: not under /data")),
        };
        let mut out = base;
        for c in Path::new(rest.trim_start_matches('/')).components() {
            match c {
                Component::Normal(x) => out.push(x),
                Component::CurDir => {}
                _ => return Err(format!("{page}: not under /data")),
            }
        }
        // A symlink pointing out of the root: refused where it already exists.
        if let Ok(real) = std::fs::canonicalize(&out) {
            if !real.starts_with(&r.root) {
                return Err(format!("{page}: outside the folder qsmxt web serves"));
            }
        }
        Ok(out)
    }

    /// A native path as the page's (`<root>/…` → `/data/…`).
    fn page_path(&self, native: &str) -> String {
        let r = self.roots();
        if let Some(rest) = native.strip_prefix(&r.tmp_text).filter(|r| r.is_empty() || r.starts_with('/')) {
            return format!("/tmp{rest}");
        }
        match native.strip_prefix(&r.root_text) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("/data{rest}"),
            _ => native.to_string(),
        }
    }

    /// `/data/…` → `<root>/…` in one argument (`--flag=/data/x` too).
    fn native_arg(&self, arg: &str) -> String {
        let r = self.roots();
        let swap = |s: &str| -> String {
            if s == "/data" || s.starts_with("/data/") {
                format!("{}{}", r.root_text, &s[5..])
            } else if s == "/tmp" || s.starts_with("/tmp/") {
                format!("{}{}", r.tmp_text, &s[4..])
            } else {
                s.to_string()
            }
        };
        match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => format!("{flag}={}", swap(value)),
            _ => swap(arg),
        }
    }

    /// Every string in `v` passed through `f`.
    fn map_strings(v: &mut Value, f: &dyn Fn(&str) -> String) {
        match v {
            Value::String(s) => *s = f(s),
            Value::Array(a) => a.iter_mut().for_each(|x| Self::map_strings(x, f)),
            Value::Object(o) => o.values_mut().for_each(|x| Self::map_strings(x, f)),
            _ => {}
        }
    }

    /// Text as the page sees it: paths under the root (and its /tmp) as /data/… (and /tmp/…).
    fn page_text(&self, bytes: Vec<u8>) -> Vec<u8> {
        let r = self.roots();
        match String::from_utf8(bytes) {
            Ok(text) if text.contains(&r.root_text) => {
                text.replace(&r.tmp_text, "/tmp").replace(&r.root_text, "/data").into_bytes()
            }
            Ok(text) => text.into_bytes(),
            Err(e) => e.into_bytes(),
        }
    }

    fn to_page(&self, mut v: Value) -> Value {
        Self::map_strings(&mut v, &|s| self.page_path(s));
        v
    }

    /// JSON lines from the page with their paths as here (`/data/…` → the root); other text as it is.
    fn lines_to_native(&self, data: Vec<u8>) -> Vec<u8> {
        let Ok(text) = std::str::from_utf8(&data) else { return data };
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let body = line.trim_end_matches('\n');
            match serde_json::from_str::<Value>(body) {
                Ok(v) if v.is_object() => {
                    out.push_str(&self.to_native(v).to_string());
                    if line.ends_with('\n') {
                        out.push('\n');
                    }
                }
                _ => out.push_str(line),
            }
        }
        out.into_bytes()
    }

    fn to_native(&self, mut v: Value) -> Value {
        Self::map_strings(&mut v, &|s| self.native_arg(s));
        v
    }

    fn tell(&self, v: Value) {
        let _ = self.tx.send(v.to_string());
    }
}

async fn hello_http(State(s): State<Shared>) -> Response {
    axum::Json(hello(&s)).into_response()
}

fn hello(s: &Server) -> Value {
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_string()).unwrap_or_else(|_| "this computer".into());
    let memory = std::fs::read_to_string("/proc/meminfo").ok()
        .and_then(|m| m.lines().find(|l| l.starts_with("MemTotal:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()))
        .map(|kb| kb * 1024);
    let available = std::fs::read_to_string("/proc/meminfo").ok()
        .and_then(|m| m.lines().find(|l| l.starts_with("MemAvailable:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()))
        .map(|kb| kb * 1024);
    // The root's free space (df: std has no statvfs).
    let r = s.roots();
    let free = std::process::Command::new("df").args(["-B1", "--output=avail"]).arg(&r.root).output().ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).lines().nth(1)?.trim().parse::<u64>().ok());
    json!({
        "qsmxt": "web", "version": env!("CARGO_PKG_VERSION"), "host": host, "root": r.root_text, "home": std::env::var("HOME").ok(),
        "browse": s.browse.as_ref().map(|b| b.display().to_string()), "recent": browse::recent(), "free_bytes": free, "policy": s.policy.describe(),
        "cpus": std::thread::available_parallelism().map_or(1, |n| n.get()), "memory_bytes": memory, "available_bytes": available,
    })
}

// ─── The WebSocket ───

async fn ws(State(s): State<Shared>, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    // Only the page's own origin (a cross-site page cannot ride on the cookie).
    if let (Some(origin), Some(host)) = (headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()), headers.get(header::HOST).and_then(|v| v.to_str().ok())) {
        let origin_host = origin.split("://").nth(1).unwrap_or(origin);
        let forwarded = headers.get("x-forwarded-host").and_then(|v| v.to_str().ok());
        if origin_host != host && Some(origin_host) != forwarded {
            log::debug!("WebSocket from origin {origin} for host {host}");
        }
    }
    upgrade.on_upgrade(move |socket| session(s, socket))
}

async fn session(s: Shared, socket: WebSocket) {
    s.sessions_open.fetch_add(1, Ordering::Relaxed);
    let (mut out, mut inp) = socket.split();
    let mut events = s.tx.subscribe();
    let (reply_tx, mut reply_rx) = mpsc::unbounded_channel::<String>();
    let sender = tokio::spawn(async move {
        loop {
            tokio::select! {
                Some(r) = reply_rx.recv() => { if out.send(Message::Text(r.into())).await.is_err() { break; } }
                e = events.recv() => match e {
                    Ok(e) => { if out.send(Message::Text(e.into())).await.is_err() { break; } }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                },
            }
        }
    });
    while let Some(Ok(msg)) = inp.next().await {
        let Message::Text(text) = msg else { continue };
        let Ok(req) = serde_json::from_str::<Value>(&text) else { continue };
        // What a terminal and the TUI are sent stays in order and goes at once; everything else
        // (listings, spawning, …) runs beside it, so a slow request never holds up a keystroke.
        let quick = matches!(req.get("op").and_then(Value::as_str), Some("stdin" | "resize" | "page" | "kill"));
        let (s2, tx2) = (s.clone(), reply_tx.clone());
        let work = async move {
            let id = req.get("id").cloned().unwrap_or(Value::Null);
            let reply = match handle(&s2, &req).await {
                Ok(mut v) => {
                    if let Value::Object(o) = &mut v {
                        o.insert("id".into(), id);
                        o.insert("ok".into(), true.into());
                    }
                    v
                }
                Err(e) => json!({ "id": id, "error": e }),
            };
            let _ = tx2.send(reply.to_string());
        };
        if quick {
            work.await;
        } else {
            tokio::spawn(work);
        }
    }
    sender.abort();
    // The last page gone: its TUI and shells end after a while unless a page comes back; runs
    // and jobs go on.
    if s.sessions_open.fetch_sub(1, Ordering::Relaxed) == 1 {
        let s = s.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(60)).await;
            if s.sessions_open.load(Ordering::Relaxed) > 0 {
                return;
            }
            let mut procs = s.procs.lock().unwrap_or_else(|e| e.into_inner());
            for p in procs.values_mut().filter(|p| p.interactive) {
                if let Some(k) = p.kill.as_mut() {
                    let _ = k.kill();
                }
            }
        });
    }
}

fn str_of<'a>(req: &'a Value, key: &str) -> Result<&'a str, String> {
    req.get(key).and_then(Value::as_str).ok_or_else(|| format!("{key}: missing"))
}

fn proc_of(req: &Value) -> Result<u64, String> {
    req.get("proc").and_then(Value::as_u64).ok_or_else(|| "proc: missing".into())
}

async fn handle(s: &Shared, req: &Value) -> Result<Value, String> {
    match str_of(req, "op")? {
        "hello" => Ok(hello(s)),
        "list_dirs" => {
            s.policy.record("page", "list folders", str_of(req, "path")?, "");
            browse::list_dirs(s, str_of(req, "path")?)
        }
        "set_root" => browse::set_root(s, str_of(req, "path")?),
        // The processes still running (a page that reconnected keeps their tabs).
        "procs" => Ok(json!({ "procs": s.procs.lock().unwrap_or_else(|e| e.into_inner()).keys().copied().collect::<Vec<u64>>() })),
        "jobs" => Ok(json!({ "jobs": jobs::list(s) })),
        "spawn" => {
            let args: Vec<&str> = req.get("args").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            s.policy.record("page", "spawn", &args.join(" "), "");
            spawn(s, req).await
        }
        "stdin" => {
            let data = base64::engine::general_purpose::STANDARD.decode(str_of(req, "data")?).map_err(|e| e.to_string())?;
            let mut procs = s.procs.lock().unwrap_or_else(|e| e.into_inner());
            let p = procs.get_mut(&proc_of(req)?).ok_or("no such process")?;
            // A process on pipes talks JSON lines (`qsmxt mask preview`): its paths, as here.
            let data = if p.master.is_none() { s.lines_to_native(data) } else { data };
            if let Some(w) = p.stdin.as_mut() {
                let _ = w.write_all(&data);
                let _ = w.flush();
            }
            Ok(json!({}))
        }
        "resize" => {
            let procs = s.procs.lock().unwrap_or_else(|e| e.into_inner());
            let p = procs.get(&proc_of(req)?).ok_or("no such process")?;
            let size = pty_size(req);
            if let Some(m) = &p.master {
                let _ = m.resize(size);
            }
            Ok(json!({}))
        }
        "kill" => {
            let mut procs = s.procs.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(p) = procs.get_mut(&proc_of(req)?) {
                if let Some(k) = p.kill.as_mut() {
                    let _ = k.kill();
                }
                if let Some(k) = &p.tokio_kill {
                    let _ = k.send(());
                }
            }
            Ok(json!({}))
        }
        "page" => {
            let message = s.to_native(req.get("message").cloned().ok_or("message: missing")?);
            let procs = s.procs.lock().unwrap_or_else(|e| e.into_inner());
            let p = procs.get(&proc_of(req)?).ok_or("no such process")?;
            let link = p.page.as_ref().ok_or("that process has no page link")?;
            link.send(message.to_string()).map_err(|_| "its page link is closed".to_string())?;
            Ok(json!({}))
        }
        "list" => {
            s.policy.record("page", "list", str_of(req, "path")?, if req.get("deep").and_then(Value::as_bool).unwrap_or(false) { "deep" } else { "" });
            let path = s.native(str_of(req, "path")?)?;
            let deep = req.get("deep").and_then(Value::as_bool).unwrap_or(false);
            let s2 = s.clone();
            let entries = tokio::task::spawn_blocking(move || list(&s2, &path, deep)).await.map_err(|e| e.to_string())??;
            Ok(json!({ "entries": entries }))
        }
        "stat" => {
            s.policy.record("page", "stat", str_of(req, "path")?, "");
            let path = s.native(str_of(req, "path")?)?;
            Ok(json!({ "entry": stat(s, &path) }))
        }
        "mkdir" | "rename" | "remove" if s.policy.writable(str_of(req, "path")?).is_err() => {
            s.policy.record("page", "change refused", str_of(req, "path")?, "");
            Err("changing files is off on this server".into())
        }
        "mkdir" => {
            s.policy.record("page", "mkdir", str_of(req, "path")?, "");
            std::fs::create_dir_all(s.native(str_of(req, "path")?)?).map_err(|e| e.to_string())?;
            Ok(json!({}))
        }
        "rename" => {
            std::fs::rename(s.native(str_of(req, "path")?)?, s.native(str_of(req, "to")?)?).map_err(|e| e.to_string())?;
            Ok(json!({}))
        }
        "remove" => {
            s.policy.record("page", "remove", str_of(req, "path")?, "");
            let path = s.native(str_of(req, "path")?)?;
            if path == s.roots().root {
                return Err("the root itself is not removed".into());
            }
            let r = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            r.map_err(|e| e.to_string())?;
            Ok(json!({}))
        }
        op => Err(format!("unknown op {op}")),
    }
}

fn pty_size(req: &Value) -> portable_pty::PtySize {
    let n = |k: &str, d: u64| req.get(k).and_then(Value::as_u64).unwrap_or(d) as u16;
    portable_pty::PtySize { rows: n("rows", 24), cols: n("cols", 80), pixel_width: 0, pixel_height: 0 }
}

/// Starts `qsmxt <args>` (this executable), in a pty or with pipes, with its page link.
async fn spawn(s: &Shared, req: &Value) -> Result<Value, String> {
    let args: Vec<String> = req.get("args").and_then(Value::as_array).ok_or("args: missing")?
        .iter().filter_map(Value::as_str).map(|a| s.native_arg(a)).collect();
    if args.first().is_some_and(|a| a == "web") {
        return Err("qsmxt web does not start itself".into());
    }
    let cwd = req.get("cwd").and_then(Value::as_str).map(|c| s.native(c)).transpose()?.unwrap_or_else(|| s.roots().root);
    let id = s.next.fetch_add(1, Ordering::Relaxed);
    // The page link: a socket for this process.
    let sock_path = s.sockets.path().join(format!("p{id}.sock"));
    let listener = tokio::net::UnixListener::bind(&sock_path).map_err(|e| e.to_string())?;
    let (page_tx, mut page_rx) = mpsc::unbounded_channel::<String>();
    {
        let s = s.clone();
        tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else { return };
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
    }
    // The environment: the page's allowed variables, the page link, a terminal type.
    let mut env: Vec<(String, String)> = vec![("QSMXT_PAGE".into(), sock_path.display().to_string())];
    if let Some(o) = req.get("env").and_then(Value::as_object) {
        for (k, v) in o {
            if matches!(k.as_str(), "QSMXT_PIPELINES_DIR" | "RAYON_NUM_THREADS" | "NO_COLOR") {
                if let Some(v) = v.as_str() {
                    env.push((k.clone(), s.native_arg(v)));
                }
            }
        }
    }
    let pty = req.get("pty").and_then(Value::as_bool).unwrap_or(false);
    // A real login shell: only with --shell full.
    let shell = req.get("shell").and_then(Value::as_bool).unwrap_or(false);
    if shell && s.policy.shell != policy::Shell::Full {
        return Err("a shell is not offered on this server (qsmxt web --shell full)".into());
    }
    // A run goes on without the server (jobs.rs): its files, not a page link, carry it.
    if jobs::is_run(&args) {
        drop(page_tx);
        let _ = std::fs::remove_file(&sock_path);
        return jobs::spawn(s, id, &args, &cwd, &env);
    }
    if pty {
        spawn_pty(s, req, id, &args, &cwd, &env, page_tx)
    } else {
        spawn_pipes(s, id, &args, &cwd, &env, page_tx)
    }
}

/// `spawn` in a terminal (a pty): a real shell with `--shell full`, else `qsmxt <args>`.
fn spawn_pty(s: &Shared, req: &Value, id: u64, args: &[String], cwd: &Path, env: &[(String, String)], page_tx: mpsc::UnboundedSender<String>) -> Result<Value, String> {
    let shell = req.get("shell").and_then(Value::as_bool).unwrap_or(false);
    let system = portable_pty::native_pty_system();
    let pair = system.openpty(pty_size(req)).map_err(|e| e.to_string())?;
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
    let writer: Box<dyn Write + Send> = Box::new(StdChannelWriter(in_tx));
    let pid = child.process_id();
    let killer = child.clone_killer();
    s.procs.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Proc {
        stdin: Some(writer), master: Some(pair.master), kill: Some(killer), pid, page: Some(page_tx), tokio_kill: None,
        interactive: shell || args.first().is_some_and(|a| a == "tui"),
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
    Ok(json!({ "proc": id, "pid": pid }))
}

/// `spawn` with pipes (quiet checks, servers the page talks to line by line).
fn spawn_pipes(s: &Shared, id: u64, args: &[String], cwd: &Path, env: &[(String, String)], page_tx: mpsc::UnboundedSender<String>) -> Result<Value, String> {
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
    s.procs.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Proc {
        stdin: Some(Box::new(ChannelWriter(in_tx))), master: None, kill: None, pid, page: Some(page_tx), tokio_kill: Some(kill_tx),
        interactive: false,
    });
    for (fd, pipe) in [(1, stdout.map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Unpin + Send>)), (2, stderr.map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Unpin + Send>))] {
        let Some(mut pipe) = pipe else { continue };
        let s2 = s.clone();
        tokio::spawn(async move {
            // Whole lines, their paths as the page sees them (a line split between reads waits
            // for its end, up to 64 KiB).
            let mut buf = vec![0u8; 16384];
            let mut held: Vec<u8> = Vec::new();
            let send = |bytes: Vec<u8>| {
                let bytes = s2.page_text(bytes);
                s2.tell(json!({ "op": "output", "proc": id, "fd": fd, "data": base64::engine::general_purpose::STANDARD.encode(&bytes) }));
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
        });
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
    Ok(json!({ "proc": id, "pid": pid }))
}

struct StdChannelWriter(std::sync::mpsc::Sender<Vec<u8>>);

impl Write for StdChannelWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.send(buf.to_vec()).map_err(|_| std::io::Error::other("closed"))?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct ChannelWriter(mpsc::UnboundedSender<Vec<u8>>);

impl Write for ChannelWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.send(buf.to_vec()).map_err(|_| std::io::Error::other("closed"))?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn finished(s: &Server, id: u64, code: i64) {
    s.procs.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    let _ = std::fs::remove_file(s.sockets.path().join(format!("p{id}.sock")));
    s.tell(json!({ "op": "exit", "proc": id, "code": code }));
}

/// Each running process's resident memory, every second.
fn memory(s: Shared) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let pids: Vec<(u64, u32)> = s.procs.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|(id, p)| Some((*id, p.pid?))).collect();
            for (id, pid) in pids {
                let rss = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()
                    .and_then(|t| t.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()));
                if let Some(kb) = rss {
                    s.tell(json!({ "op": "memory", "proc": id, "bytes": kb * 1024 }));
                }
            }
        }
    });
}

/// Changes under the root, told to the pages (debounced: the paths changed in 200 ms).
fn watch(s: Shared) {
    use notify::{RecursiveMode, Watcher};
    let (tx, mut rx) = mpsc::unbounded_channel::<PathBuf>();
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        // Reads are not changes (the server's own reads of a file's first bytes would loop).
        if let Ok(event) = res.as_ref() {
            if matches!(event.kind, notify::EventKind::Access(_)) {
                return;
            }
        }
        if let Ok(event) = res {
            for p in event.paths {
                let _ = tx.send(p);
            }
        }
    });
    let Ok(mut watcher) = watcher else {
        log::warn!("Changes to files under the root are not watched: the page sees them when it asks");
        return;
    };
    let root = s.roots().root;
    if let Err(e) = watcher.watch(&root, RecursiveMode::Recursive) {
        log::warn!("Watching {}: {e}", root.display());
    }
    *s.watcher.lock().unwrap_or_else(|e| e.into_inner()) = Some(watcher);
    tokio::spawn(async move {
        loop {
            let Some(first) = rx.recv().await else { break };
            let mut paths = vec![first];
            tokio::time::sleep(Duration::from_millis(50)).await;
            while let Ok(p) = rx.try_recv() {
                paths.push(p);
            }
            paths.sort();
            paths.dedup();
            let entries: Vec<Value> = paths.iter()
                .filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".upload")))
                .filter_map(|p| {
                    let page = s.page_path(&p.display().to_string());
                    if !(page.starts_with("/data") || page.starts_with("/tmp")) {
                        return None;
                    }
                    if !s.policy.visible(&page) || policy::is_log(p) {
                        return None;
                    }
                    Some(match std::fs::metadata(p) {
                        Ok(m) => entry(&s, p, &m),
                        Err(_) => json!({ "path": page, "gone": true }),
                    })
                }).collect();
            if !entries.is_empty() {
                s.tell(json!({ "op": "changed", "entries": entries }));
            }
        }
    });
}
