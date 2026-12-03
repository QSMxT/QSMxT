//! `qsmxt web`'s own pages and gate: the built-in page (web/dist, packed by build.rs), the token
//! and password check every request passes, the sign-in page, and opening the browser.

use super::*;

/// Opens `url` in the desktop's browser, quietly (a server without one prints the address only).
pub(super) fn open_browser(url: &str) {
    let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() && cfg!(target_os = "linux") {
        return;
    }
    let _ = std::process::Command::new(opener).arg(url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}

/// The page built in (web/dist, packed by build.rs): path → bytes, read once.
fn pack() -> &'static HashMap<String, Vec<u8>> {
    static PACK: std::sync::OnceLock<HashMap<String, Vec<u8>>> = std::sync::OnceLock::new();
    PACK.get_or_init(|| {
        let mut raw = Vec::new();
        let gz: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/web.pack.gz"));
        let _ = flate2::read::GzDecoder::new(gz).read_to_end(&mut raw);
        let mut out = HashMap::new();
        let mut at = 0usize;
        let take = |at: &mut usize, n: usize| -> Option<&[u8]> {
            let s = raw.get(*at..*at + n)?;
            *at += n;
            Some(s)
        };
        while at < raw.len() {
            let Some(n) = take(&mut at, 4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or_default()) as usize) else { break };
            let Some(name) = take(&mut at, n).map(|b| String::from_utf8_lossy(b).to_string()) else { break };
            let Some(len) = take(&mut at, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or_default()) as usize) else { break };
            let Some(bytes) = take(&mut at, len).map(<[u8]>::to_vec) else { break };
            out.insert(name, bytes);
        }
        out
    })
}

/// A file of the built-in page.
pub(super) async fn embedded(req: Request) -> Response {
    let path = req.uri().path().trim_start_matches('/');
    let path = if path.is_empty() || path.ends_with('/') { format!("{path}index.html") } else { path.to_string() };
    let pack = pack();
    if pack.is_empty() {
        return (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            "<!doctype html><title>QSMxT web</title><p>This qsmxt was built without its web page: build it with <code>npm --prefix web ci &amp;&amp; npm --prefix web run build</code> before <code>cargo build</code>, use a release binary, or give <code>--ui web/dist</code>.").into_response();
    }
    let Some(bytes) = pack.get(&path) else { return StatusCode::NOT_FOUND.into_response() };
    let kind = match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        Some("json") | Some("webmanifest") => "application/json",
        Some("wasm") => "application/wasm",
        Some("woff2") => "font/woff2",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    };
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-cache")], bytes.clone()).into_response()
}

/// The value of cookie `name` in a request.
fn cookie(req: &Request, name: &str) -> Option<String> {
    req.headers().get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(name)?.strip_prefix('=').map(str::to_string))
}

/// A cookie for this server: HttpOnly, SameSite=Strict, and no Path, so the browser keeps it
/// for the folder the page was opened at (the server's own, or the prefix a proxy serves it at).
fn set_cookie(response: &mut Response, name: &str, value: &str) {
    if let Ok(v) = HeaderValue::from_str(&format!("{name}={value}; HttpOnly; SameSite=Strict")) {
        response.headers_mut().append(header::SET_COOKIE, v);
    }
}

/// Every request: the token, as `?token=` (on opening the page, then kept as this server's
/// cookie) or the cookie; with a password, also a signed-in session (the token opens the sign-in
/// page, the password the rest).
pub(super) async fn auth(State(s): State<Shared>, req: Request, next: Next) -> Response {
    let query_token = req.uri().query().and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=")).map(str::to_string));
    let cookie_ok = cookie(&req, &s.cookie).is_some_and(|t| t == s.token);
    let query_ok = query_token.as_deref() == Some(s.token.as_str());
    if !cookie_ok && !query_ok {
        return (StatusCode::FORBIDDEN, "QSMxT web: open the address qsmxt web printed (with its token)").into_response();
    }
    let path = req.uri().path().to_string();
    // The page opened with the token in its address keeps it (API requests do not set it).
    let keep = query_ok && !cookie_ok && !path.starts_with("/api/");
    let mut response = if s.policy.password.is_some() && path != "/api/login" && !signed_in(&s, &req) {
        if path.starts_with("/api/") { (StatusCode::UNAUTHORIZED, "sign in first").into_response() } else { login_page() }
    } else {
        next.run(req).await
    };
    if keep {
        set_cookie(&mut response, &s.cookie, &s.token);
    }
    response
}

/// Whether `req` carries a password session that has not expired.
fn signed_in(s: &Server, req: &Request) -> bool {
    let Some(session) = cookie(req, &format!("{}_session", s.cookie)) else { return false };
    let mut sessions = s.sessions.lock().unwrap_or_else(|e| e.into_inner());
    sessions.retain(|_, at| at.elapsed() < SESSION_LIFE);
    sessions.contains_key(&session)
}

/// The sign-in page (a policy with a password).
fn login_page() -> Response {
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>QSMxT · sign in</title>
<style>body{margin:0;display:grid;place-items:center;min-height:100vh;background:#0f1218;color:#e6e8ec;font:15px system-ui}form{display:grid;gap:10px;padding:24px;border:1px solid #2a303c;border-radius:12px;background:#161a22;min-width:280px}input,button{padding:8px 10px;border-radius:6px;border:1px solid #2a303c;background:#0f1218;color:inherit;font:inherit}button{background:#2a2142;border-color:#9d6bff}p{margin:0;color:#f5c46b;min-height:1.2em}</style>
<form id=f><strong>QSMxT on this server</strong><input id=pw type=password placeholder=Password autofocus><button>Sign in</button><p id=m></p></form>
<script>f.onsubmit=async(e)=>{e.preventDefault();const r=await fetch("api/login",{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({password:pw.value})});if(r.ok)location.href=location.href.replace(/login$/,"");else m.textContent="That password is not right."}</script>"#).into_response()
}

/// Sign in with the password: a session cookie. Two checks at most run at once, off the async
/// workers, each after a wait that grows with the failures before it (a guesser in parallel is
/// slowed as much as one in turn).
pub(super) async fn login(State(s): State<Shared>, body: axum::body::Bytes) -> Response {
    let password = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v.get("password")?.as_str().map(str::to_string)).unwrap_or_default();
    let Some(hash) = s.policy.password.clone() else { return StatusCode::NOT_FOUND.into_response() };
    let Ok(_permit) = s.login.checks.acquire().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response() };
    let failures = s.login.failures.load(Ordering::Relaxed).min(25);
    tokio::time::sleep(Duration::from_millis(200 * u64::from(failures))).await;
    let ok = tokio::task::spawn_blocking(move || policy::password_ok(&hash, &password)).await.unwrap_or(false);
    if !ok {
        s.login.failures.fetch_add(1, Ordering::Relaxed);
        s.policy.record("?", "sign-in refused", "", "");
        return (StatusCode::UNAUTHORIZED, "wrong password").into_response();
    }
    s.login.failures.store(0, Ordering::Relaxed);
    let Ok(session) = sys::random_hex(24) else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    s.sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(session.clone(), Instant::now());
    s.policy.record("password", "signed in", "", "");
    let mut r = StatusCode::NO_CONTENT.into_response();
    set_cookie(&mut r, &format!("{}_session", s.cookie), &session);
    r
}
