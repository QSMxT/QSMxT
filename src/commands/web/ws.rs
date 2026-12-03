//! `qsmxt web`'s WebSocket: one per page, its requests (`op`) and what the server tells it.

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
    /// The page said `hello` with protocol 1 or later: it gets v1 notices ([`super::v1`]).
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

pub(super) fn hello(s: &Server) -> Value {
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
        if v1::is_v1(&req) {
            let quick = v1::quick(&req);
            let (s2, outbox) = (s.clone(), outbox.clone());
            let work = async move {
                let reply = v1::answer(&s2, &outbox, &text).await;
                outbox.push(reply, false);
            };
            if quick { work.await } else { drop(tokio::spawn(work)) }
            continue;
        }
        let quick = matches!(req.get("op").and_then(Value::as_str), Some("stdin" | "resize" | "page" | "kill"));
        let (s2, outbox) = (s.clone(), outbox.clone());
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
            outbox.push(reply.to_string(), false);
        };
        if quick {
            work.await;
        } else {
            tokio::spawn(work);
        }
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

fn str_of<'a>(req: &'a Value, key: &str) -> Result<&'a str, String> {
    req.get(key).and_then(Value::as_str).ok_or_else(|| format!("{key}: missing"))
}

fn proc_of(req: &Value) -> Result<u64, String> {
    req.get("proc").and_then(Value::as_u64).ok_or_else(|| "proc: missing".into())
}

/// A legacy (`op`) request. Deprecated: the page protocol v1 ([`super::v1`]) replaces these, and
/// they go once the page no longer sends them. v1's process, file and root methods call them.
pub(super) async fn handle(s: &Shared, req: &Value) -> Result<Value, String> {
    match str_of(req, "op")? {
        "hello" => {
            let s2 = s.clone();
            tokio::task::spawn_blocking(move || hello(&s2)).await.map_err(|e| e.to_string())
        }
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
            procs::spawn(s, req).await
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
            if let Some(m) = &p.master {
                let _ = m.resize(procs::pty_size(req));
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
            let deep = req.get("deep").and_then(Value::as_bool).unwrap_or(false);
            s.policy.record("page", "list", str_of(req, "path")?, if deep { "deep" } else { "" });
            let path = s.native(str_of(req, "path")?)?;
            let s2 = s.clone();
            let entries = tokio::task::spawn_blocking(move || list(&s2, &path, deep)).await.map_err(|e| e.to_string())??;
            Ok(json!({ "entries": entries }))
        }
        "stat" => {
            let page = str_of(req, "path")?;
            s.policy.record("page", "stat", page, "");
            let path = s.native(page)?;
            if s.policy.readable(page, false).is_err() || s.policy.is_log(&path) {
                return Ok(json!({ "entry": Value::Null }));
            }
            let s2 = s.clone();
            Ok(json!({ "entry": tokio::task::spawn_blocking(move || stat(&s2, &path)).await.map_err(|e| e.to_string())? }))
        }
        "mkdir" | "rename" | "remove" => change(s, req),
        op => Err(format!("unknown op {op}")),
    }
}

/// `mkdir`, `rename` (both its ends) and `remove`: each path inside the root, writable under the
/// policy, never the access log.
fn change(s: &Shared, req: &Value) -> Result<Value, String> {
    let op = str_of(req, "op")?;
    let mut pages = vec![str_of(req, "path")?];
    if op == "rename" {
        pages.push(str_of(req, "to")?);
    }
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
    Ok(json!({}))
}
