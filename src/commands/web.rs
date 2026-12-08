//! `qsmxt web`: the QSMxT web page served with QSMxT running here, natively (the Jupyter model).
//! One origin: the page's files (`--ui`), one WebSocket (`/api/ws`) for processes, their page links
//! and file operations, and `/api/file` for bytes (ranged GET, PUT). Design:
//! `work/handovers/2026-12-03-qsmxt-web-design.md`. Unix only (Linux, macOS).
//!
//! - **Paths** ([`paths`]). The page works in `/data`; it is `--root` here. `/data/…` in what the
//!   page sends (arguments, page messages, file paths) becomes `<root>/…`, and `<root>/…` in what
//!   goes back (events, notifications) becomes `/data/…`. A path that leads outside `--root`
//!   (through `..` or a symbolic link anywhere on the way) is refused.
//! - **Processes** ([`procs`]). Only this executable's own subcommands (`qsmxt …`), never a shell
//!   unless `--shell full`: in a terminal (a pty) or with pipes (quiet checks). The TUI and other
//!   terminal processes get a Unix socket (`QSMXT_PAGE`) for their page link
//!   ([`qsmxt_io::page`]): `tui_*` and run events come back as `event` messages, and the page's
//!   messages to the TUI go out on it. Runs outlive the server ([`jobs`]).
//! - **Security.** 127.0.0.1 by default; a random token in the printed address (or
//!   `QSMXT_WEB_TOKEN`, `--token-file`), kept as a cookie named for this server after the first
//!   load and checked on every request; with a password, both. The WebSocket refuses other
//!   origins. Access policies other than `open` are refused until the server enforces them for
//!   every operation ([`policy::refuse_unenforced`]).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use base64::Engine as _;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::cli::WebArgs;

mod browse;
mod files;
mod jobs;
mod pages;
mod paths;
mod policy;
mod procs;
mod slices;
mod sys;
mod v1;
mod watch;
mod ws;
#[cfg(test)]
mod tests;

use pages::{auth, embedded, login, open_browser};
use files::{entry, list, read_file, stat, write_file};
use policy::Policy;
use ws::Outbox;

/// A process the page started.
struct Proc {
    stdin: Option<Box<dyn Write + Send>>,
    master: Option<Box<dyn portable_pty::MasterPty + Send>>,
    kill: Option<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
    pid: Option<u32>,
    /// Lines for its page link (the TUI's messages from the page).
    page: Option<mpsc::UnboundedSender<String>>,
    /// The task that waits for its page link and reads it: ended with the process, so a process
    /// that never links leaves no listener behind.
    link: Option<tokio::task::JoinHandle<()>>,
    tokio_kill: Option<mpsc::UnboundedSender<()>>,
    /// The TUI or a shell: it ends when no page has been connected for a while (runs go on).
    interactive: bool,
    /// What it runs, as the page asked (`qsmxt`'s arguments, page paths; empty for a run or a
    /// shell), and whether in a terminal: `process.list` says so, for a page finding it again.
    args: Vec<String>,
    terminal: bool,
    /// The work it does, named ([`browse::work`]): a root change waits for it. `None` for the
    /// page's own TUIs, shells and Mask preview, which end with a root change.
    work: Option<String>,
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

/// Sign-ins in progress: at most two password checks at once (argon2 is slow and takes memory
/// on purpose), each one after a wait that grows with the failures before it.
struct LoginGate {
    checks: tokio::sync::Semaphore,
    failures: AtomicU32,
}

struct Server {
    roots: std::sync::RwLock<Roots>,
    /// Where the page may move its root (`--browse`), if anywhere.
    browse: Option<PathBuf>,
    /// The file watcher and the folders it watches (moved with the root).
    watcher: Mutex<Option<watch::Watching>>,
    token: String,
    /// The token's cookie: named for this server (its port and token), so servers on one host
    /// (cookies ignore ports) or behind one proxy each keep their own.
    cookie: String,
    exe: PathBuf,
    sockets: tempfile::TempDir,
    procs: Mutex<HashMap<u64, Proc>>,
    policy: Policy,
    /// Sessions of people who gave the password (cookie values), with when they signed in.
    sessions: Mutex<HashMap<String, Instant>>,
    login: LoginGate,
    next: AtomicU64,
    /// Each connected page's queue of what the server tells it (output, events, exits, changes).
    outboxes: Mutex<HashMap<u64, Arc<Outbox>>>,
    /// Pages connected now.
    sessions_open: AtomicU64,
}

type Shared = Arc<Server>;

/// How long a password sign-in lasts.
const SESSION_LIFE: Duration = Duration::from_secs(12 * 3600);

pub fn execute(args: WebArgs) -> qsmxt_io::Result<()> {
    let err = |e: String| qsmxt_io::error::QsmxtError::Config(e);
    if args.hash_password {
        let salt = sys::random_bytes(16).map_err(err)?;
        let password = sys::read_secret_line()?;
        println!("{}", policy::hash_with(&salt, &password).map_err(err)?);
        return Ok(());
    }
    policy::refuse_unenforced(&args).map_err(err)?;
    let server = Server::new(&args).map_err(err)?;
    browse::remember(&server.roots().root);
    if server.policy.shell == policy::Shell::Full {
        log::warn!("--shell full: anyone who can open the page gets a shell on this computer as you");
    }
    let loopback = args.bind == "127.0.0.1" || args.bind == "::1" || args.bind == "localhost";
    if !loopback {
        log::warn!("Listening on {}: anyone who can reach it and has the token can run QSMxT as you. Prefer an SSH tunnel to 127.0.0.1", args.bind);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| err(e.to_string()))?;
    runtime.block_on(async move {
        watch::watch(server.clone());
        procs::memory(server.clone());
        jobs::rediscover(&server);
        let app = app(server.clone(), args.ui.as_deref()).map_err(err)?;
        let listener = tokio::net::TcpListener::bind((args.bind.as_str(), args.port)).await
            .map_err(|e| err(format!("{}:{}: {e}", args.bind, args.port)))?;
        let host = if loopback { "127.0.0.1".to_string() } else { args.bind.clone() };
        let url = format!("http://{host}:{}/?token={}", args.port, server.token);
        println!("QSMxT web: {} as /data\n\n    {url}\n", server.roots().root.display());
        if args.ui.is_none() && !pages::has_page() {
            log::warn!("{}", pages::NO_PAGE);
        }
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

/// The access token: `--token-file`, `QSMXT_WEB_TOKEN`, `--token` (visible to every user in
/// `ps`: warned), else a random one.
fn token(args: &WebArgs) -> Result<String, String> {
    let given = if let Some(file) = &args.token_file {
        Some(std::fs::read_to_string(file).map_err(|e| format!("--token-file {}: {e}", file.display()))?.trim().to_string())
    } else if let Some(t) = std::env::var("QSMXT_WEB_TOKEN").ok().filter(|t| !t.trim().is_empty()) {
        Some(t.trim().to_string())
    } else if let Some(t) = &args.token {
        log::warn!("--token is visible to every user of this computer (ps): prefer QSMXT_WEB_TOKEN or --token-file");
        Some(t.clone())
    } else {
        None
    };
    match given {
        Some(t) if t.len() < 16 || t.chars().any(|c| !c.is_ascii_graphic() || matches!(c, ';' | ',' | '&' | '#')) => {
            Err("the token: at least 16 characters, printable, without ; , & or #".into())
        }
        Some(t) => Ok(t),
        None => sys::random_hex(24),
    }
}

impl Server {
    /// The server `args` describe, before it listens.
    fn new(args: &WebArgs) -> Result<Shared, String> {
        let policy = Policy::from_args(args)?;
        let given = args.root.clone().or_else(browse::last_root).unwrap_or_else(|| PathBuf::from("."));
        let root = std::fs::canonicalize(&given).map_err(|e| format!("--root {}: {e}", given.display()))?;
        let browse_base = browse::base(args, &policy, &root)?;
        let token = token(args)?;
        let cookie = {
            use sha2::Digest;
            let hash = sha2::Sha256::digest(token.as_bytes());
            format!("qsmxt_{}_{}", args.port, hash[..4].iter().map(|b| format!("{b:02x}")).collect::<String>())
        };
        let sockets = tempfile::Builder::new().prefix("qsmxt-web-").tempdir().map_err(|e| e.to_string())?;
        Ok(Arc::new(Server {
            roots: std::sync::RwLock::new(Roots::new(root)),
            browse: browse_base,
            watcher: Mutex::new(None),
            token,
            cookie,
            exe: std::env::current_exe().map_err(|e| e.to_string())?,
            sockets,
            procs: Mutex::new(HashMap::new()),
            policy,
            sessions: Mutex::new(HashMap::new()),
            login: LoginGate { checks: tokio::sync::Semaphore::new(2), failures: AtomicU32::new(0) },
            sessions_open: AtomicU64::new(0),
            next: AtomicU64::new(1),
            outboxes: Mutex::new(HashMap::new()),
        }))
    }

    /// The root now (it can change: `--browse`).
    fn roots(&self) -> Roots {
        self.roots.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Tells every page that said `hello` `v` (`op`, its paths the page's), as its v1 notice
    /// ([`v1::notice`]). Output and memory samples are dropped for a page that falls far behind;
    /// exits, events, file changes and replies never are.
    fn tell(&self, v: Value) {
        let droppable = matches!(v.get("op").and_then(Value::as_str), Some("output" | "memory"));
        // Made once for each inlining asked for.
        let mut typed: Vec<(qsmxt_protocol::notice::Inline, Option<String>)> = Vec::new();
        for o in self.outboxes.lock().unwrap_or_else(|e| e.into_inner()).values().filter(|o| o.v1.load(Ordering::Relaxed)) {
            let inline = *o.inline.lock().unwrap_or_else(|e| e.into_inner());
            let i = match typed.iter().position(|(k, _)| *k == inline) {
                Some(i) => i,
                None => {
                    typed.push((inline, v1::notice(&v, &inline).and_then(|n| serde_json::to_string(&n).ok())));
                    typed.len() - 1
                }
            };
            if let Some(t) = &typed[i].1 {
                o.push(t.clone(), droppable);
            }
        }
    }

    /// Whether a v1 page asked for NIfTI headers in its `changed` notices.
    fn wants_nifti_heads(&self) -> bool {
        self.outboxes.lock().unwrap_or_else(|e| e.into_inner()).values()
            .any(|o| o.v1.load(Ordering::Relaxed) && o.inline.lock().unwrap_or_else(|e| e.into_inner()).nifti_head)
    }

    /// Tells every page that said `hello` `notice`.
    fn tell_v1(&self, notice: &qsmxt_protocol::notice::Notice) {
        let Ok(text) = serde_json::to_string(notice) else { return };
        for o in self.outboxes.lock().unwrap_or_else(|e| e.into_inner()).values().filter(|o| o.v1.load(Ordering::Relaxed)) {
            o.push(text.clone(), false);
        }
    }
}

/// The routes, behind the token (and password) check.
fn app(server: Shared, ui: Option<&Path>) -> Result<Router, String> {
    let api = Router::new()
        .route("/api/ws", get(ws::ws))
        .route("/api/file", get(read_file).put(write_file))
        .route("/api/slice", get(slices::slice))
        .route("/api/hello", get(ws::hello_http))
        .route("/api/login", axum::routing::post(login))
        .route("/api/token", axum::routing::post(pages::token_login));
    let api = match ui {
        Some(dir) => {
            let dir = std::fs::canonicalize(dir).map_err(|e| format!("--ui {}: {e}", dir.display()))?;
            api.fallback_service(tower_http::services::ServeDir::new(dir))
        }
        None => api.fallback(embedded),
    };
    Ok(api.layer(middleware::from_fn_with_state(server.clone(), auth))
        .layer(middleware::map_response(security_headers)).with_state(server))
}

/// Every response, the sign-in page's too: never framed by another page (a page on another
/// localhost port is same-site, so the cookie would go with it, and it could trick clicks on the
/// terminal, Run or Delete), and never sniffed into another type (a user's file is served as
/// text or bytes, never as a page of this origin).
async fn security_headers(mut res: Response) -> Response {
    let h = res.headers_mut();
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("SAMEORIGIN"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("frame-ancestors 'self'"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    res
}
