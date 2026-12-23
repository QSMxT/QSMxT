use super::*;
use crate::nifti::convert::{convert_to_bids, NiftiToBidsParams};

fn file(path: &Path, role: Role, echo: u32, te: Option<f64>) -> MappedFile {
    let mut f = MappedFile::new(path.to_path_buf(), None, role);
    f.echo = Some(echo);
    f.echo_time_ms = te;
    f
}

fn mapping(files: Vec<MappedFile>) -> Mapping {
    let mut m = Mapping { field_strength_t: Some(3.0), b0_dir: Some([0.0, 0.0, 1.0]), files, sources: BTreeMap::new() };
    m.refresh();
    m
}

fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn a_file_is_named_from_its_entities_echo_and_part() {
    let mut f = file(Path::new("/in/x.nii.gz"), Role::Magnitude, 1, None);
    f.acq = Some("nifti".into());
    assert_eq!(f.target_path().unwrap(), "sub-01/anat/sub-01_acq-nifti_echo-1_part-mag_MEGRE.nii.gz");
    let mut f = file(Path::new("/in/x.nii"), Role::Phase, 3, None);
    f.ses = Some("pre".into());
    f.run = Some("2".into());
    assert_eq!(f.target_path().unwrap(), "sub-01/ses-pre/anat/sub-01_ses-pre_run-2_echo-3_part-phase_MEGRE.nii");
    assert!(file(Path::new("/in/x.nii"), Role::Other, 1, None).target_path().is_none());
}

#[test]
fn missing_echo_times_and_field_strength_are_listed_and_block_writing() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = mapping(vec![file(Path::new("a.nii"), Role::Phase, 1, None)]);
    m.field_strength_t = None;
    let whats: Vec<String> = check(&m).into_iter().map(|i| i.what).collect();
    assert_eq!(whats, ["echo_time", "field_strength"]);
    assert!(write_bids(&m, dir.path()).is_err());
    assert!(!dir.path().join("dataset_description.json").exists());
}

#[test]
fn duplicates_falling_echo_times_and_missing_phase_are_problems() {
    let m = mapping(vec![
        file(Path::new("a.nii"), Role::Phase, 1, Some(10.0)),
        file(Path::new("b.nii"), Role::Phase, 1, Some(10.0)),
        file(Path::new("c.nii"), Role::Phase, 2, Some(5.0)),
    ]);
    let whats: Vec<String> = check(&m).into_iter().map(|i| i.what).collect();
    assert_eq!(whats, ["duplicate", "echo_times"]);
    let mut m = mapping(vec![file(Path::new("a.nii"), Role::Magnitude, 1, Some(10.0))]);
    m.files[0].sub = "0-1".into();
    let whats: Vec<String> = check(&m).into_iter().map(|i| i.what).collect();
    assert_eq!(whats, ["entity", "phase"]);
}

#[test]
fn written_sidecars_keep_the_original_fields_and_take_the_mappings_values() {
    let dir = tempfile::tempdir().unwrap();
    let phase = dir.path().join("p.nii.gz");
    crate::testutils::write_phase(&phase);
    fs::write(dir.path().join("p.json"), r#"{"EchoTime": 0.5, "Manufacturer": "X", "B0_dir": [1, 0, 0]}"#).unwrap();
    let mut m = mapping(vec![file(&phase, Role::Phase, 1, Some(20.0))]);
    m.b0_dir = None;
    let out = dir.path().join("bids");
    let written = write_bids(&m, &out).unwrap();
    assert_eq!(written, [out.join("sub-01/anat/sub-01_echo-1_part-phase_MEGRE.nii.gz")]);
    let json = read_json(&out.join("sub-01/anat/sub-01_echo-1_part-phase_MEGRE.json"));
    assert_eq!(json["EchoTime"], 0.02);
    assert_eq!(json["MagneticFieldStrength"], 3.0);
    assert_eq!(json["Manufacturer"], "X");
    assert_eq!(json["EchoNumber"], 1);
    assert!(json.get("B0_dir").is_none(), "no B0 direction: QSMxT takes it from the image");
    assert!(out.join("dataset_description.json").exists());
}

#[test]
fn a_tsv_mapping_is_read_with_its_values() {
    let dir = tempfile::tempdir().unwrap();
    let tsv = dir.path().join("m.tsv");
    fs::write(&tsv, "path\trole\tsub\techo\techo_time_ms\tfield_strength_t\tb0_dir\n/a.nii\tphase\t02\t2\t8.5\t7\t0,0,1\n/b.nii\tother\t\t\t\t\t\n").unwrap();
    let m = read_mapping(&tsv).unwrap();
    assert_eq!(m.files.len(), 2);
    let f = &m.files[0];
    assert_eq!((f.role, f.sub.as_str(), f.echo, f.echo_time_ms, f.field_strength_t, f.b0_dir), (Role::Phase, "02", Some(2), Some(8.5), Some(7.0), Some([0.0, 0.0, 1.0])));
    assert_eq!(f.target.as_deref(), Some("sub-02/anat/sub-02_echo-2_part-phase_MEGRE.nii"));
    assert_eq!(m.files[1].role, Role::Other);
    fs::write(&tsv, "path\trole\n/a.nii\tchi\n").unwrap();
    assert!(read_mapping(&tsv).unwrap_err().to_string().contains("role must be"));
}

#[test]
fn a_json_mapping_reads_back_what_was_printed() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = mapping(vec![file(Path::new("/a.nii"), Role::Magnitude, 1, Some(4.0))]);
    m.files[0].sources.insert("role".into(), Source::new("name", Confidence::Medium));
    let path = dir.path().join("m.json");
    fs::write(&path, serde_json::to_string(&m).unwrap()).unwrap();
    let back = read_mapping(&path).unwrap();
    assert_eq!(back.files[0].target, m.files[0].target);
    assert_eq!(back.field_strength_t, Some(3.0));
    assert!(back.files[0].sources.is_empty(), "sources describe a proposal and are not read back");
}

#[test]
fn the_tuis_conversion_writes_echo_times_field_strength_and_b0() {
    let dir = tempfile::tempdir().unwrap();
    let (mag, phase) = (dir.path().join("mag.nii.gz"), dir.path().join("phase.nii.gz"));
    crate::testutils::write_magnitude(&mag);
    crate::testutils::write_phase(&phase);
    let out = dir.path().join("out");
    let params = |echo_times_s: Vec<f64>, b0_dir: Vec<f64>| NiftiToBidsParams {
        magnitude_files: vec![mag.clone()], phase_files: vec![phase.clone()], echo_times_s, field_strength: 7.0, b0_dir, output_dir: out.clone(),
    };
    convert_to_bids(&params(vec![0.01], vec![])).unwrap();
    let json = read_json(&out.join("sub-01/anat/sub-01_acq-nifti_echo-1_part-mag_MEGRE.json"));
    assert_eq!((json["EchoTime"].as_f64(), json["MagneticFieldStrength"].as_f64()), (Some(0.01), Some(7.0)));
    assert!(json.get("B0_dir").is_none());
    convert_to_bids(&params(vec![0.02], vec![0.0, 0.0, 1.0])).unwrap();
    let json = read_json(&out.join("sub-01/anat/sub-01_acq-nifti_echo-1_part-phase_MEGRE.json"));
    assert_eq!(json["B0_dir"].as_array().unwrap().len(), 3);
    assert!(convert_to_bids(&params(vec![], vec![])).is_err(), "no echo time is refused, not written without one");
}

#[test]
fn a_4d_image_is_split_into_one_echo_per_volume() {
    let dir = tempfile::tempdir().unwrap();
    let four = dir.path().join("phase4d.nii.gz");
    let vol = vec![0.5; 8];
    crate::nifti::write::write_volumes_4d(&four, &[&vol, &vol], (2, 2, 2), (1.0, 1.0, 1.0), &[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.]).unwrap();
    let mut files = vec![MappedFile::new(four.clone(), Some(0), Role::Phase), MappedFile::new(four, Some(1), Role::Phase)];
    for (i, f) in files.iter_mut().enumerate() {
        f.echo = Some(i as u32 + 1);
        f.echo_time_ms = Some(5.0 * (i + 1) as f64);
    }
    let out = dir.path().join("bids");
    write_bids(&mapping(files), &out).unwrap();
    for echo in [1, 2] {
        assert!(out.join(format!("sub-01/anat/sub-01_echo-{echo}_part-phase_MEGRE.nii.gz")).exists());
    }
}

#[test]
fn echo_times_are_set_per_scan_or_for_all() {
    let mut files = Vec::new();
    for sub in ["1", "2"] {
        for (echo, role) in [(1, Role::Magnitude), (2, Role::Magnitude), (1, Role::Phase), (2, Role::Phase)] {
            let mut f = MappedFile::new(PathBuf::from(format!("/x/{sub}_{echo}_{role:?}.nii")), None, role);
            f.sub = sub.into();
            f.echo = Some(echo);
            files.push(f);
        }
    }
    let mut m = Mapping { field_strength_t: None, b0_dir: None, files, sources: BTreeMap::new() };
    let acqs = m.acquisitions();
    assert_eq!(acqs.len(), 2);
    assert!(same_echo_times(&acqs));
    m.set_echo_times(Some("sub-2"), &[5.0, 10.0]).unwrap();
    assert!(!same_echo_times(&m.acquisitions()));
    assert_eq!(m.acquisitions()[1].echo_times_ms, [Some(5.0), Some(10.0)]);
    assert!(m.set_echo_times(None, &[4.0]).is_err());
    m.set_echo_times(None, &[4.0, 8.0]).unwrap();
    assert!(same_echo_times(&m.acquisitions()));
    assert!(m.files.iter().all(|f| f.echo_time_ms == Some(4.0 * f.echo.unwrap() as f64)));
}

/// `path` written relative to the working directory, without changing it.
fn relative_to_cwd(path: &Path) -> PathBuf {
    let cwd = std::env::current_dir().unwrap();
    let up: PathBuf = cwd.components().skip(1).map(|_| "..").collect();
    up.join(path.strip_prefix("/").unwrap())
}

#[cfg(unix)]
#[test]
fn converting_into_the_images_own_folder_keeps_them() {
    let dir = tempfile::tempdir().unwrap();
    let bids = dir.path().join("bids");
    let anat = bids.join("sub-01/anat");
    fs::create_dir_all(&anat).unwrap();
    let (mag, phase) = (anat.join("sub-01_echo-1_part-mag_MEGRE.nii.gz"), anat.join("sub-01_echo-1_part-phase_MEGRE.nii.gz"));
    crate::testutils::write_magnitude(&mag);
    crate::testutils::write_phase(&phase);
    let link = dir.path().join("mag-link.nii.gz");
    std::os::unix::fs::symlink(&mag, &link).unwrap();
    let sizes = || [&mag, &phase].map(|p| fs::metadata(p).unwrap().len());
    let before = sizes();
    let m = mapping(vec![file(&link, Role::Magnitude, 1, Some(5.0)), file(&relative_to_cwd(&phase), Role::Phase, 1, Some(5.0))]);
    write_bids(&m, &bids).unwrap();
    assert_eq!(sizes(), before);
    assert_eq!(read_json(&anat.join("sub-01_echo-1_part-phase_MEGRE.json"))["MagneticFieldStrength"], 3.0);
}

#[test]
fn a_destination_that_is_another_input_is_refused_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let anat = dir.path().join("sub-01/anat");
    fs::create_dir_all(&anat).unwrap();
    let first = anat.join("sub-01_echo-1_part-phase_MEGRE.nii.gz");
    let other = dir.path().join("other.nii.gz");
    crate::testutils::write_phase(&first);
    crate::testutils::write_phase(&other);
    let before = fs::read(&first).unwrap();
    let m = mapping(vec![file(&first, Role::Phase, 2, Some(10.0)), file(&other, Role::Phase, 1, Some(5.0))]);
    let err = write_bids(&m, dir.path()).unwrap_err().to_string();
    assert!(err.contains("is itself an input"), "{err}");
    assert_eq!(fs::read(&first).unwrap(), before);
    assert!(!anat.join("sub-01_echo-2_part-phase_MEGRE.nii.gz").exists());
}
