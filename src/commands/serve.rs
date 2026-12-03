//! `qsmxt serve`: quick, read-only commands answered by one long-lived process, for a front end
//! that asks often (the browser page's checks of what is in its files) and would otherwise start
//! a process each time.
//!
//! Each request is a line on standard input, a JSON object: `{"id": 7, "args": ["validate",
//! "/data/x", "--json"]}`. The command runs as `qsmxt <args>` would, writing its output as it
//! always does; then a line `\u{1e}qsmxt-serve {"id": 7, "code": 0}` goes to standard output and
//! to standard error, so a reader knows that request's output is complete on both. `code` is 0
//! for success, 1 for an error (said on standard error), 2 for a request that is not one of the
//! commands served. The process ends when standard input does.
//!
//! Served: `validate`, `dicom-convert --dry-run`, `nifti-convert --dry-run`, `pipelines list` and
//! `pipelines show`: they read files and write nothing. These `args` requests are deprecated:
//!
//! **The page protocol v1** (`crates/qsmxt-protocol/PROTOCOL.md`). A line `{"id", "method",
//! "params"}` is answered with one line, the reply (`{"id", "ok": true, "method", "result"}` or
//! `{"id", "ok": false, "error"}`), on standard output, and no mark. The query methods are
//! answered ([`crate::commands::api`]), against the root `QSMXT_DATA_ROOT` (default `/data`, the
//! browser's), and `hello`; processes and files are the page's own in the browser
//! (`unsupported`).

use std::io::{BufRead, Write};

use clap::Parser;
use serde::Deserialize;

use crate::cli::{Cli, Command, PipelinesCommand};

/// The start of the line that ends a request's output.
pub const MARK: &str = "\u{1e}qsmxt-serve ";

#[derive(Deserialize)]
struct Request {
    id: serde_json::Value,
    args: Vec<String>,
}

/// Whether `command` is one `serve` runs: read-only and quick.
fn served(command: &Command) -> bool {
    match command {
        Command::Validate(_) => true,
        Command::DicomConvert(a) => a.dry_run,
        Command::NiftiConvert(a) => a.dry_run,
        Command::Pipelines { command } => matches!(command, PipelinesCommand::List { .. } | PipelinesCommand::Show { .. }),
        _ => false,
    }
}

/// Runs one request's command; its exit code.
fn answer(args: &[String]) -> i32 {
    let cli = match Cli::try_parse_from(std::iter::once("qsmxt".to_string()).chain(args.iter().cloned())) {
        Ok(cli) => cli,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    if !served(&cli.command) {
        eprintln!("qsmxt serve runs validate, dicom-convert --dry-run, nifti-convert --dry-run and pipelines list/show, not {}", args.join(" "));
        return 2;
    }
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::dispatch(cli.command)));
    match outcome {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => {
            log::error!("{e}");
            1
        }
        Err(_) => 101,
    }
}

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
            let ctx = crate::commands::api::Ctx { root: qsmxt_io::results::Root(root.to_path_buf()), guard: None, also_alive: &|_| false };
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
        if line.contains("\"method\"") {
            let reply = answer_v1(&line, &data_root());
            let mut out = std::io::stdout().lock();
            writeln!(out, "{reply}")?;
            out.flush()?;
            continue;
        }
        let (id, code) = match serde_json::from_str::<Request>(&line) {
            Ok(request) => (request.id.clone(), answer(&request.args)),
            Err(e) => {
                eprintln!("qsmxt serve: not a request ({e}): give {{\"id\": …, \"args\": [\"validate\", …]}}");
                (serde_json::Value::Null, 2)
            }
        };
        let mark = format!("{MARK}{}", serde_json::json!({ "id": id, "code": code }));
        let mut out = std::io::stdout().lock();
        writeln!(out, "{mark}")?;
        out.flush()?;
        let mut err = std::io::stderr().lock();
        writeln!(err, "{mark}")?;
        err.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_quick_read_only_commands_are_served() {
        let parse = |args: &[&str]| Cli::try_parse_from(std::iter::once("qsmxt").chain(args.iter().copied())).unwrap().command;
        assert!(served(&parse(&["validate", "/x", "--json"])));
        assert!(served(&parse(&["dicom-convert", "/x", "/y", "--dry-run"])));
        assert!(!served(&parse(&["dicom-convert", "/x", "/y"])));
        assert!(served(&parse(&["pipelines", "list"])));
        assert!(!served(&parse(&["run", "/x"])));
        assert_eq!(answer(&["run".into(), "/x".into()]), 2);
        assert_eq!(answer(&["no-such-command".into()]), 2);
    }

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
    }
}
