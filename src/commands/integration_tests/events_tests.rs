//! `qsmxt run --events` on tiny data: every line is a typed event of the page protocol, with the
//! run's id; and the results folder's status file says how it went.

use super::*;

#[test]
fn a_runs_events_are_typed_and_its_status_file_says_how_it_went() {
    use qsmxt_protocol::{RunEvent, RunEventEnvelope};
    let dir = tempfile::tempdir().unwrap();
    let bids = testutils::create_multi_echo_bids(&dir.path().join("ds"));
    let out = dir.path().join("out");
    let events = dir.path().join("run.events");
    let mut args = default_run_args(bids, out.clone());
    args.dry = false;
    args.local.no_mem_limit = true;
    args.pipeline = cheap_pipeline();
    args.pipeline.add(&["--masking-input", "magnitude"]);
    args.events = Some(events.clone());
    args.run_id = Some("test-run".into());
    super::run::execute(args).unwrap();
    let lines: Vec<RunEventEnvelope> = std::fs::read_to_string(&events).unwrap().lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l}: {e}"))).collect();
    assert!(lines.iter().all(|e| e.run_id == "test-run"));
    let derivatives = std::path::absolute(out.join("derivatives/qsmxt")).unwrap().display().to_string();
    assert!(matches!(&lines[0].event, RunEvent::RunStarted(s) if s.output_dir == derivatives && !s.plans["sub-1_MEGRE"].is_empty()));
    assert!(matches!(&lines.last().unwrap().event, RunEvent::RunFinished(f) if f.ok));
    assert!(lines.iter().skip(1).all(|e| e.folder.as_deref() == Some(derivatives.as_str())));
    let started = lines.iter().find_map(|e| match &e.event { RunEvent::StepStarted(s) if s.step == "invert" => Some(s), _ => None }).unwrap();
    assert_eq!(started.short.name, "Inversion");
    assert!(lines.iter().any(|e| matches!(&e.event, RunEvent::Output(o) if o.output.kind == qsmxt_protocol::OutputKind::Chi && o.output.published)));
    assert!(lines.iter().any(|e| matches!(&e.event, RunEvent::RunDone(d) if d.ok && d.run == "sub-1_MEGRE")));
    let files = qsmxt_io::status::read_files(Path::new(&derivatives));
    assert_eq!(files.len(), 1);
    let f = &files[0].1;
    assert_eq!((f.run_id.as_str(), f.state), ("test-run", qsmxt_protocol::status::InvocationState::Done));
    assert_eq!(f.runs["sub-1_MEGRE"].state, qsmxt_protocol::RunState::Done);
}
