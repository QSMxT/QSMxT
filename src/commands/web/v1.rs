//! The page protocol v1 on `qsmxt web`'s WebSocket (`crates/qsmxt-protocol/PROTOCOL.md`):
//! `{"id", "method", "params"}` requests beside the legacy `op` ones, the query methods answered
//! in-process ([`crate::commands::api`]), and v1 notices for a page that said `hello` with
//! `protocol >= 1` ([`notice`] converts what the server tells every page).

use qsmxt_io::results::Root;
use qsmxt_protocol::methods::{Hello, ProcessList, Reply, Request, RequestEnvelope, Response, Spawned};
use qsmxt_protocol::notice::{Entry, Inline, Notice, INLINE_MAX_BYTES};
use qsmxt_protocol::spawn::Spawn;
use qsmxt_protocol::{ApiError, DataPath, ErrorKind, RunEventEnvelope, ServerKind, TuiEvent};

use super::*;

/// The id of a request that could not be read, for its error reply.
fn id_of(text: &str) -> u64 {
    serde_json::from_str::<Value>(text).ok().and_then(|v| v.get("id").and_then(Value::as_u64)).unwrap_or(0)
}

/// Whether a request is v1's (it names a `method`).
pub(super) fn is_v1(req: &Value) -> bool {
    req.get("method").is_some_and(Value::is_string)
}

/// Whether a v1 request is terminal traffic, handled in order and at once.
pub(super) fn quick(req: &Value) -> bool {
    matches!(req.get("method").and_then(Value::as_str), Some("process.stdin" | "process.resize" | "process.page" | "process.kill"))
}

/// Answers one v1 request (the reply's text).
pub(super) async fn answer(s: &Shared, outbox: &Outbox, text: &str) -> String {
    let response = match serde_json::from_str::<RequestEnvelope>(text) {
        Ok(RequestEnvelope { id, request }) => {
            s.policy.record("page", &request.method(), "", "");
            Response::of(id, dispatch(s, outbox, request).await)
        }
        Err(e) => Response::of(id_of(text), Err(ApiError::invalid_params(e.to_string()))),
    };
    serde_json::to_string(&response).unwrap_or_default()
}

fn err(e: String) -> ApiError {
    ApiError::internal(e)
}

/// A data path as the legacy functions take it (`/data/…`).
fn page(p: &DataPath) -> String {
    p.to_page()
}

/// What the legacy op `req` answers, or its error.
async fn legacy(s: &Shared, req: Value) -> Result<Value, ApiError> {
    ws::handle(s, &req).await.map_err(|e| {
        let kind = if e == "no such process" { ErrorKind::NoSuchProcess { proc: req.get("proc").and_then(Value::as_u64).unwrap_or(0) } } else { ErrorKind::Internal };
        ApiError::new(kind, e)
    })
}

async fn dispatch(s: &Shared, outbox: &Outbox, request: Request) -> Result<Reply, ApiError> {
    use Request as R;
    if crate::commands::api::is_query(&request) {
        let s2 = s.clone();
        return tokio::task::spawn_blocking(move || {
            let root = s2.roots().root;
            let inside = |p: &Path| paths::contained(&root, p);
            let alive = |id: &str| jobs::alive_run_ids().iter().any(|r| r == id);
            let ctx = crate::commands::api::Ctx { root: Root(root.clone()), guard: Some(&inside), also_alive: &alive };
            crate::commands::api::query(&ctx, request)
        }).await.map_err(|e| err(e.to_string()))?;
    }
    Ok(match request {
        R::Hello(p) => {
            outbox.v1.store(p.protocol >= 1, Ordering::Relaxed);
            *outbox.inline.lock().unwrap_or_else(|e| e.into_inner()) = p.inline.unwrap_or_default();
            let s2 = s.clone();
            Reply::Hello(tokio::task::spawn_blocking(move || hello(&s2)).await.map_err(|e| err(e.to_string()))?)
        }
        R::ProcessSpawn { spawn, terminal, link } => Reply::ProcessSpawn(spawn_typed(s, spawn, terminal, link).await?),
        R::ProcessStdin { proc, data } => {
            legacy(s, json!({ "op": "stdin", "proc": proc, "data": data })).await?;
            Reply::ProcessStdin
        }
        R::ProcessResize { proc, size } => {
            legacy(s, json!({ "op": "resize", "proc": proc, "cols": size.cols, "rows": size.rows })).await?;
            Reply::ProcessResize
        }
        R::ProcessKill { proc } => {
            legacy(s, json!({ "op": "kill", "proc": proc })).await?;
            Reply::ProcessKill
        }
        R::ProcessPage { proc, mut message } => {
            // Its data paths as the page's, which the legacy op makes the paths here.
            message.map_paths(&|p| DataPath::new(p).map_or_else(|_| p.to_string(), |d| page(&d)));
            legacy(s, json!({ "op": "page", "proc": proc, "message": message })).await?;
            Reply::ProcessPage
        }
        R::ProcessList => {
            let procs = s.procs.lock().unwrap_or_else(|e| e.into_inner()).keys().copied().collect();
            let mut jobs = jobs::list(s);
            for job in jobs.as_array_mut().into_iter().flatten() {
                if let Some(events) = job.get_mut("events").and_then(Value::as_array_mut) {
                    let typed: Vec<Value> = events.iter().filter_map(|e| e.as_str()).filter_map(|e| serde_json::from_str::<Value>(e).ok())
                        .filter_map(|e| run_event(&e)).filter_map(|e| serde_json::to_value(e).ok()).collect();
                    *events = typed;
                }
            }
            Reply::ProcessList(ProcessList { procs, jobs })
        }
        R::FilesList { dir, depth, inline } => {
            let inline = inline.unwrap_or_default();
            let v = legacy(s, json!({ "op": "list", "path": page(&dir), "deep": depth > 1 })).await?;
            let s2 = s.clone();
            let entries = tokio::task::spawn_blocking(move || {
                let mut list = v.get("entries").cloned().unwrap_or_default();
                // NIfTI headers, when asked: read here (a listing has none).
                if inline.nifti_head {
                    for e in list.as_array_mut().into_iter().flatten() {
                        let native = e.get("path").and_then(Value::as_str).and_then(|p| s2.native(p).ok());
                        if let Some(h) = native.as_deref().and_then(files::nifti_head) {
                            e["nifti_head"] = h.into();
                        }
                    }
                }
                entries(Some(&list), &inline)
            }).await.map_err(|e| err(e.to_string()))?;
            Reply::FilesList(qsmxt_protocol::methods::Listing { entries })
        }
        R::FilesStat { path } => {
            let v = legacy(s, json!({ "op": "stat", "path": page(&path) })).await?;
            Reply::FilesStat(v.get("entry").and_then(|e| entry(e, &Inline::default())))
        }
        R::FilesMkdir { path } => {
            legacy(s, json!({ "op": "mkdir", "path": page(&path) })).await?;
            Reply::FilesMkdir
        }
        R::FilesRename { from, to } => {
            legacy(s, json!({ "op": "rename", "path": page(&from), "to": page(&to) })).await?;
            Reply::FilesRename
        }
        R::FilesRemove { path } => {
            legacy(s, json!({ "op": "remove", "path": page(&path) })).await?;
            Reply::FilesRemove
        }
        R::RootListDirs { path } => Reply::RootListDirs(legacy(s, json!({ "op": "list_dirs", "path": path })).await?),
        R::RootSet { path } => Reply::RootSet(legacy(s, json!({ "op": "set_root", "path": path })).await?),
        R::RootGet => Reply::RootGet(json!({ "root_label": s.roots().root_text, "browse": s.browse.as_ref().map(|b| b.display().to_string()) })),
        other => return Err(ApiError::new(ErrorKind::Unsupported { method: other.method() }, format!("{} is not answered here", other.method()))),
    })
}

/// `hello`'s answer.
fn hello(s: &Server) -> Hello {
    let r = s.roots();
    Hello {
        protocol: qsmxt_protocol::PROTOCOL, capabilities: qsmxt_protocol::capabilities(), server: ServerKind::Native,
        version: env!("CARGO_PKG_VERSION").into(), host: sys::hostname(), root_label: r.root_text.clone(),
        cpus: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
        memory_bytes: sys::memory_total(), available_bytes: sys::memory_available(), free_bytes: sys::free_bytes(&r.root),
        policy: s.policy.describe(), browse: s.browse.as_ref().map(|b| b.display().to_string()),
    }
}

/// `process.spawn`: the typed command as the legacy spawn's arguments.
async fn spawn_typed(s: &Shared, spawn: Spawn, terminal: Option<qsmxt_protocol::spawn::TerminalSize>, link: bool) -> Result<Spawned, ApiError> {
    let refused = |what: &str| ApiError::new(ErrorKind::PolicyRefused { what: what.into() }, format!("{what} is not offered on this server"));
    let (args, shell): (Vec<String>, bool) = match spawn {
        Spawn::Tui { dataset } => (std::iter::once("tui".to_string()).chain(dataset.map(|d| page(&d))).collect(), false),
        Spawn::Run(mut run) => {
            if run.keep_both {
                run = keep_both(s, run).await?;
            }
            (run.argv(&|p| Ok(page(p))).map_err(ApiError::invalid_params)?, false)
        }
        Spawn::MaskPreview => (vec!["mask".into(), "preview".into()], false),
        Spawn::Cli { argv } => {
            if !s.policy.is_open() {
                return Err(refused("a qsmxt command line"));
            }
            (argv, false)
        }
        Spawn::Shell => {
            if s.policy.shell != policy::Shell::Full {
                return Err(refused("a shell (qsmxt web --shell full)"));
            }
            (Vec::new(), true)
        }
    };
    let mut req = json!({ "op": "spawn", "args": args, "shell": shell, "link": link, "env": spawn_env(terminal.is_some()) });
    if let Some(t) = terminal {
        req["pty"] = true.into();
        req["cols"] = t.cols.into();
        req["rows"] = t.rows.into();
    }
    let v = legacy(s, req).await?;
    Ok(Spawned { proc: v.get("proc").and_then(Value::as_u64).unwrap_or(0), pid: v.get("pid").and_then(Value::as_u64).map(|p| p as u32) })
}

/// The environment the server gives every v1 process (the page sends none): the saved-pipelines
/// library in the root (`/data/.qsmxt/pipelines`, made the current root's when it starts), and
/// no colour on pipes (a terminal keeps its colours).
pub(super) fn spawn_env(terminal: bool) -> Value {
    let mut env = json!({ "QSMXT_PIPELINES_DIR": "/data/.qsmxt/pipelines" });
    if !terminal {
        env["NO_COLOR"] = "1".into();
    }
    env
}

/// A run asked to keep both: its variant, when it holds other settings, becomes the next free
/// name (`variants.check`).
async fn keep_both(s: &Shared, mut run: qsmxt_protocol::spawn::RunArgs) -> Result<qsmxt_protocol::spawn::RunArgs, ApiError> {
    run.keep_both = false;
    let check = Request::VariantsCheck { run: run.clone() };
    let s2 = s.clone();
    let reply = tokio::task::spawn_blocking(move || {
        let root = s2.roots().root;
        let inside = |p: &Path| paths::contained(&root, p);
        let ctx = crate::commands::api::Ctx { root: Root(root.clone()), guard: Some(&inside), also_alive: &|_| false };
        crate::commands::api::query(&ctx, check)
    }).await.map_err(|e| err(e.to_string()))??;
    if let Reply::VariantsCheck(c) = reply {
        if c.state == qsmxt_protocol::results::VariantCheckState::Differs {
            run.variant = Some(c.next_free.name);
        }
    }
    Ok(run)
}

/// A legacy entry (`path` the page's; its inline `data` and DICOM `head`, and a `nifti_head` when
/// one was read) as v1's, carrying what `inline` asks for.
fn entry(v: &Value, inline: &Inline) -> Option<Entry> {
    let path = DataPath::from_page(v.get("path")?.as_str()?).ok()?;
    let size = v.get("size").and_then(Value::as_u64).unwrap_or(0);
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let data = text("data").filter(|_| size <= u64::from(inline.max_bytes.min(INLINE_MAX_BYTES)));
    let head = if inline.nifti_head { text("nifti_head") } else { None }.or_else(|| if inline.sniff { text("head") } else { None });
    Some(Entry {
        path, kind: v.get("kind").and_then(Value::as_str).unwrap_or("file").into(), size,
        mtime: v.get("mtime").and_then(Value::as_f64).unwrap_or(0.0), gone: v.get("gone").and_then(Value::as_bool).unwrap_or(false),
        data, head,
    })
}

fn entries(v: Option<&Value>, inline: &Inline) -> Vec<Entry> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|e| entry(e, inline)).collect()).unwrap_or_default()
}

/// A page path (`/data/…`) as a data path; other text as it is.
fn data_text(p: &str) -> String {
    DataPath::from_page(p).ok().filter(|_| p.starts_with("/data")).map_or_else(|| p.to_string(), |d| d.to_string())
}

/// A legacy run event (paths the page's) as v1's, if it is one.
fn run_event(e: &Value) -> Option<RunEventEnvelope> {
    let mut e: RunEventEnvelope = serde_json::from_value(e.clone()).ok()?;
    e.map_paths(&data_text);
    Some(e)
}

/// What the server tells every page (`op`), as v1's notice; `None` when v1 has none for it.
pub(super) fn notice(v: &Value, inline: &Inline) -> Option<Notice> {
    let proc = v.get("proc").and_then(Value::as_u64);
    Some(match v.get("op")?.as_str()? {
        "output" => Notice::Output { proc: proc?, fd: v.get("fd").and_then(Value::as_u64).unwrap_or(1) as u8, data: v.get("data")?.as_str()?.into() },
        "event" => {
            let e = v.get("event")?;
            if e.get("event").and_then(Value::as_str).is_some_and(|n| n.starts_with("tui_")) {
                let mut t: TuiEvent = serde_json::from_value(e.clone()).ok()?;
                t.map_paths(&data_text);
                Notice::TuiEvent { proc: proc?, event: t }
            } else {
                Notice::RunEvent { proc, event: run_event(e)? }
            }
        }
        "exit" => Notice::Exit { proc: proc?, code: v.get("code").and_then(Value::as_i64).unwrap_or(-1) },
        "memory" => Notice::Memory { proc: proc?, bytes: v.get("bytes").and_then(Value::as_u64)? },
        "changed" => Notice::Changed { entries: entries(v.get("entries"), inline) },
        "root" => Notice::Root { root_label: v.get("root").and_then(Value::as_str).unwrap_or_default().into() },
        _ => return None,
    })
}

/// A results folder's status files changed (`paths` the watcher saw): its status, to v1 pages.
pub(super) fn status_changed(s: &Shared, paths: &[PathBuf]) {
    let root = s.roots().root;
    let mut folders: Vec<PathBuf> = paths.iter().filter_map(|p| {
        let runs = p.parent()?;
        (runs.ends_with(qsmxt_io::status::DIR)).then(|| runs.parent()?.parent().map(Path::to_path_buf)).flatten()
    }).collect();
    folders.sort();
    folders.dedup();
    let alive = jobs::alive_run_ids();
    for folder in folders {
        let Some(data) = DataPath::under(&root.display().to_string(), &folder.display().to_string()) else { continue };
        let status = qsmxt_io::status::folder_status(&folder, data.clone(), &|id| alive.iter().any(|r| r == id));
        s.tell_v1(&Notice::Status { folder: data, status });
    }
}
