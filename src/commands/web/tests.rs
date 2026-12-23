//! `qsmxt web`'s wiring: the token, cookie and password gate, the WebSocket's origin check, paths
//! kept inside the root (symbolic links included), what listing shows, files the page writes for
//! QSMxT, the jobs registry, page links and the pages' queues. Requests go to the router without
//! a socket.

use axum::http::Method;
use tower::ServiceExt;

use super::*;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

/// `qsmxt web --root <root> --browse none --no-browser --port 8099 --token …`, changed by `more`.
fn args(root: &Path, more: impl FnOnce(&mut WebArgs)) -> WebArgs {
    let mut a = WebArgs {
        root: Some(root.to_path_buf()), browse: Some("none".into()), no_browser: true, port: 8099, bind: "127.0.0.1".into(),
        token: Some(TOKEN.into()), ..Default::default()
    };
    more(&mut a);
    a
}

/// A root with a dataset folder, a folder outside it, and links: out of the root (to a folder,
/// to a file, to nothing) and within it.
struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    outside: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(dir.path()).unwrap();
    let (root, outside) = (base.join("root"), base.join("outside"));
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.json"), r#"{"secret": "outside"}"#).unwrap();
    std::fs::write(root.join("sub").join("in.json"), r#"{"inside": true}"#).unwrap();
    let link = |to: &Path, at: &str| std::os::unix::fs::symlink(to, root.join(at)).unwrap();
    link(&outside, "ln");
    link(&outside.join("secret.json"), "x.json");
    link(&outside.join("nothere"), "broken");
    link(&root.join("sub"), "inner");
    Fixture { _dir: dir, root, outside }
}

fn server(f: &Fixture, more: impl FnOnce(&mut WebArgs)) -> Shared {
    Server::new(&args(&f.root, more)).unwrap()
}

fn request(method: Method, uri: &str, cookie: Option<&str>, body: &str) -> Request {
    let mut r = axum::http::Request::builder().method(method).uri(uri).header(header::HOST, "127.0.0.1:8099");
    if let Some(c) = cookie {
        r = r.header(header::COOKIE, c);
    }
    r.body(Body::from(body.to_string())).unwrap()
}

async fn send(s: &Shared, req: Request) -> Response {
    app(s.clone(), None).unwrap().oneshot(req).await.unwrap()
}

async fn text(r: Response) -> String {
    String::from_utf8_lossy(&axum::body::to_bytes(r.into_body(), 1 << 24).await.unwrap()).to_string()
}

fn token_cookie(s: &Server) -> String {
    format!("{}={TOKEN}", s.cookie)
}

/// Without the token nothing answers; the address's token gives a cookie named for this server
/// (no Path: the folder the page is served at), which then is enough.
#[tokio::test]
async fn the_token_opens_the_page_and_its_cookie_is_this_servers() {
    let f = fixture();
    let s = server(&f, |_| {});
    assert!(s.cookie.starts_with("qsmxt_8099_") && s.cookie.len() == "qsmxt_8099_".len() + 8, "{}", s.cookie);
    assert_eq!(send(&s, request(Method::GET, "/api/hello", None, "")).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(send(&s, request(Method::GET, "/api/hello", Some(&format!("qsmxt_token={TOKEN}")), "")).await.status(), StatusCode::FORBIDDEN);
    let opened = send(&s, request(Method::GET, &format!("/?token={TOKEN}"), None, "")).await;
    assert_eq!(opened.status(), StatusCode::OK);
    let set = opened.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().to_string();
    assert!(set.starts_with(&token_cookie(&s)) && set.contains("HttpOnly") && !set.contains("Path"), "{set}");
    let api = send(&s, request(Method::GET, &format!("/api/hello?token={TOKEN}"), None, "")).await;
    assert_eq!(api.status(), StatusCode::OK);
    assert!(api.headers().get(header::SET_COOKIE).is_none(), "API requests set no cookie");
    let hello: Value = serde_json::from_str(&text(send(&s, request(Method::GET, "/api/hello", Some(&token_cookie(&s)), "")).await).await).unwrap();
    assert_eq!(hello["root"], f.root.display().to_string());
}

/// The page built in, or, in a build without it (web/dist not built), a page saying how to build
/// it.
#[tokio::test]
async fn the_page_or_how_to_build_it() {
    let f = fixture();
    let s = server(&f, |_| {});
    let html = text(send(&s, request(Method::GET, "/", Some(&token_cookie(&s)), "")).await).await;
    if pages::has_page() {
        assert!(html.starts_with("<!doctype html>") && !html.contains("built without"), "{html}");
    } else {
        assert!(html.contains("<code>npm --prefix web ci &amp;&amp; npm --prefix web run build</code>") && html.contains("<code>--ui web/dist</code>"), "{html}");
    }
}

/// Every response, a refusal and the sign-in page too, refuses being framed by another page and
/// type sniffing.
#[tokio::test]
async fn no_response_can_be_framed_or_sniffed() {
    let f = fixture();
    let s = server(&f, |_| {});
    for (uri, cookie) in [("/api/hello", None), ("/", None), ("/api/hello", Some(token_cookie(&s)))] {
        let r = send(&s, request(Method::GET, uri, cookie.as_deref(), "")).await;
        let h = r.headers();
        assert_eq!(h.get(header::X_FRAME_OPTIONS).unwrap(), "SAMEORIGIN", "{uri}");
        assert_eq!(h.get(header::CONTENT_SECURITY_POLICY).unwrap(), "frame-ancestors 'self'", "{uri}");
        assert_eq!(h.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(), "nosniff", "{uri}");
    }
}

/// Without the token a browser gets the token page; a token pasted there is checked as the
/// address's is: a wrong one is refused (no cookie), the right one sets this server's cookie,
/// which then opens the page.
#[tokio::test]
async fn the_token_page_takes_the_token() {
    let f = fixture();
    let s = server(&f, |_| {});
    let page = send(&s, request(Method::GET, "/", None, "")).await;
    assert_eq!(page.status(), StatusCode::FORBIDDEN);
    let html = text(page).await;
    assert!(html.contains("QSMbly needs this server's access token") && html.contains("Paste the access token") && !html.contains("id=pw"), "{html}");
    let give = |t: &str| request(Method::POST, "/api/token", None, &json!({ "token": t }).to_string());
    let wrong = send(&s, give("not-the-token-at-all")).await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    assert!(wrong.headers().get(header::SET_COOKIE).is_none());
    let right = send(&s, give(TOKEN)).await;
    assert_eq!(right.status(), StatusCode::NO_CONTENT);
    let set = right.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
    assert_eq!(set, token_cookie(&s));
    assert_eq!(send(&s, request(Method::GET, "/api/hello", Some(&set), "")).await.status(), StatusCode::OK);
    // With a password, the token page asks for both.
    let hash_file = f.outside.join("hash");
    std::fs::write(&hash_file, policy::hash_with(b"0123456789abcdef", "secret").unwrap()).unwrap();
    let p = server(&f, |a| a.password_file = Some(hash_file.clone()));
    let html = text(send(&p, request(Method::GET, "/", None, "")).await).await;
    assert!(html.contains("id=tk") && html.contains("id=pw"), "{html}");
}

/// With a password, the token and a signed-in session are both needed; a wrong password is
/// refused.
#[tokio::test]
async fn a_password_adds_to_the_token() {
    let f = fixture();
    let hash_file = f.outside.join("hash");
    std::fs::write(&hash_file, policy::hash_with(b"0123456789abcdef", "secret").unwrap()).unwrap();
    let s = server(&f, |a| a.password_file = Some(hash_file.clone()));
    let token = token_cookie(&s);
    assert_eq!(send(&s, request(Method::GET, "/api/hello", Some(&token), "")).await.status(), StatusCode::UNAUTHORIZED);
    let page = text(send(&s, request(Method::GET, "/", Some(&token), "")).await).await;
    assert!(page.contains("sign in") && page.contains("id=pw") && !page.contains("id=tk"), "the sign-in page");
    let login = |cookie: Option<String>, pw: &str| request(Method::POST, "/api/login", cookie.as_deref(), &json!({ "password": pw }).to_string());
    assert_eq!(send(&s, login(None, "secret")).await.status(), StatusCode::FORBIDDEN, "no token, no sign-in");
    assert_eq!(send(&s, login(Some(token.clone()), "guess")).await.status(), StatusCode::UNAUTHORIZED);
    let ok = send(&s, login(Some(token.clone()), "secret")).await;
    assert_eq!(ok.status(), StatusCode::NO_CONTENT);
    let session = ok.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
    assert!(session.starts_with(&format!("{}_session=", s.cookie)), "{session}");
    let both = format!("{token}; {session}");
    assert_eq!(send(&s, request(Method::GET, "/api/hello", Some(&both), "")).await.status(), StatusCode::OK);
    assert_eq!(send(&s, request(Method::GET, "/api/hello", Some(&session), "")).await.status(), StatusCode::FORBIDDEN);
}

/// A WebSocket from another origin is refused before anything else; the page's own (directly or
/// through a proxy) gets as far as the upgrade.
#[tokio::test]
async fn a_websocket_from_another_origin_is_refused() {
    let f = fixture();
    let s = server(&f, |_| {});
    let ws = |origin: Option<&str>, forwarded: Option<&str>| {
        let mut r = request(Method::GET, "/api/ws", Some(&token_cookie(&s)), "");
        if let Some(o) = origin {
            r.headers_mut().insert(header::ORIGIN, HeaderValue::from_str(o).unwrap());
        }
        if let Some(h) = forwarded {
            r.headers_mut().insert("x-forwarded-host", HeaderValue::from_str(h).unwrap());
        }
        r
    };
    assert_eq!(send(&s, ws(Some("http://127.0.0.1:8888"), None)).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(send(&s, ws(Some("https://evil.example"), Some("tail.example"))).await.status(), StatusCode::FORBIDDEN);
    for (origin, forwarded) in [(Some("http://127.0.0.1:8099"), None), (Some("https://tail.example"), Some("tail.example")), (None, None)] {
        assert_ne!(send(&s, ws(origin, forwarded)).await.status(), StatusCode::FORBIDDEN, "{origin:?}");
    }
}

/// Page paths are refused when they lead outside the root: `..`, a link out of it on the way to
/// a new file, a link to a file outside, a broken link.
#[test]
fn page_paths_never_lead_outside_the_root() {
    let f = fixture();
    let s = server(&f, |_| {});
    for bad in ["/data/../outside", "/data/ln", "/data/ln/new.txt", "/data/ln/a/b/new.txt", "/data/x.json", "/data/broken", "/etc/passwd", "/data2"] {
        assert!(s.native(bad).is_err(), "{bad}");
    }
    assert_eq!(s.native("/data/new/deeper.txt").unwrap(), f.root.join("new/deeper.txt"));
    assert_eq!(s.native("/data/inner/in.json").unwrap(), f.root.join("inner/in.json"));
    assert!(s.native("/tmp/plan.toml").unwrap().starts_with(&f.root));
    // The page's /tmp is the data path `.qsmxt/tmp` (PROTOCOL.md §5): the page removes its
    // scratch files by that path.
    assert_eq!(s.native("/data/.qsmxt/tmp/plan.toml").unwrap(), s.native("/tmp/plan.toml").unwrap());
}

/// Writing through a link out of the root writes nothing there; a JSON file the page writes
/// for QSMxT gets the paths here on disk and the page's when read back.
#[tokio::test]
async fn writes_stay_inside_and_get_native_paths() {
    let f = fixture();
    let s = server(&f, |_| {});
    let token = token_cookie(&s);
    for (page, outside) in [("/data/ln/new.txt", "new.txt"), ("/data/broken", "nothere")] {
        let r = send(&s, request(Method::PUT, &format!("/api/file?path={page}"), Some(&token), "x")).await;
        assert_eq!(r.status(), StatusCode::FORBIDDEN, "{page}");
        assert!(!f.outside.join(outside).exists(), "{page}");
    }
    let mapping = r#"{"files": [{"path": "/data/sub/a.nii", "role": "mag"}], "note": "/database"}"#;
    let r = send(&s, request(Method::PUT, "/api/file?path=/data/sub/x.mapping.json", Some(&token), mapping)).await;
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    let on_disk: Value = serde_json::from_slice(&std::fs::read(f.root.join("sub/x.mapping.json")).unwrap()).unwrap();
    assert_eq!(on_disk["files"][0]["path"], f.root.join("sub/a.nii").display().to_string());
    assert_eq!(on_disk["note"], "/database", "only whole /data paths");
    let back: Value = serde_json::from_str(&text(send(&s, request(Method::GET, "/api/file?path=/data/sub/x.mapping.json", Some(&token), "")).await).await).unwrap();
    assert_eq!(back["files"][0]["path"], "/data/sub/a.nii");
    assert!(std::fs::read_dir(f.root.join("sub")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".upload")), "no temporary left");
    let plain = send(&s, request(Method::PUT, "/api/file?path=/data/sub/notes.md", Some(&token), "see /data/sub")).await;
    assert_eq!(plain.status(), StatusCode::NO_CONTENT);
    assert_eq!(std::fs::read_to_string(f.root.join("sub/notes.md")).unwrap(), "see /data/sub", "other files as they come");
}

/// Listing never shows (nor inlines) what a link out of the root points to, and never follows a
/// link down; `stat`, `mkdir`, `rename` (either end) and `remove` through one are refused.
#[tokio::test]
async fn listing_and_changes_stay_inside() {
    let f = fixture();
    let s = server(&f, |_| {});
    let listed = Value::Array(ws::list_entries(&s, "/data", true).await.unwrap());
    let paths: Vec<&str> = listed.as_array().unwrap().iter().filter_map(|e| e["path"].as_str()).collect();
    for hidden in ["/data/ln", "/data/x.json", "/data/broken", "/data/inner/in.json"] {
        assert!(!paths.contains(&hidden), "{hidden} in {paths:?}");
    }
    assert!(paths.contains(&"/data/inner") && paths.contains(&"/data/sub/in.json"), "{paths:?}");
    assert!(!listed.to_string().contains(&base64::engine::general_purpose::STANDARD.encode(r#"{"secret": "outside"}"#)));
    assert!(ws::stat_entry(&s, "/data/x.json").await.is_err());
    for (i, change) in [
        ws::Change::Mkdir("/data/ln/d"),
        ws::Change::Rename("/data/sub/in.json", "/data/ln/moved.json"),
        ws::Change::Rename("/data/ln", "/data/sub/got"),
        ws::Change::Remove("/data/ln"),
    ].into_iter().enumerate() {
        assert!(ws::change(&s, change).is_err(), "change {i}");
    }
    assert!(f.root.join("sub/in.json").exists() && f.outside.join("secret.json").exists());
    assert!(ws::change(&s, ws::Change::Remove("/data/inner")).is_ok(), "a link inside goes");
    assert!(f.root.join("sub/in.json").exists(), "not what it pointed to");
}

/// Text served to the page names the root's files as /data/…, and only whole names.
#[test]
fn served_text_maps_whole_root_names_only() {
    let f = fixture();
    let s = server(&f, |_| {});
    let root = f.root.display().to_string();
    let out = String::from_utf8(s.page_text(format!("{root}/sub {root}2/x {root}").into_bytes())).unwrap();
    assert_eq!(out, format!("/data/sub {root}2/x /data"));
}

/// A run's record keeps its process's start time; a pid with another start time (reused) is not
/// the run, and is never stopped.
#[test]
#[allow(clippy::disallowed_methods)] // tests run natively
fn the_jobs_registry_knows_its_runs_by_pid_and_start_time() {
    let me = std::process::id();
    let job = jobs::Job { pid: me, args: vec!["run".into()], log: "a.log".into(), events: "a.events".into(), started: 1, start: sys::start_time(me) };
    let back: jobs::Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
    assert_eq!(back.start, job.start);
    assert!(jobs::still_running(&back));
    assert!(!jobs::still_running(&jobs::Job { start: Some("1".into()), ..back.clone() }), "another process given its pid");
    assert!(!jobs::still_running(&jobs::Job { start: None, ..back }), "no start time: not stopped");
    let old: jobs::Job = serde_json::from_str(r#"{"pid": 1, "args": [], "log": "l", "events": "e", "started": 0}"#).unwrap();
    assert!(old.start.is_none(), "an older record reads");
}

/// A quiet check on pipes gets no page link (no listener, no socket); a terminal and the TUI do,
/// and it goes with the process. (The process is this test binary, asked for its help.)
#[tokio::test]
async fn only_terminals_and_the_tui_get_a_page_link() {
    let f = fixture();
    let s = server(&f, |_| {});
    let launch = |pty: bool| procs::Launch {
        args: vec!["--help".into()], shell: false, link: false, pty: pty.then(|| procs::pty_size(80, 24)), env: Vec::new(),
    };
    let (id, _) = procs::spawn(&s, &launch(false)).await.unwrap();
    assert!(!s.sockets.path().join(format!("p{id}.sock")).exists(), "no socket for a quiet check");
    let (id, _) = procs::spawn(&s, &launch(true)).await.unwrap();
    assert!(s.sockets.path().join(format!("p{id}.sock")).exists(), "a terminal has its link");
    assert!(s.procs.lock().unwrap().get(&id).is_some_and(|p| p.link.is_some()));
    for _ in 0..100 {
        if !s.procs.lock().unwrap().contains_key(&id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!s.procs.lock().unwrap().contains_key(&id), "ended");
    assert!(!s.sockets.path().join(format!("p{id}.sock")).exists(), "its socket went with it");
}

/// A page that falls behind loses output beyond its backlog, never an exit or a reply.
#[test]
fn a_slow_page_loses_output_never_exits() {
    let o = ws::Outbox::default();
    let big = "x".repeat(20 << 20);
    o.push(big.clone(), true);
    o.push(big, true);
    o.push(r#"{"op":"exit"}"#.into(), false);
    let mut got = Vec::new();
    while let Some(m) = o.try_pop() {
        got.push(m.len());
    }
    assert_eq!(got, vec![20 << 20, r#"{"op":"exit"}"#.len()]);
}

/// The page protocol v1 on the socket: `hello` makes a page a v1 page, a query is answered
/// in-process with data paths, a path through a link out of the root is refused by code.
#[tokio::test]
async fn v1_requests_are_answered_in_process_and_paths_kept_inside() {
    let f = fixture();
    let s = server(&f, |_| {});
    let outbox = Outbox::default();
    let reply: Value = serde_json::from_str(&v1::answer(&s, &outbox, r#"{"id": 1, "method": "hello", "params": {"protocol": 1, "client": "test"}}"#).await).unwrap();
    assert_eq!((reply["ok"].as_bool(), reply["result"]["protocol"].as_u64(), reply["result"]["server"].as_str()), (Some(true), Some(1), Some("native")));
    assert!(outbox.v1.load(Ordering::Relaxed));
    let list: Value = serde_json::from_str(&v1::answer(&s, &outbox, r#"{"id": 2, "method": "results.list", "params": {"dataset": "sub"}}"#).await).unwrap();
    assert_eq!((list["id"].as_u64(), list["result"]["dataset"].as_str()), (Some(2), Some("sub")));
    let out: Value = serde_json::from_str(&v1::answer(&s, &outbox, r#"{"id": 3, "method": "results.list", "params": {"dataset": "ln"}}"#).await).unwrap();
    assert_eq!(out["error"]["code"], "outside_root");
    let bad: Value = serde_json::from_str(&v1::answer(&s, &outbox, r#"{"id": 4, "method": "files.stat", "params": {"path": "../x"}}"#).await).unwrap();
    assert_eq!((bad["id"].as_u64(), bad["error"]["code"].as_str()), (Some(4), Some("invalid_params")));
    let stat: Value = serde_json::from_str(&v1::answer(&s, &outbox, r#"{"id": 5, "method": "files.stat", "params": {"path": "sub/in.json"}}"#).await).unwrap();
    assert_eq!(stat["result"]["path"], "sub/in.json");
    // The old `op` requests are not answered.
    let old: Value = serde_json::from_str(&v1::answer(&s, &outbox, r#"{"id": 6, "op": "list", "path": "/data"}"#).await).unwrap();
    assert_eq!((old["id"].as_u64(), old["error"]["code"].as_str()), (Some(6), Some("invalid_params")));
    let unknown: Value = serde_json::from_str(&v1::answer(&s, &outbox, r#"{"id": 7, "method": "process.stdin", "params": {"proc": 999, "data": ""}}"#).await).unwrap();
    assert_eq!(unknown["error"]["code"], "no_such_process");
}

/// What the server tells every page reaches a page that said `hello` as a typed notice (data
/// paths), and a page that has not, nothing; likewise a status file's change.
#[test]
fn pages_that_said_hello_get_typed_notices_and_others_nothing() {
    let f = fixture();
    let s = server(&f, |_| {});
    let (old, new) = (Arc::new(Outbox::default()), Arc::new(Outbox::default()));
    new.v1.store(true, Ordering::Relaxed);
    s.outboxes.lock().unwrap().insert(1, old.clone());
    s.outboxes.lock().unwrap().insert(2, new.clone());
    s.tell(json!({ "op": "event", "proc": 7, "event": {
        "event": "output", "run_id": "r1", "time": 1.0, "folder": "/data/sub/derivatives/qsmxt", "run": "sub-1_MEGRE",
        "output_dir": "/data/sub/derivatives/qsmxt", "path": "/data/sub/derivatives/qsmxt/x_Chimap.nii", "step": "invert",
        "kind": "chi", "label": "Susceptibility", "units": "ppm", "published": true, "echo": null,
    }}));
    assert!(old.try_pop().is_none());
    let typed: Value = serde_json::from_str(&new.try_pop().unwrap()).unwrap();
    assert_eq!((typed["notice"].as_str(), typed["proc"].as_u64()), (Some("run_event"), Some(7)));
    assert_eq!((typed["event"]["path"].as_str(), typed["event"]["run_id"].as_str()), (Some("sub/derivatives/qsmxt/x_Chimap.nii"), Some("r1")));
    // A status file written in a results folder: its status, to the v1 page only.
    let folder = f.root.join("sub/derivatives/qsmxt");
    let file = qsmxt_io::status::file_path(&folder, "r1");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, serde_json::json!({
        "protocol": 1, "run_id": "r1", "pid": 1, "host": "elsewhere", "started": 0.0, "heartbeat": 0.0, "state": "done",
        "runs": {"sub-1_MEGRE": {"state": "done"}},
    }).to_string()).unwrap();
    v1::status_changed(&s, &[file]);
    let status: Value = serde_json::from_str(&new.try_pop().unwrap()).unwrap();
    assert_eq!((status["notice"].as_str(), status["folder"].as_str(), status["status"]["state"].as_str()), (Some("status"), Some("sub/derivatives/qsmxt"), Some("done")));
    assert!(old.try_pop().is_none());
}

/// Inline bytes only when asked: a listing's small text files and NIfTI headers, and the
/// `changed` notices of a page whose `hello` asked.
#[tokio::test]
async fn v1_entries_carry_bytes_only_when_asked() {
    let f = fixture();
    qsmxt_io::testutils::write_phase(&f.root.join("sub").join("p.nii"));
    let s = server(&f, |_| {});
    let outbox = Outbox::default();
    let ask = |text: &'static str| { let (s, o) = (s.clone(), &outbox); async move { serde_json::from_str::<Value>(&v1::answer(&s, o, text).await).unwrap() } };
    let plain = ask(r#"{"id": 1, "method": "files.list", "params": {"dir": "sub"}}"#).await;
    let entries = plain["result"]["entries"].as_array().unwrap();
    assert!(entries.iter().all(|e| e.get("data").is_none() && e.get("head").is_none()), "{entries:?}");
    let full = ask(r#"{"id": 2, "method": "files.list", "params": {"dir": "sub", "inline": {"max_bytes": 1000, "nifti_head": true}}}"#).await;
    let by = |name: &str| full["result"]["entries"].as_array().unwrap().iter().find(|e| e["path"].as_str().unwrap().ends_with(name)).cloned().unwrap();
    assert!(by("in.json")["data"].is_string());
    let head = base64::engine::general_purpose::STANDARD.decode(by("p.nii")["head"].as_str().unwrap()).unwrap();
    assert_eq!((head.len(), i32::from_le_bytes(head[..4].try_into().unwrap())), (352, 348));
    // A page that asked for bytes in its changes.
    ask(r#"{"id": 3, "method": "hello", "params": {"protocol": 1, "inline": {"max_bytes": 1000}}}"#).await;
    let o = Arc::new(Outbox::default());
    o.v1.store(true, Ordering::Relaxed);
    *o.inline.lock().unwrap() = qsmxt_protocol::notice::Inline { max_bytes: 1000, ..Default::default() };
    s.outboxes.lock().unwrap().insert(9, o.clone());
    s.tell(json!({ "op": "changed", "entries": [{ "path": "/data/sub/in.json", "kind": "file", "size": 16, "mtime": 1, "data": "e30=" }] }));
    let n: Value = serde_json::from_str(&o.try_pop().unwrap()).unwrap();
    assert_eq!(n["entries"][0]["data"], "e30=");
    assert_eq!(outbox.inline.lock().unwrap().max_bytes, 1000);
}

/// A v1 process gets its environment from the server: the library in the root it starts in
/// (the root now, after a move), and no colour on pipes.
#[test]
fn v1_processes_get_the_library_in_the_current_root() {
    let f = fixture();
    let s = server(&f, |_| {});
    let env = |terminal| procs::env_of(&s, &v1::spawn_env(terminal));
    let lib = |e: &[(String, String)]| e.iter().find(|(k, _)| k == "QSMXT_PIPELINES_DIR").map(|(_, v)| PathBuf::from(v));
    assert_eq!(lib(&env(false)), Some(f.root.join(".qsmxt/pipelines")));
    assert!(env(false).iter().any(|(k, v)| k == "NO_COLOR" && v == "1"));
    assert!(!env(true).iter().any(|(k, _)| k == "NO_COLOR"));
    let moved = f.root.join("sub");
    *s.roots.write().unwrap() = Roots::new(moved.clone());
    assert_eq!(lib(&env(true)), Some(moved.join(".qsmxt/pipelines")));
}

/// A root change waits for work (runs, conversions, checks) but not for the page's own TUIs,
/// task TUIs, Mask preview and shells; the refusal names the work.
#[test]
fn a_root_change_waits_for_work_and_names_it() {
    let s = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(browse::work(false, &s(&["run", "/r/ds001/", "--do-qsm"])).as_deref(), Some("a QSMxT run on ds001"));
    assert_eq!(browse::work(false, &s(&["dicom-convert", "/r/dicom", "/r/bids"])).as_deref(), Some("a conversion (qsmxt dicom-convert)"));
    assert_eq!(browse::work(false, &s(&["validate", "/r/ds"])).as_deref(), Some("a check (qsmxt validate)"));
    for own in [&["tui"][..], &["tui", "/r/ds"], &["pipelines", "new", "--tui"], &["nifti-convert", "/r/a", "/r/b", "--tui"], &["mask", "preview"], &[]] {
        assert_eq!(browse::work(false, &s(own)), None, "{own:?}");
    }
    assert_eq!(browse::work(true, &s(&["validate"])), None, "a shell or TUI as started");
    assert_eq!(browse::busy_text(&["a QSMxT run on ds001".into()]), "A QSMxT run on ds001 is going in this folder: wait for it to finish, or stop it first");
    assert!(browse::busy_text(&["a".into(), "b".into()]).starts_with("A, b are going"));
}

fn fake_proc(work: Option<&str>) -> Proc {
    Proc {
        stdin: None, master: None, kill: None, pid: None, page: None, link: None, tokio_kill: None, interactive: work.is_none(), args: Vec::new(),
        terminal: work.is_none(), work: work.map(str::to_string),
    }
}

/// `root.set` is refused (code `busy`) while a run goes on, the root unchanged; with only the
/// page's TUI running it moves, and the TUI is gone (the page starts its own in the new root).
#[test]
fn set_root_is_refused_during_a_run_and_ends_the_pages_tui() {
    let f = fixture();
    let base = f.root.parent().unwrap().to_path_buf();
    let s = server(&f, |a| a.browse = Some(base.display().to_string()));
    s.procs.lock().unwrap().insert(1, fake_proc(None));
    s.procs.lock().unwrap().insert(2, fake_proc(Some("a QSMxT run on ds001")));
    let refused = browse::set_root(&s, &f.outside.display().to_string()).unwrap_err();
    assert_eq!(refused.code(), "busy");
    assert!(refused.message.contains("A QSMxT run on ds001 is going"), "{}", refused.message);
    assert_eq!(s.roots().root, f.root);
    assert_eq!(s.procs.lock().unwrap().len(), 2, "nothing stopped");
    s.procs.lock().unwrap().remove(&2);
    browse::set_root(&s, &f.outside.display().to_string()).unwrap();
    assert_eq!(s.roots().root, f.outside);
    assert!(s.procs.lock().unwrap().is_empty(), "the TUI ended with the change");
}

/// `--browse`: by default the page moves only to folders under the root; `home` widens it to the
/// home folder, a path to that folder, and `none` keeps it in the root.
#[test]
fn browse_defaults_to_the_root_and_home_widens_it() {
    let f = fixture();
    assert_eq!(server(&f, |a| a.browse = None).browse.as_deref(), Some(f.root.as_path()));
    assert_eq!(server(&f, |a| a.browse = Some("none".into())).browse, None);
    let outside = f.outside.display().to_string();
    assert_eq!(server(&f, |a| a.browse = Some(outside)).browse.as_deref(), Some(f.outside.as_path()));
    if let Some(home) = std::env::var_os("HOME").and_then(|h| std::fs::canonicalize(h).ok()) {
        assert_eq!(server(&f, |a| a.browse = Some("home".into())).browse, Some(home));
    }
}

/// The picker warns before a root holding the home folder or network drives; FUSE and network
/// mounts are read from mountinfo (escaped spaces too).
#[test]
fn the_picker_warns_before_the_home_folder_and_network_drives() {
    let info = "36 25 0:32 / /home/a/drive rw - fuse.rclone drive rw\n37 25 8:1 / /home/a/My\\040Disk rw - ext4 /dev/sdb1 rw\n\
                38 25 0:40 / /mnt/nas rw - nfs4 nas:/x rw\n39 25 0:41 / /sys/fs/fuse/connections rw - fusectl fusectl rw\n";
    let mounts = browse::parse_mounts(info);
    assert_eq!(mounts, vec![PathBuf::from("/home/a/drive"), PathBuf::from("/mnt/nas")]);
    let home = Path::new("/home/a");
    let w = browse::warning(home, Some(home), &mounts).unwrap();
    assert!(w.starts_with("This folder includes your whole home folder, including network drives (network drive drive)"), "{w}");
    assert!(browse::warning(Path::new("/home"), Some(home), &[]).unwrap().contains("whole home folder;"));
    assert!(browse::warning(Path::new("/mnt"), Some(home), &mounts).unwrap().contains("network drive nas"));
    assert_eq!(browse::warning(Path::new("/home/a/project"), Some(home), &mounts), None);
    assert_eq!(browse::parse_mounts("40 25 0:5 / /m/a\\040b rw - sshfs x rw\n"), vec![PathBuf::from("/m/a b")]);
}

/// The watcher and deep listings go into the root's folders but not hidden ones (the root's
/// `.qsmxt` excepted).
#[tokio::test]
async fn the_watch_and_listing_skip_hidden_folders() {
    let f = fixture();
    for d in [".git/objects", ".qsmxt/pipelines", "sub/.cache"] {
        std::fs::create_dir_all(f.root.join(d)).unwrap();
    }
    std::fs::write(f.root.join(".git/objects/o.json"), "{}").unwrap();
    std::fs::write(f.root.join(".qsmxt/pipelines/p.toml"), "").unwrap();
    let dirs = watch::folders(&f.root, &f.root);
    assert!(dirs.contains(&f.root.join(".qsmxt/pipelines")) && dirs.contains(&f.root.join("sub")), "{dirs:?}");
    assert!(!dirs.iter().any(|d| d.ends_with(".git") || d.ends_with(".cache") || d.ends_with("ln")), "{dirs:?}");
    let s = server(&f, |_| {});
    let listed = Value::Array(ws::list_entries(&s, "/data", true).await.unwrap()).to_string();
    assert!(listed.contains("/data/.qsmxt/pipelines/p.toml") && listed.contains("/data/.git\"") && !listed.contains("o.json"), "{listed}");
}
