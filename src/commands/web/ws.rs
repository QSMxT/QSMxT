//! `qsmxt web`'s WebSocket: one per page, its v1 requests ([`super::v1`]) and what the server
//! tells it, and the process and file operations those requests make.

use std::collections::VecDeque;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use futures_util::SinkExt;

use super::*;

/// How much output (and memory samples) a page that falls behind may have waiting before more
/// is dropped. Everything else waits for it whatever its size.
const OUTPUT_BACKLOG: usize = 32 << 20;

/// What the server has for one page, in order. Output that a page cannot keep up with is
/// dropped; exits, events, file changes and replies to its requests always arrive.
#[derive(Default)]
pub(super) struct Outbox {
    queue: Mutex<(VecDeque<(String, bool)>, usize)>,
    ready: tokio::sync::Notify,
    /// The page said `hello` with protocol 1 or later: it gets notices ([`super::v1`]); before
    /// that, none.
    pub(super) v1: std::sync::atomic::AtomicBool,
    /// What its `changed` notices carry of each file (v1's `hello`).
    pub(super) inline: Mutex<qsmxt_protocol::notice::Inline>,
}

impl Outbox {
    pub(super) fn push(&self, text: String, droppable: bool) {
        {
            let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            if droppable {
                if q.1 + text.len() > OUTPUT_BACKLOG {
                    return;
                }
                q.1 += text.len();
            }
            q.0.push_back((text, droppable));
        }
        self.ready.notify_one();
    }

    pub(super) fn try_pop(&self) -> Option<String> {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let (text, droppable) = q.0.pop_front()?;
        if droppable {
            q.1 -= text.len();
        }
        Some(text)
    }

    /// The next message, waiting for one.
    async fn next(&self) -> String {
        loop {
            if let Some(t) = self.try_pop() {
                return t;
            }
            self.ready.notified().await;
        }
    }
}

pub(super) async fn hello_http(State(s): State<Shared>) -> Response {
    let s2 = s.clone();
    match tokio::task::spawn_blocking(move || hello(&s2)).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn hello(s: &Server) -> Value {
    let r = s.roots();
    json!({
        "qsmxt": "web", "version": env!("CARGO_PKG_VERSION"), "host": sys::hostname(), "root": r.root_text, "home": std::env::var("HOME").ok(),
        "browse": s.browse.as_ref().map(|b| b.display().to_string()), "recent": browse::recent(), "free_bytes": sys::free_bytes(&r.root), "policy": s.policy.describe(),
        "cpus": std::thread::available_parallelism().map_or(1, |n| n.get()), "memory_bytes": sys::memory_total(), "available_bytes": sys::memory_available(),
    })
}

/// Whether a WebSocket's `Origin` is the page's own: its host is the one asked for (`Host`), or
/// the one a reverse proxy in front was asked for (`X-Forwarded-Host`; a browser page cannot set
/// that header on a WebSocket, so it cannot claim it). No `Origin` (not a browser): the token
/// alone decides.
pub(super) fn same_origin(headers: &HeaderMap) -> bool {
    let get = |h: &str| headers.get(h).and_then(|v| v.to_str().ok());
    let Some(origin) = get(header::ORIGIN.as_str()) else { return true };
    let origin_host = origin.split_once("://").map_or(origin, |(_, h)| h).trim_end_matches('/');
    get(header::HOST.as_str()) == Some(origin_host) || get("x-forwarded-host").is_some_and(|f| f.split(',').any(|h| h.trim() == origin_host))
}

pub(super) async fn ws(State(s): State<Shared>, headers: HeaderMap, upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>) -> Response {
    // Only the page's own origin: another page in the same browser (another port on this
    // computer is the same site, so the cookie goes with it) is refused.
    if !same_origin(&headers) {
        log::warn!("A WebSocket from another origin ({}) refused", headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or("?"));
        return (StatusCode::FORBIDDEN, "not from this server's page").into_response();
    }
    match upgrade {
        Ok(upgrade) => upgrade.on_upgrade(move |socket| session(s, socket)),
        Err(e) => e.into_response(),
    }
}

async fn session(s: Shared, socket: WebSocket) {
    s.sessions_open.fetch_add(1, Ordering::Relaxed);
    let me = s.next.fetch_add(1, Ordering::Relaxed);
    let outbox = Arc::new(Outbox::default());
    s.outboxes.lock().unwrap_or_else(|e| e.into_inner()).insert(me, outbox.clone());
    let (mut out, mut inp) = socket.split();
    let sender = {
        let outbox = outbox.clone();
        tokio::spawn(async move {
            loop {
                let m = outbox.next().await;
                if out.send(Message::Text(m.into())).await.is_err() {
                    break;
                }
            }
        })
    };
    while let Some(Ok(msg)) = inp.next().await {
        let Message::Text(text) = msg else { continue };
        let Ok(req) = serde_json::from_str::<Value>(&text) else { continue };
        // What a terminal and the TUI are sent stays in order and goes at once; everything else
        // (listings, spawning, …) runs beside it, so a slow request never holds up a keystroke.
        let quick = v1::quick(&req);
        let (s2, outbox) = (s.clone(), outbox.clone());
        let work = async move {
            let reply = v1::answer(&s2, &outbox, &text).await;
            outbox.push(reply, false);
        };
        if quick { work.await } else { drop(tokio::spawn(work)) }
    }
    sender.abort();
    s.outboxes.lock().unwrap_or_else(|e| e.into_inner()).remove(&me);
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

/// A process the page names that is not running.
pub(super) const NO_SUCH_PROCESS: &str = "no such process";

/// `process.stdin`: `data` (base64) to process `proc`.
pub(super) fn stdin(s: &Server, proc: u64, data: &str) -> Result<(), String> {
    let data = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
    let mut procs = s.procs.lock().unwrap_or_else(|e| e.into_inner());
    let p = procs.get_mut(&proc).ok_or(NO_SUCH_PROCESS)?;
    // A process on pipes talks JSON lines (`qsmxt mask preview`): its paths, as here.
    let data = if p.master.is_none() { s.lines_to_native(data) } else { data };
    if let Some(w) = p.stdin.as_mut() {
        let _ = w.write_all(&data);
        let _ = w.flush();
    }
    Ok(())
}

/// `process.resize`: process `proc`'s terminal, if it has one.
pub(super) fn resize(s: &Server, proc: u64, cols: u16, rows: u16) -> Result<(), String> {
    let procs = s.procs.lock().unwrap_or_else(|e| e.into_inner());
    let p = procs.get(&proc).ok_or(NO_SUCH_PROCESS)?;
    if let Some(m) = &p.master {
        let _ = m.resize(procs::pty_size(cols, rows));
    }
    Ok(())
}

/// `process.kill`: process `proc`, if it is running.
pub(super) fn kill(s: &Server, proc: u64) {
    let mut procs = s.procs.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = procs.get_mut(&proc) {
        if let Some(k) = p.kill.as_mut() {
            let _ = k.kill();
        }
        if let Some(k) = &p.tokio_kill {
            let _ = k.send(());
        }
    }
}

/// `process.page`: `message` (its paths the page's) down process `proc`'s page link.
pub(super) fn page_message(s: &Server, proc: u64, message: Value) -> Result<(), String> {
    let message = s.to_native(message);
    let procs = s.procs.lock().unwrap_or_else(|e| e.into_inner());
    let p = procs.get(&proc).ok_or(NO_SUCH_PROCESS)?;
    let link = p.page.as_ref().ok_or("that process has no page link")?;
    link.send(message.to_string()).map_err(|_| "its page link is closed".to_string())
}

/// `files.list`: the entries under `page` (a folder; everything under it when `deep`).
pub(super) async fn list_entries(s: &Shared, page: &str, deep: bool) -> Result<Vec<Value>, String> {
    s.policy.record("page", "list", page, if deep { "deep" } else { "" });
    let path = s.native(page)?;
    let s2 = s.clone();
    tokio::task::spawn_blocking(move || list(&s2, &path, deep)).await.map_err(|e| e.to_string())?
}

/// `files.stat`: `page`'s entry (null when it is not shown).
pub(super) async fn stat_entry(s: &Shared, page: &str) -> Result<Value, String> {
    s.policy.record("page", "stat", page, "");
    let path = s.native(page)?;
    if s.policy.readable(page, false).is_err() || s.policy.is_log(&path) {
        return Ok(Value::Null);
    }
    let s2 = s.clone();
    tokio::task::spawn_blocking(move || stat(&s2, &path)).await.map_err(|e| e.to_string())
}

/// A change to the files.
pub(super) enum Change<'a> {
    Mkdir(&'a str),
    Rename(&'a str, &'a str),
    Remove(&'a str),
}

/// `files.mkdir`, `files.rename` (both its ends) and `files.remove`: each path inside the root,
/// writable under the policy, never the access log.
pub(super) fn change(s: &Shared, change: Change) -> Result<(), String> {
    let (op, pages) = match change {
        Change::Mkdir(p) => ("mkdir", vec![p]),
        Change::Rename(from, to) => ("rename", vec![from, to]),
        Change::Remove(p) => ("remove", vec![p]),
    };
    let mut paths = Vec::new();
    for page in &pages {
        let path = s.native(page)?;
        if s.policy.writable(page).is_err() || s.policy.is_log(&path) {
            s.policy.record("page", "change refused", page, op);
            return Err("changing files is off on this server".into());
        }
        paths.push(path);
    }
    s.policy.record("page", op, &pages.join(" → "), "");
    match op {
        "mkdir" => std::fs::create_dir_all(&paths[0]).map_err(|e| e.to_string())?,
        "rename" => std::fs::rename(&paths[0], &paths[1]).map_err(|e| e.to_string())?,
        _ => {
            let path = &paths[0];
            if *path == s.roots().root {
                return Err("the root itself is not removed".into());
            }
            // A link goes, never what it points to.
            let link = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
            let r = if path.is_dir() && !link { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
            r.map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
