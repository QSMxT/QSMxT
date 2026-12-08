//! `qsmxt web`'s own pages and gate: the built-in page (web/dist, packed by build.rs), the token
//! and password check every request passes, the token and sign-in page, and opening the browser.

use super::*;

/// Opens `url` in the desktop's browser, quietly (a server without one prints the address only).
pub(super) fn open_browser(url: &str) {
    let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() && cfg!(target_os = "linux") {
        return;
    }
    let _ = std::process::Command::new(opener).arg(url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}

/// A file of the built-in page: its compressed bytes and, once a request asked for it, the file.
type Packed = (&'static [u8], std::sync::OnceLock<Vec<u8>>);

/// The page built in (web/dist, packed by build.rs): path → [`Packed`]. Reading the index
/// decompresses nothing, so the server answers its first request without first unpacking the
/// whole page.
fn pack() -> &'static HashMap<String, Packed> {
    static PACK: std::sync::OnceLock<HashMap<String, Packed>> = std::sync::OnceLock::new();
    PACK.get_or_init(|| {
        let raw: &'static [u8] = include_bytes!(concat!(env!("OUT_DIR"), "/web.pack"));
        let mut out = HashMap::new();
        let mut at = 0usize;
        let take = |at: &mut usize, n: usize| -> Option<&'static [u8]> {
            let s = raw.get(*at..at.checked_add(n)?)?;
            *at += n;
            Some(s)
        };
        while at < raw.len() {
            let Some(n) = take(&mut at, 4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or_default()) as usize) else { break };
            let Some(name) = take(&mut at, n).map(|b| String::from_utf8_lossy(b).to_string()) else { break };
            let Some(len) = take(&mut at, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or_default()) as usize) else { break };
            let Some(gz) = take(&mut at, len) else { break };
            out.insert(name, (gz, std::sync::OnceLock::new()));
        }
        out
    })
}

/// The built-in page's file `path`, decompressed the first time it is asked for.
fn packed_file(path: &str) -> Option<&'static Vec<u8>> {
    let (gz, file) = pack().get(path)?;
    Some(file.get_or_init(|| {
        let mut bytes = Vec::new();
        let _ = flate2::read::GzDecoder::new(*gz).read_to_end(&mut bytes);
        bytes
    }))
}

/// Whether this binary has its page built in: web/dist is not committed, so a `cargo build` of a
/// checkout where the page was never built (and `cargo install --git`) has none.
pub(super) fn has_page() -> bool {
    !pack().is_empty()
}

/// What a binary without its page says, in the terminal and as the page.
pub(super) const NO_PAGE: &str = "This qsmxt was built without its web page (web/dist is not in git). In the QSMxT checkout, build the page with `npm --prefix web ci && npm --prefix web run build` (Node 22) and then `cargo build` again, give `--ui web/dist`, or use a release binary, which has it built in.";

/// A file of the built-in page.
pub(super) async fn embedded(req: Request) -> Response {
    let path = req.uri().path().trim_start_matches('/');
    let path = if path.is_empty() || path.ends_with('/') { format!("{path}index.html") } else { path.to_string() };
    if !has_page() {
        // The message's `quoted` parts as <code>.
        let html: String = NO_PAGE.split('`').enumerate()
            .map(|(i, part)| { let part = part.replace('&', "&amp;"); if i % 2 == 1 { format!("<code>{part}</code>") } else { part } })
            .collect();
        return (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            format!("<!doctype html><title>QSMxT web</title><p>{html}")).into_response();
    }
    let Some(bytes) = packed_file(&path) else { return StatusCode::NOT_FOUND.into_response() };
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

/// Whether `given` is the token (in time that does not depend on where they differ).
fn token_is(s: &Server, given: &str) -> bool {
    given.len() == s.token.len() && given.bytes().zip(s.token.bytes()).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0
}

/// One guess at a secret (the token or the password), `right` checking it off the async workers:
/// two checks at most at once, each after a wait that grows with the failures before it (a
/// guesser in parallel is slowed as much as one in turn). `None`: no check could be made.
async fn guess(s: &Server, right: impl FnOnce() -> bool + Send + 'static) -> Option<bool> {
    let _permit = s.login.checks.acquire().await.ok()?;
    let failures = s.login.failures.load(Ordering::Relaxed).min(25);
    tokio::time::sleep(Duration::from_millis(200 * u64::from(failures))).await;
    let ok = tokio::task::spawn_blocking(right).await.unwrap_or(false);
    if ok {
        s.login.failures.store(0, Ordering::Relaxed);
    } else {
        s.login.failures.fetch_add(1, Ordering::Relaxed);
    }
    Some(ok)
}

/// Every request: the token, as `?token=` (on opening the page, then kept as this server's
/// cookie), the cookie, or given on the token page (`/api/token`); with a password, also a
/// signed-in session (the token opens the sign-in page, the password the rest).
pub(super) async fn auth(State(s): State<Shared>, req: Request, next: Next) -> Response {
    let query_token = req.uri().query().and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=")).map(str::to_string));
    let cookie_ok = cookie(&req, &s.cookie).is_some_and(|t| token_is(&s, &t));
    let path = req.uri().path().to_string();
    let query_ok = match query_token {
        Some(t) if !cookie_ok => {
            let s2 = s.clone();
            guess(&s, move || token_is(&s2, &t)).await == Some(true)
        }
        _ => false,
    };
    if !cookie_ok && !query_ok {
        if path == "/api/token" {
            return next.run(req).await;
        }
        if path.starts_with("/api/") {
            return (StatusCode::FORBIDDEN, "QSMxT web: open the address qsmxt web printed (with its token)").into_response();
        }
        return gate_page(StatusCode::FORBIDDEN, true, s.policy.password.is_some());
    }
    // The page opened with the token in its address keeps it (API requests do not set it).
    let keep = query_ok && !cookie_ok && !path.starts_with("/api/");
    let mut response = if s.policy.password.is_some() && path != "/api/login" && !signed_in(&s, &req) {
        if path.starts_with("/api/") { (StatusCode::UNAUTHORIZED, "sign in first").into_response() } else { gate_page(StatusCode::OK, false, true) }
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

/// The page a browser gets before it may see the page (QSMbly): the access token (`token`) when it has none,
/// and the password (`password`) when the server has one, in one form. Self-contained: nothing
/// else is served before it.
fn gate_page(status: StatusCode, token: bool, password: bool) -> Response {
    let logo = include_str!("../../../web/public/brand/qsmbly.svg");
    let (heading, explain) = if token {
        ("QSMbly needs this server's access token",
         "It is in the address <code>qsmxt web</code> printed when it started (after <code>?token=</code>), or in the file given to its <code>--token-file</code>.")
    } else {
        ("Sign in to QSMbly", "This server also asks for its password.")
    };
    let token_field = if token { r#"<label>Paste the access token<input id=tk autocomplete=off spellcheck=false autofocus required></label>"# } else { "" };
    let password_field = if password {
        format!(r#"<label>Password<input id=pw type=password autocomplete=current-password required{}></label>"#, if token { "" } else { " autofocus" })
    } else {
        String::new()
    };
    let html = format!(r#"<!doctype html><html lang=en><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>QSMbly · sign in</title>
<style>:root{{color-scheme:dark}}body{{margin:0;display:grid;place-items:center;min-height:100vh;background:#111318;color:#e6e8ec;font:14px/1.45 system-ui,-apple-system,"Segoe UI",sans-serif}}
form{{display:grid;gap:12px;padding:24px;margin:16px;border:1px solid #2c313b;border-radius:12px;background:#1a1d24;width:min(420px,100%);box-sizing:border-box}}
.brand{{display:flex;align-items:center;gap:8px;font-weight:600}}.brand svg{{width:24px;height:24px}}h1{{margin:0;font-size:17px}}p{{margin:0;color:#9aa1ad}}
code{{font:12px ui-monospace,SFMono-Regular,Menlo,monospace;color:#e6e8ec}}label{{display:grid;gap:4px;color:#9aa1ad}}
input,button{{padding:8px 10px;border-radius:6px;border:1px solid #2c313b;background:#111318;color:#e6e8ec;font:inherit}}input:focus{{outline:none;border-color:#3b82f6}}
button{{background:#3b82f6;border-color:#3b82f6;color:#fff;font-weight:600;cursor:pointer}}button:hover{{background:#2563eb}}#m{{color:#ff6b6b;min-height:1.2em}}</style>
<form id=f><div class=brand>{logo} QSMbly</div><h1>{heading}</h1><p>{explain}</p>{token_field}{password_field}<button>Sign in</button><p id=m role=status></p></form>
<script>
const post=(u,b)=>fetch(u,{{method:"POST",headers:{{"content-type":"application/json"}},body:JSON.stringify(b)}});
f.onsubmit=async(e)=>{{e.preventDefault();m.textContent="";
if(window.tk){{const r=await post("api/token",{{token:tk.value.trim()}});if(!r.ok){{m.textContent="That is not this server's access token.";return}}}}
if(window.pw){{const r=await post("api/login",{{password:pw.value}});if(!r.ok){{m.textContent="That password is not right.";return}}}}
location.replace(location.pathname.replace(/login$/,""))}}
</script>"#);
    (status, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response()
}

/// The token page's sign-in (`{"token"}`): checked as `?token=` is (rate-limited, [`guess`]);
/// when right, this server's cookie.
pub(super) async fn token_login(State(s): State<Shared>, body: axum::body::Bytes) -> Response {
    let given = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v.get("token")?.as_str().map(str::to_string)).unwrap_or_default();
    let s2 = s.clone();
    match guess(&s, move || token_is(&s2, &given)).await {
        None => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Some(false) => {
            s.policy.record("?", "token refused", "", "");
            (StatusCode::UNAUTHORIZED, "not this server's access token").into_response()
        }
        Some(true) => {
            let mut r = StatusCode::NO_CONTENT.into_response();
            set_cookie(&mut r, &s.cookie, &s.token);
            r
        }
    }
}

/// Sign in with the password: a session cookie. Rate-limited as the token is ([`guess`]).
pub(super) async fn login(State(s): State<Shared>, body: axum::body::Bytes) -> Response {
    let password = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v.get("password")?.as_str().map(str::to_string)).unwrap_or_default();
    let Some(hash) = s.policy.password.clone() else { return StatusCode::NOT_FOUND.into_response() };
    match guess(&s, move || policy::password_ok(&hash, &password)).await {
        None => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Some(false) => {
            s.policy.record("?", "sign-in refused", "", "");
            return (StatusCode::UNAUTHORIZED, "wrong password").into_response();
        }
        Some(true) => {}
    }
    let Ok(session) = sys::random_hex(24) else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    s.sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(session.clone(), Instant::now());
    s.policy.record("password", "signed in", "", "");
    let mut r = StatusCode::NO_CONTENT.into_response();
    set_cookie(&mut r, &format!("{}_session", s.cookie), &session);
    r
}
