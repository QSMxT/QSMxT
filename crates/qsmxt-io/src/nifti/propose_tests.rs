use super::*;
use crate::testutils::{write_magnitude, write_phase};

fn names(p: &Proposal) -> Vec<(String, Role, Option<u32>, Option<f64>)> {
    p.mapping.files.iter().map(|f| (f.path.file_name().unwrap().to_string_lossy().into_owned(), f.role, f.echo, f.echo_time_ms)).collect()
}

#[test]
fn names_give_part_and_echo_and_missing_echo_times_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    for e in 1..=2 {
        write_magnitude(&dir.path().join(format!("gre_mag_e{e}.nii.gz")));
        write_phase(&dir.path().join(format!("gre_e{e}_ph.nii.gz")));
    }
    write_magnitude(&dir.path().join("brain_mask.nii.gz"));
    let p = propose(&[dir.path().to_path_buf()]).unwrap();
    assert_eq!(names(&p), [
        ("brain_mask.nii.gz".into(), Role::Other, None, None),
        ("gre_e1_ph.nii.gz".into(), Role::Phase, Some(1), None),
        ("gre_e2_ph.nii.gz".into(), Role::Phase, Some(2), None),
        ("gre_mag_e1.nii.gz".into(), Role::Magnitude, Some(1), None),
        ("gre_mag_e2.nii.gz".into(), Role::Magnitude, Some(2), None),
    ]);
    assert_eq!(p.mapping.files[1].sources["role"], Source::new("name", Confidence::Medium));
    assert_eq!(p.mapping.files[1].target.as_deref(), Some("sub-01/anat/sub-01_acq-nifti_echo-1_part-phase_MEGRE.nii.gz"));
    let whats: Vec<String> = crate::nifti::mapping::check(&p.mapping).into_iter().map(|i| i.what).collect();
    assert_eq!(whats, ["echo_time", "field_strength"]);
}

#[test]
fn sidecars_give_part_echo_time_and_field_strength_and_order_the_echoes() {
    let dir = tempfile::tempdir().unwrap();
    for (name, te, kind) in [("a", 0.02, "M"), ("b", 0.01, "M"), ("c", 0.01, "P")] {
        let path = dir.path().join(format!("{name}.nii"));
        write_magnitude(&path);
        fs::write(dir.path().join(format!("{name}.json")), format!(r#"{{"EchoTime": {te}, "MagneticFieldStrength": 3, "ImageType": ["ORIGINAL", "{kind}"]}}"#)).unwrap();
    }
    let p = propose(&[dir.path().to_path_buf()]).unwrap();
    assert_eq!(names(&p), [
        ("a.nii".into(), Role::Magnitude, Some(2), Some(20.0)),
        ("b.nii".into(), Role::Magnitude, Some(1), Some(10.0)),
        ("c.nii".into(), Role::Phase, Some(1), Some(10.0)),
    ]);
    assert_eq!(p.mapping.field_strength_t, Some(3.0));
    assert!(crate::nifti::mapping::check(&p.mapping).is_empty());
}

#[test]
fn bids_names_and_subject_folders_are_kept_and_a_phase_takes_its_magnitudes_echo_time() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub-07");
    fs::create_dir_all(&sub).unwrap();
    write_magnitude(&sub.join("mag_1.nii"));
    fs::write(sub.join("mag_1.json"), r#"{"EchoTime": 0.004}"#).unwrap();
    write_phase(&sub.join("phase_1.nii"));
    write_phase(&dir.path().join("sub-02_ses-a_echo-3_part-phase_MEGRE.nii"));
    let p = propose(&[dir.path().to_path_buf()]).unwrap();
    let f = &p.mapping.files;
    assert_eq!((f[0].sub.as_str(), f[0].ses.as_deref(), f[0].echo, f[0].role), ("02", Some("a"), Some(3), Role::Phase));
    assert_eq!(f[0].sources["sub"].from, "bids-name");
    assert_eq!((f[2].sub.as_str(), f[2].role, f[2].echo_time_ms), ("07", Role::Phase, Some(4.0)));
    assert_eq!(f[2].sources["echo_time_ms"].from, "partner");
}

#[test]
fn values_tell_phase_from_magnitude_when_nothing_else_does() {
    let dir = tempfile::tempdir().unwrap();
    let affine = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
    let phase: Vec<f64> = (0..8).map(|i| -3.0 + i as f64 * 0.85).collect();
    crate::nifti::write::write_volume(&dir.path().join("scan2.nii"), &phase, (2, 2, 2), (1.0, 1.0, 1.0), &affine).unwrap();
    crate::nifti::write::write_volume(&dir.path().join("scan1.nii"), &[5.0; 8], (2, 2, 2), (1.0, 1.0, 1.0), &affine).unwrap();
    let p = propose(&[dir.path().join("scan1.nii"), dir.path().join("scan2.nii")]).unwrap();
    let f = &p.mapping.files;
    assert_eq!((f[0].role, f[1].role), (Role::Magnitude, Role::Phase));
    assert_eq!(f[1].phase_units, Some(PhaseUnits::Radians));
    assert_eq!(f[1].sources["role"], Source::new("values", Confidence::Low));
    assert_eq!(p.ambiguous.iter().filter(|i| i.what == "role").count(), 2);
}

#[test]
fn no_nifti_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    assert!(propose(&[dir.path().to_path_buf()]).is_err());
}

#[test]
fn each_name_prefix_is_a_subject_when_nothing_else_names_one() {
    let dir = tempfile::tempdir().unwrap();
    for sub in ["p01", "p02"] {
        for e in 1..=2 {
            write_magnitude(&dir.path().join(format!("{sub}_mag_e{e}.nii")));
            write_phase(&dir.path().join(format!("{sub}_phase_e{e}.nii")));
        }
    }
    let p = propose(&[dir.path().to_path_buf()]).unwrap();
    let subs: std::collections::BTreeSet<&str> = p.mapping.files.iter().map(|f| f.sub.as_str()).collect();
    assert_eq!(subs, ["p01", "p02"].into());
    assert_eq!(p.mapping.files[0].sources["sub"], Source::new("name", Confidence::Medium));
    assert!(crate::nifti::mapping::check(&p.mapping).iter().all(|i| i.what != "duplicate"));

    // One scan whose names start with what they are: no subjects from that.
    let one = tempfile::tempdir().unwrap();
    for e in 1..=2 {
        write_magnitude(&one.path().join(format!("mag_e{e}.nii")));
        write_phase(&one.path().join(format!("phase_e{e}.nii")));
    }
    let p = propose(&[one.path().to_path_buf()]).unwrap();
    assert!(p.mapping.files.iter().all(|f| f.sub == "01"));
    assert_eq!(p.mapping.files[0].target.as_deref(), Some("sub-01/anat/sub-01_acq-nifti_echo-1_part-mag_MEGRE.nii"));
}
