//! `qsmxt serve`: the page protocol v1's query methods answered by one long-lived process, for
//! the browser page (WASI), which would otherwise start a process for each question
//! (`crates/qsmxt-protocol/PROTOCOL.md`).
//!
//! Each request is a line on standard input, `{"id", "method", "params"}`, answered with one
//! line, the reply (`{"id", "ok": true, "method", "result"}` or `{"id", "ok": false, "error"}`),
//! on standard output. The query methods are answered ([`crate::commands::api`]), against the
//! root `QSMXT_DATA_ROOT` (default `/data`, the browser's), and `hello`; processes and files are
//! the page's own in the browser (`unsupported`). The process ends when standard input does.

use std::io::{BufRead, Write};

/// The root v1 requests' data paths are in.
fn data_root() -> std::path::PathBuf {
    std::env::var_os("QSMXT_DATA_ROOT").filter(|r| !r.is_empty()).map_or_else(|| "/data".into(), std::path::PathBuf::from)
}

/// One v1 request's reply line.
fn answer_v1(line: &str, root: &std::path::Path) -> String {
    use qsmxt_protocol::methods::{Hello, Reply, Request as R, RequestEnvelope, Response};
    let response = match serde_json::from_str::<RequestEnvelope>(line) {
        Err(e) => {
            let id = serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| v.get("id").and_then(|i| i.as_u64())).unwrap_or(0);
            Response::of(id, Err(qsmxt_protocol::ApiError::invalid_params(e.to_string())))
        }
        Ok(RequestEnvelope { id, request: R::Hello(_) }) => {
            Response::of(id, Ok(Reply::Hello(Hello {
                protocol: qsmxt_protocol::PROTOCOL, capabilities: qsmxt_protocol::capabilities(), server: qsmxt_protocol::ServerKind::Wasi,
                version: env!("CARGO_PKG_VERSION").into(), host: qsmxt_io::status::host(), root_label: root.display().to_string(),
                cpus: std::thread::available_parallelism().map_or(1, |n| n.get() as u32), memory_bytes: None, available_bytes: None,
                free_bytes: None, policy: serde_json::json!({ "name": "open" }), browse: None,
            })))
        }
        Ok(RequestEnvelope { id, request }) if !crate::commands::api::is_query(&request) => {
            let method = request.method();
            Response::of(id, Err(qsmxt_protocol::ApiError::new(qsmxt_protocol::ErrorKind::Unsupported { method: method.clone() },
                format!("{method} is the page's own in the browser"))))
        }
        Ok(RequestEnvelope { id, request }) => {
            let ctx = crate::commands::api::Ctx { root: qsmxt_io::results::Root(root.to_path_buf()), guard: None, also_alive: &|_| false, library: None };
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::commands::api::query(&ctx, request)));
            Response::of(id, outcome.unwrap_or_else(|_| Err(qsmxt_protocol::ApiError::internal("QSMxT failed answering it (a bug): see its log"))))
        }
    };
    serde_json::to_string(&response).unwrap_or_default()
}

pub fn execute() -> qsmxt_io::Result<()> {
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = answer_v1(&line, &data_root());
        let mut out = std::io::stdout().lock();
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// v1 requests are answered in a line each, against the data root, with errors by code.
    #[test]
    fn v1_requests_are_answered_against_the_data_root() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("ds/derivatives/qsmxt")).unwrap();
        let answer_v1 = |line: &str| answer_v1(line, root.path());
        let reply: serde_json::Value = serde_json::from_str(&answer_v1(r#"{"id": 2, "method": "results.list", "params": {"dataset": "ds"}}"#)).unwrap();
        assert_eq!((reply["ok"].as_bool(), reply["method"].as_str()), (Some(true), Some("results.list")));
        assert_eq!(reply["result"]["reconstructions"][0]["folder"], "ds/derivatives/qsmxt");
        let hello: serde_json::Value = serde_json::from_str(&answer_v1(r#"{"id": 1, "method": "hello", "params": {"protocol": 1}}"#)).unwrap();
        assert_eq!(hello["result"]["server"], "wasi");
        let refused: serde_json::Value = serde_json::from_str(&answer_v1(r#"{"id": 3, "method": "process.list"}"#)).unwrap();
        assert_eq!(refused["error"]["code"], "unsupported");
        let bad: serde_json::Value = serde_json::from_str(&answer_v1(r#"{"id": 4, "method": "results.list", "params": {"dataset": "/etc"}}"#)).unwrap();
        assert_eq!((bad["id"].as_u64(), bad["error"]["code"].as_str()), (Some(4), Some("invalid_params")));
        // A line that is not a v1 request (the old `args` form) is refused, not run.
        let args: serde_json::Value = serde_json::from_str(&answer_v1(r#"{"id": 5, "args": ["validate", "/data"]}"#)).unwrap();
        assert_eq!((args["id"].as_u64(), args["error"]["code"].as_str()), (Some(5), Some("invalid_params")));
    }
}
