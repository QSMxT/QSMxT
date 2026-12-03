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
//! `pipelines show`: they read files and write nothing.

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

pub fn execute() -> qsmxt_io::Result<()> {
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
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
}
