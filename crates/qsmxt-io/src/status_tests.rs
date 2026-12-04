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

/// A multi-orientation group's state is a group, not a run: its method and members (from its
/// sidecar's `Sources`), done once its step is (even with its state left pending, as results
/// made before groups were marked complete are), and counted apart from the runs.
#[test]
fn a_group_is_marked_apart_from_the_runs() {
    let dir = tempfile::tempdir().unwrap();
    let state = |key: &str, status: &str, steps: serde_json::Value| {
        let d = dir.path().join(format!("workflow/{key}"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(".pipeline_state.json"), serde_json::json!({
            "version": "x", "config_hash": "h", "run_key": key, "status": status, "completed_steps": steps,
        }).to_string()).unwrap();
    };
    state("sub-1_run-1_MEGRE", "complete", serde_json::json!({}));
    state("sub-1_run-2_MEGRE", "complete", serde_json::json!({}));
    let sidecar = dir.path().join("sub-1_desc-cosmos_Chimap.json");
    std::fs::write(&sidecar, serde_json::json!({ "Sources": ["sub-1_run-1_MEGRE", "sub-1_run-2_MEGRE"] }).to_string()).unwrap();
    state("sub-1_MEGRE", "pending", serde_json::json!({ "cosmos": { "outputs": [sidecar] } }));
    let s = folder_status(dir.path(), data("x"), &|_| false);
    assert_eq!(s.state, FolderState::Done);
    assert_eq!((s.counts.done, s.counts.groups), (2, 1));
    let g = s.runs.iter().find(|r| r.key == "sub-1_MEGRE").unwrap();
    assert_eq!(g.kind, RunKind::Group);
    assert_eq!(g.group, Some(GroupInfo { method: GroupMethod::Cosmos, members: vec!["sub-1_run-1_MEGRE".into(), "sub-1_run-2_MEGRE".into()] }));
    assert!(s.runs.iter().filter(|r| r.key != "sub-1_MEGRE").all(|r| r.kind == RunKind::Run && r.group.is_none()));
}
