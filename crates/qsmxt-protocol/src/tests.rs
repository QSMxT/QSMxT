use serde_json::json;

use crate::events::*;
use crate::*;

#[test]
fn a_data_path_is_relative_and_stays_inside() {
    for good in ["", "multi", "multi/derivatives/qsmxt", "a b/c.nii.gz"] {
        assert!(DataPath::new(good).is_ok(), "{good}");
    }
    for bad in ["/data/x", "..", "a/../b", "a//b", "a/", "./a", "a\\b", "a\0"] {
        assert!(DataPath::new(bad).is_err(), "{bad}");
        assert!(serde_json::from_value::<DataPath>(json!(bad)).is_err(), "{bad}");
    }
    let p = DataPath::from_page("/data/multi/derivatives").unwrap();
    assert_eq!(p.as_str(), "multi/derivatives");
    assert_eq!(p.to_page(), "/data/multi/derivatives");
    assert_eq!(DataPath::from_page("/data").unwrap(), DataPath::root());
    assert_eq!(p.parent().as_str(), "multi");
    assert_eq!(p.name(), "derivatives");
    assert_eq!(DataPath::root().join("x/y").unwrap().as_str(), "x/y");
    assert_eq!(DataPath::under("/r/data", "/r/data/x/y").unwrap().as_str(), "x/y");
    assert_eq!(DataPath::under("/r/data", "/r/data2/x"), None);
}

#[test]
fn a_request_is_its_method_and_params_beside_its_id() {
    let text = r#"{"id": 7, "method": "results.list", "params": {"dataset": "multi"}}"#;
    let r: RequestEnvelope = serde_json::from_str(text).unwrap();
    assert_eq!(r.id, 7);
    assert_eq!(r.request, Request::ResultsList { dataset: DataPath::new("multi").unwrap() });
    assert_eq!(r.request.method(), "results.list");
    // No params for a method that takes none.
    let r: RequestEnvelope = serde_json::from_str(r#"{"id": 1, "method": "process.list"}"#).unwrap();
    assert_eq!(r.request, Request::ProcessList);
    // A path that leads outside is refused when the request is read.
    assert!(serde_json::from_str::<RequestEnvelope>(r#"{"id": 1, "method": "results.list", "params": {"dataset": "../x"}}"#).is_err());
}

#[test]
fn every_method_is_listed_once() {
    let mut names = methods::METHODS.to_vec();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), methods::METHODS.len());
    assert!(capabilities().iter().any(|c| c == "run_id"));
}

#[test]
fn a_reply_names_its_method_and_an_error_its_code() {
    let ok = Response::of(3, Ok(Reply::PipelinesDiff(vec![])));
    assert_eq!(serde_json::to_value(&ok).unwrap(), json!({"id": 3, "ok": true, "method": "pipelines.diff", "result": []}));
    let err = Response::of(4, Err(ApiError::new(
        ErrorKind::VariantSettingsDiffer {
            slug: "rts".into(), name: "RTS".into(),
            differences: vec![SettingDiff { path: "inversion.algorithm".into(), label: "QSM inversion".into(), from: "RTS".into(), to: "TV".into() }],
            next_free: error::VariantName { slug: "rts-2".into(), name: "RTS (2)".into() },
        },
        "Variant 'rts' holds results made with other settings",
    )));
    let v = serde_json::to_value(&err).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "variant_settings_differ");
    assert_eq!(v["error"]["next_free"]["name"], "RTS (2)");
    let back: Response = serde_json::from_value(v).unwrap();
    assert_eq!(back, err);
    let back: Response = serde_json::from_value(serde_json::to_value(&ok).unwrap()).unwrap();
    assert_eq!(back, ok);
}

#[test]
fn an_event_is_its_type_beside_its_run_id_time_and_folder() {
    let e = RunEventEnvelope {
        run_id: "17-3".into(), time: 1.5, folder: Some("/r/ds/derivatives/qsmxt".into()),
        event: RunEvent::Output(OutputEvent {
            run: "sub-1_MEGRE".into(), output_dir: "/r/ds/derivatives/qsmxt".into(),
            output: OutputInfo { path: "/r/ds/derivatives/qsmxt/x_Chimap.nii".into(), step: Some("invert".into()), kind: OutputKind::Chi,
                label: "Susceptibility".into(), units: Some("ppm".into()), published: true, echo: None, coil: None },
        }),
    };
    let v = serde_json::to_value(&e).unwrap();
    assert_eq!(v["event"], "output");
    assert_eq!(v["run_id"], "17-3");
    assert_eq!(v["kind"], "chi");
    let mut back: RunEventEnvelope = serde_json::from_value(v).unwrap();
    assert_eq!(back, e);
    back.map_paths(&|p| DataPath::under("/r", p).map_or(p.to_string(), |d| d.to_string()));
    let RunEvent::Output(o) = &back.event else { unreachable!() };
    assert_eq!(o.output.path, "ds/derivatives/qsmxt/x_Chimap.nii");
    assert_eq!(back.folder.as_deref(), Some("ds/derivatives/qsmxt"));
}

#[test]
fn a_typed_run_has_no_paths_in_its_flags() {
    let run = spawn::RunArgs { dataset: DataPath::new("ds").unwrap(), variant: Some("RTS".into()), keep_both: true,
        flags: vec!["--qsm-algorithm".into(), "rts".into()], ..Default::default() };
    let argv = run.argv(&|p| Ok(format!("/r/{p}"))).unwrap();
    assert_eq!(argv, ["run", "/r/ds", "--variant", "RTS", "--qsm-algorithm", "rts"]);
    let bad = spawn::RunArgs { flags: vec!["--events=/etc/x".into()], ..run.clone() };
    assert!(bad.argv(&|p| Ok(p.to_string())).is_err());
    let bad = spawn::RunArgs { flags: vec!["--output-dir".into(), "x".into()], ..run };
    assert!(bad.argv(&|p| Ok(p.to_string())).is_err());
}

#[test]
fn a_folder_is_running_while_any_run_goes() {
    use status::*;
    let run = |key: &str, state| RunStatus { key: key.into(), kind: RunKind::Run, group: None, entry: RunEntry { state, step: None, label: None, seconds: None, error: None, ended: None } };
    let f = DataPath::new("ds/derivatives/qsmxt").unwrap();
    assert_eq!(FolderStatus::of(f.clone(), vec![], vec![], None).state, FolderState::Empty);
    assert_eq!(FolderStatus::of(f.clone(), vec![run("a", RunState::Done), run("b", RunState::Queued)], vec![], None).state, FolderState::Running);
    assert_eq!(FolderStatus::of(f.clone(), vec![run("a", RunState::Failed), run("b", RunState::Interrupted)], vec![], None).state, FolderState::Failed);
    let s = FolderStatus::of(f, vec![run("a", RunState::Done), run("b", RunState::Interrupted)], vec![], None);
    assert_eq!((s.state, s.counts.done, s.counts.interrupted), (FolderState::Interrupted, 1, 1));
    // A multi-orientation group is counted apart from the runs.
    let group = RunStatus { kind: RunKind::Group, group: Some(GroupInfo { method: GroupMethod::Cosmos, members: vec!["a".into(), "b".into()] }), ..run("g", RunState::Done) };
    let s = FolderStatus::of(DataPath::new("ds/derivatives/qsmxt").unwrap(), vec![run("a", RunState::Done), run("b", RunState::Done), group], vec![], None);
    assert_eq!((s.state, s.counts.done, s.counts.groups), (FolderState::Done, 2, 1));
    let v = serde_json::to_value(&s.runs[2]).unwrap();
    assert_eq!((v["kind"].as_str(), v["group"]["method"].as_str()), (Some("group"), Some("cosmos")));
}

#[test]
fn a_page_message_round_trips_with_only_the_keys_it_sets() {
    let m = tui::PageMessage { tab: Some("input".into()), include: Some(None), ..Default::default() };
    let v = serde_json::to_value(&m).unwrap();
    assert_eq!(v, json!({"tab": "input", "include": null}));
    assert_eq!(serde_json::from_value::<tui::PageMessage>(v).unwrap(), m);
}
