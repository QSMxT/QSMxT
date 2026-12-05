use super::*;
use crate::nifti::propose::propose;
use crate::testutils::{write_magnitude, write_phase};
use std::fs;
use std::path::Path;

/// `n` subjects in `subjNN/` folders, two echoes each; sidecars give echo times (`tes`) and the
/// protocol, the phase's only for some, so its echo times come from the magnitude.
fn subjects(root: &Path, from: usize, n: usize, protocol: &str, tes: [f64; 2]) {
    for s in from..from + n {
        let dir = root.join(format!("subj{s:02}"));
        fs::create_dir_all(&dir).unwrap();
        for (e, te) in tes.iter().enumerate() {
            let e = e + 1;
            write_magnitude(&dir.join(format!("mag_e{e}.nii")));
            write_phase(&dir.join(format!("phase_e{e}.nii")));
            let side = |kind: &str| format!(r#"{{"EchoTime": {te}, "MagneticFieldStrength": 3, "ProtocolName": "{protocol}", "ImageType": ["ORIGINAL", "{kind}"]}}"#);
            fs::write(dir.join(format!("mag_e{e}.json")), side("M")).unwrap();
            if s % 3 != 0 {
                fs::write(dir.join(format!("phase_e{e}.json")), side("P")).unwrap();
            }
        }
    }
}

#[test]
fn twenty_subjects_are_two_echo_time_groups_and_renumber_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    subjects(dir.path(), 1, 17, "gre", [0.005, 0.011]);
    subjects(dir.path(), 18, 3, "gre_fast", [0.004, 0.008]);
    let mut m = propose(&[dir.path().to_path_buf()]).unwrap().mapping;
    let groups = echo_groups(&m);
    assert_eq!(groups.len(), 2, "{groups:#?}");
    assert_eq!((groups[0].subjects, groups[1].subjects), (17, 3));
    assert_eq!(groups[0].echo_times_ms, [Some(5.0), Some(11.0)]);
    assert!(groups[0].label.starts_with("gre · 2 echoes"), "{}", groups[0].label);
    assert_eq!(field_strengths(&m), [Shared { value: Some(3.0), subjects: 20, from: Some("sidecar".into()) }]);
    // One group's echo times set every scan in it.
    let keys = groups[1].keys.clone();
    set_group_echo_times(&mut m, &keys, &[4.5, 9.0]).unwrap();
    assert_eq!(echo_groups(&m)[1].echo_times_ms, [Some(4.5), Some(9.0)]);
    renumber_subjects(&mut m).unwrap();
    let subs: BTreeSet<&str> = m.files.iter().map(|f| f.sub.as_str()).collect();
    assert_eq!(subs.len(), 20);
    assert!(subs.contains("01") && subs.contains("20"));
    subjects_from_folders(&mut m).unwrap();
    strip_subject_prefix(&mut m).unwrap();
    assert!(m.files.iter().any(|f| f.sub == "07"));
    m.refresh();
    let out = tempfile::tempdir().unwrap();
    super::super::mapping::write_bids(&m, out.path()).unwrap();
    let written = fs::read_dir(out.path()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("sub-")).count();
    assert_eq!(written, 20);
}

#[test]
fn repeated_problems_are_said_once() {
    let issue = |m: &str| Issue { what: "phase".into(), message: m.into(), files: vec![] };
    let issues = [issue("sub-01_acq-nifti has magnitude images but no phase: QSM needs the phase."),
        issue("sub-02_acq-nifti has magnitude images but no phase: QSM needs the phase."), issue("The field strength (T) is not known.")];
    assert_eq!(grouped_issues(&issues), ["2 scans: has magnitude images but no phase: QSM needs the phase.", "The field strength (T) is not known."]);
    assert_eq!(grouped_issues(&issues[..1]), [issues[0].message.clone()]);
}
