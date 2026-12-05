//! `qsmxt web`'s files: bytes over HTTP (ranged GET, PUT) and the entries the page lists, as
//! the server's policy lets the page see them.

use super::*;

// ─── Files over HTTP ───

#[derive(serde::Deserialize)]
pub(super) struct FileQuery {
    path: String,
    /// Read to be saved (a download), not shown.
    #[serde(default)]
    download: bool,
}

pub(super) async fn read_file(State(s): State<Shared>, Query(q): Query<FileQuery>, headers: HeaderMap) -> Response {
    let path = match s.native(&q.path) {
        Ok(p) => p,
        Err(e) => return (StatusCode::FORBIDDEN, e).into_response(),
    };
    if let Err(e) = s.policy.readable(&q.path, q.download).and(if s.policy.is_log(&path) { Err("not served") } else { Ok(()) }) {
        s.policy.record("page", "read refused", &q.path, e);
        return (StatusCode::FORBIDDEN, e).into_response();
    }
    s.policy.record("page", if q.download { "download" } else { "read" }, &q.path, "");
    // A sidecar with identifiers hidden: filtered whole.
    // A text file QSMxT wrote (run states, records, tables) names files by their paths here: the
    // page's are /data/…, so it gets them so.
    if is_text(&q.path) {
        let Ok(bytes) = tokio::fs::read(&path).await else { return (StatusCode::NOT_FOUND, "no such file").into_response() };
        return ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], s.page_text(s.policy.filter(&q.path, bytes))).into_response();
    }
    let Ok(mut file) = tokio::fs::File::open(&path).await else { return (StatusCode::NOT_FOUND, "no such file").into_response() };
    let size = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| r.split_once('-')).and_then(|(a, b)| {
            let start: u64 = a.parse().ok()?;
            let end: u64 = if b.is_empty() { size.saturating_sub(1) } else { b.parse::<u64>().ok()?.min(size.saturating_sub(1)) };
            (start <= end && start < size).then_some((start, end))
        });
    let (start, end, status) = match range {
        Some((a, b)) => (a, b, StatusCode::PARTIAL_CONTENT),
        None => (0, size.saturating_sub(1), StatusCode::OK),
    };
    let len = if size == 0 { 0 } else { end - start + 1 };
    if tokio::io::AsyncSeekExt::seek(&mut file, std::io::SeekFrom::Start(start)).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let stream = tokio_util_stream(file.take(len));
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    let h = response.headers_mut();
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    if status == StatusCode::PARTIAL_CONTENT {
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")) {
            h.insert(header::CONTENT_RANGE, v);
        }
    }
    response
}

/// An async reader as a stream of byte chunks.
fn tokio_util_stream<R: tokio::io::AsyncRead + Unpin + Send + 'static>(reader: R) -> impl futures_util::Stream<Item = std::io::Result<Vec<u8>>> {
    futures_util::stream::unfold(reader, |mut r| async move {
        let mut buf = vec![0u8; 1 << 20];
        match r.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok(buf), r))
            }
            Err(e) => Some((Err(e), r)),
        }
    })
}

pub(super) async fn write_file(State(s): State<Shared>, Query(q): Query<FileQuery>, body: Body) -> Response {
    let path = match s.native(&q.path) {
        Ok(p) => p,
        Err(e) => return (StatusCode::FORBIDDEN, e).into_response(),
    };
    if let Err(e) = s.policy.writable(&q.path).and(if s.policy.is_log(&path) { Err("not written") } else { Ok(()) }) {
        s.policy.record("page", "upload refused", &q.path, e);
        return (StatusCode::FORBIDDEN, e).into_response();
    }
    s.policy.record("page", "write", &q.path, "");
    if let Some(parent) = path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    // A temporary file of its own (two uploads to one path never mix), created new (never
    // through a link), renamed over the file when complete, and removed when not.
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let Ok(tag) = sys::random_hex(6) else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    let tmp = path.with_file_name(format!(".{name}.{tag}.upload"));
    let Ok(mut file) = tokio::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "could not write").into_response();
    };
    let failed = |status: StatusCode, why: String| {
        let tmp = tmp.clone();
        async move {
            let _ = tokio::fs::remove_file(&tmp).await;
            (status, why).into_response()
        }
    };
    // QSMxT's own formats (a conversion's mapping, a settings file) get the paths here.
    let translate = q.path.ends_with(".json") || q.path.ends_with(".toml");
    let mut held = Vec::new();
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else { return failed(StatusCode::BAD_REQUEST, "upload cut short".into()).await };
        let written = if translate && held.len() + chunk.len() <= 16 << 20 {
            held.extend_from_slice(&chunk);
            Ok(())
        } else {
            let flushed = if held.is_empty() { Ok(()) } else { file.write_all(&std::mem::take(&mut held)).await };
            flushed.and(file.write_all(&chunk).await)
        };
        if written.is_err() {
            return failed(StatusCode::INTERNAL_SERVER_ERROR, "could not write".into()).await;
        }
    }
    if !held.is_empty() && file.write_all(&s.native_file(&q.path, held)).await.is_err() {
        return failed(StatusCode::INTERNAL_SERVER_ERROR, "could not write".into()).await;
    }
    let _ = file.flush().await;
    drop(file);
    match tokio::fs::rename(&tmp, &path).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => failed(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).await,
    }
}

fn mtime_ms(m: &std::fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}

pub(super) fn stat(s: &Server, path: &Path) -> Value {
    match paths::shown(&s.roots().root, path) {
        Some((m, _)) => entry(s, path, &m),
        None => Value::Null,
    }
}

/// A file or folder as the page lists it; a file that may be DICOM (no known extension) with its
/// first bytes, which say.
pub(super) fn entry(s: &Server, path: &Path, m: &std::fs::Metadata) -> Value {
    let mut e = json!({ "path": s.page_path(&path.display().to_string()), "kind": if m.is_dir() { "dir" } else { "file" }, "size": m.len(), "mtime": mtime_ms(m) });
    let known = path.extension().and_then(|x| x.to_str()).is_some_and(|x| matches!(x.to_ascii_lowercase().as_str(),
        "nii" | "gz" | "json" | "toml" | "tsv" | "md" | "txt" | "svg" | "html" | "log" | "csv" | "mmd" | "png" | "jpg" | "zip"));
    // Small text files come with their bytes: the page reads them at once, synchronously (run
    // states, sidecars, tables), as it does its stored files.
    let small_text = path.extension().and_then(|x| x.to_str()).is_some_and(|x| matches!(x.to_ascii_lowercase().as_str(),
        "json" | "jsonl" | "tsv" | "toml" | "md" | "txt" | "mmd" | "csv" | "bval" | "bvec"));
    if m.is_file() && small_text && m.len() <= 256 * 1024 {
        let page = e["path"].as_str().unwrap_or("").to_string();
        if let Ok(bytes) = std::fs::read(path) {
            e["data"] = base64::engine::general_purpose::STANDARD.encode(s.page_text(s.policy.filter(&page, bytes))).into();
        }
    }
    if m.is_file() && m.len() > 132 && !known {
        let mut head = [0u8; 136];
        if std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() {
            e["head"] = base64::engine::general_purpose::STANDARD.encode(head).into();
        }
    }
    e
}

/// A NIfTI file's header (its first 352 bytes; a `.nii.gz` unpacked), base64; `None` for another
/// file or one too short.
pub(super) fn nifti_head(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    let file = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 352];
    if name.ends_with(".nii.gz") {
        flate2::read::GzDecoder::new(file).read_exact(&mut head).ok()?;
    } else if name.ends_with(".nii") {
        let mut file = file;
        file.read_exact(&mut head).ok()?;
    } else {
        return None;
    }
    Some(base64::engine::general_purpose::STANDARD.encode(head))
}

/// The entries under `path` (all of them with `deep`), as the page's paths.
/// A deep listing goes only into the folders the watcher watches ([`watch::descends`]: not other
/// filesystems mounted under the root, nor hidden folders but the root's `.qsmxt`).
pub(super) fn list(s: &Server, path: &Path, deep: bool) -> Result<Vec<Value>, String> {
    use std::os::unix::fs::MetadataExt;
    let root = s.roots().root;
    let dev = std::fs::metadata(&root).map(|m| m.dev()).unwrap_or(0);
    let mut out = Vec::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            // Uploads in progress are not files yet.
            if e.file_name().to_string_lossy().ends_with(".upload") {
                continue;
            }
            // A link is listed (as what it points to) only when that is inside the root, and
            // never followed down.
            let Some((m, link)) = paths::shown(&root, &p) else { continue };
            if !s.policy.visible(&s.page_path(&p.display().to_string())) || s.policy.is_log(&p) {
                continue;
            }
            out.push(entry(s, &p, &m));
            if deep && !link && watch::descends(&root, dev, &p, &m) {
                stack.push(p);
            }
            if out.len() > 500_000 {
                return Err("more than 500 000 files under --root: serve a smaller folder".into());
            }
        }
    }
    Ok(out)
}

/// Whether `page` is a text file whose paths are the page's (`/data/…`) when served.
fn is_text(page: &str) -> bool {
    [".json", ".jsonl", ".tsv", ".toml", ".md", ".txt", ".mmd", ".csv", ".log"].iter().any(|x| page.ends_with(x))
}
