use super::*;
use qsmxt_protocol::events::*;

fn env(event: RunEvent) -> RunEventEnvelope {
    RunEventEnvelope { run_id: "t-1".into(), time: 0.0, folder: None, event }
}

fn data(p: &str) -> DataPath {
    DataPath::new(p).unwrap()
}

fn file(host: &str, pid: u32, process_start: Option<String>, heartbeat: f64, runs: &[(&str, RunState)]) -> RunStatusFile {
    RunStatusFile {
        protocol: 1, run_id: format!("r{pid}"), pid, host: host.into(), process_start, started: heartbeat, heartbeat, finished: None,
        state: InvocationState::Running, runs: runs.iter().map(|(k, s)| (k.to_string(), entry(*s))).collect(),
    }
}

/// An invocation's file follows its events: queued at the start, the step a run is on, its end,
/// and the invocation's end; the folder reads as running while this process is alive.
#[test]
fn the_status_file_follows_the_run_and_its_process() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("derivatives/qsmxt");
    let o = out.display().to_string();
    start("t-1");
    observe(&env(RunEvent::RunStarted(RunStarted {
        bids_dir: "/x".into(), output_dir: o.clone(), runs: vec!["sub-1_MEGRE".into(), "sub-2_MEGRE".into()], subjects: vec![],
        memory_bytes: Default::default(), plans: Default::default(), variant: None, sweep: None,
    })));
    observe(&env(RunEvent::StepStarted(StepStarted {
        run: "sub-1_MEGRE".into(), step: "invert".into(), label: "Dipole inversion".into(), short: Default::default(), algorithm: None,
        what: String::new(), output_dir: o.clone(),
    })));
    let s = folder_status(&out, data("ds/derivatives/qsmxt"), &|_| false);
    assert_eq!(s.state, FolderState::Running);
    assert_eq!((s.counts.running, s.counts.queued), (1, 1));
    assert_eq!(s.runs[0].entry.step.as_deref(), Some("invert"));
    assert_eq!(s.run_ids, ["t-1"]);
    observe(&env(RunEvent::RunDone(RunDone { run: "sub-1_MEGRE".into(), ok: true, seconds: 2.0, error: None, output_dir: o.clone() })));
    observe(&env(RunEvent::RunFinished(RunFinished {
        ok: false, seconds: None, runs: vec![], output_dir: o, methods: None, error: Some("stopped".into()), error_code: None, variant: None, sweep: None,
    })));
    let s = folder_status(&out, data("ds/derivatives/qsmxt"), &|_| false);
    assert_eq!(s.state, FolderState::Failed);
    assert_eq!((s.counts.done, s.counts.failed), (1, 1));
    assert!(s.run_ids.is_empty());
    let (_, f) = &read_files(&out)[0];
    assert_eq!(f.state, InvocationState::Failed);
    *tracker() = None;
}

/// A running invocation on this machine whose process is gone (another start time) left its runs
/// interrupted; on another machine the heartbeat decides; the server's own knowledge counts too.
#[test]
#[allow(clippy::disallowed_methods)] // tests run natively
fn a_run_is_running_only_while_its_invocation_is_alive() {
    let here = host();
    let pid = std::process::id();
    let me = process_start(pid);
    let check = |f: RunStatusFile, extra: bool| {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &f);
        folder_status(dir.path(), data("x"), &|_| extra).state
    };
    let t = now();
    assert_eq!(check(file(&here, pid, me.clone(), t - 600.0, &[("a", RunState::Running)]), false), FolderState::Running);
    if me.is_some() {
        assert_eq!(check(file(&here, pid, Some("1".into()), t, &[("a", RunState::Running)]), false), FolderState::Interrupted);
    }
    assert_eq!(check(file("elsewhere", 1, None, t - 5.0, &[("a", RunState::Queued)]), false), FolderState::Running);
    assert_eq!(check(file("elsewhere", 1, None, t - 600.0, &[("a", RunState::Running)]), false), FolderState::Interrupted);
    assert_eq!(check(file("elsewhere", 1, None, t - 600.0, &[("a", RunState::Running)]), true), FolderState::Running);
    assert_eq!(check(file("elsewhere", 1, None, t - 600.0, &[("a", RunState::Done)]), false), FolderState::Done);
}

/// Results from before status files: a complete state is done, another interrupted.
#[test]
fn runs_without_status_files_are_read_from_their_states() {
    let dir = tempfile::tempdir().unwrap();
    for (sub, status) in [("1", "complete"), ("2", "pending")] {
        let d = dir.path().join(format!("workflow/sub-{sub}"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(".pipeline_state.json"), serde_json::json!({
            "version": "x", "config_hash": "h", "run_key": format!("sub-{sub}_MEGRE"), "status": status, "completed_steps": {},
        }).to_string()).unwrap();
    }
    let s = folder_status(dir.path(), data("x"), &|_| false);
    assert_eq!(s.state, FolderState::Interrupted);
    assert_eq!((s.counts.done, s.counts.interrupted), (1, 1));
}
