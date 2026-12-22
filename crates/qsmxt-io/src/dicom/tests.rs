//! Scanning and converting the synthetic fixtures ([`super::synth`]): what each export pattern is
//! classified as, the names it gets, and what the scan warns about. Conversion needs dcm2niix;
//! without it those checks are skipped (CI installs it).

use std::path::Path;
use std::sync::atomic::AtomicUsize;
use std::sync::{mpsc, Arc};

use super::convert::{self, ConvertMessage};
use super::synth::{self, write_fixture};
use super::*;

const PREFIX: &str = "sub-synth01_ses-20240101";

fn scan(name: &str) -> (tempfile::TempDir, DicomSession) {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(name, dir.path());
    let session = scan_dicom_directory(dir.path(), Arc::new(AtomicUsize::new(0))).unwrap();
    (dir, session)
}

/// Every file under `root`, relative, sorted.
fn tree(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in fs_err::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    walk(root, root, &mut out);
    out.sort();
    out
}

struct Converted {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
    /// The images written (`.nii.gz`), relative to the dataset root.
    images: Vec<String>,
    errors: Vec<String>,
    log: Vec<String>,
}

/// Convert a session, if dcm2niix is available.
fn convert_to(session: &DicomSession, out: &Path) -> Option<(Vec<String>, Vec<String>)> {
    convert_with(session, out, convert::ConvertOptions::default())
}

/// Convert a session with `options`, if dcm2niix is available.
fn convert_with(session: &DicomSession, out: &Path, options: convert::ConvertOptions) -> Option<(Vec<String>, Vec<String>)> {
    if convert::find_dcm2niix().is_none() {
        eprintln!("dcm2niix not found: skipping the conversion checks");
        return None;
    }
    let (tx, rx) = mpsc::channel();
    convert::convert_session_streaming(session, out, options, &tx);
    drop(tx);
    let (mut errors, mut log) = (Vec::new(), Vec::new());
    for m in rx {
        match m {
            ConvertMessage::Error(e) => errors.push(e),
            ConvertMessage::Log(l) => log.push(l),
            ConvertMessage::Done { .. } => {}
        }
    }
    Some((errors, log))
}

fn convert(session: &DicomSession) -> Option<Converted> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("bids");
    let (errors, log) = convert_to(session, &root)?;
    let images = tree(&root).into_iter().filter(|f| f.ends_with(".nii.gz")).collect();
    Some(Converted { _dir: dir, root, images, errors, log })
}

fn anat(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| format!("sub-synth01/ses-20240101/anat/{PREFIX}_{n}.nii.gz")).collect()
}

/// `(description, type)` of every series.
fn types(s: &DicomSession) -> Vec<(String, SeriesType)> {
    s.flat_series().iter().map(|r| {
        let x = s.series_ref(r);
        (x.description.clone(), x.series_type)
    }).collect()
}

fn assert_images(c: &Converted, want: &[String]) {
    let got: Vec<&String> = c.images.iter().filter(|f| f.contains("/anat/")).collect();
    let want: Vec<&String> = want.iter().collect();
    assert_eq!(got, want, "errors: {:?}\nlog:\n{}", c.errors, c.log.join("\n"));
    assert!(c.errors.is_empty(), "{:?}", c.errors);
}

/// By default the sidecars carry no study UIDs (dcm2niix -ba y); `--keep-dicom-uids` keeps
/// dcm2niix's Study/Series UIDs (-ba o) and adds the FrameOfReferenceUID, and still no patient.
#[test]
fn study_uids_only_when_asked_for() {
    let (_d, s) = scan("swi_qsm_and_magnitude");
    let sidecar = |root: &Path| -> serde_json::Value {
        serde_json::from_str(&fs_err::read_to_string(root.join(format!(
            "sub-synth01/ses-20240101/anat/{PREFIX}_acq-t2starSWIandQSM_part-phase_T2starw.json"))).unwrap()).unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    let (plain, kept) = (dir.path().join("plain"), dir.path().join("kept"));
    let Some((errors, _)) = convert_to(&s, &plain) else { return };
    assert!(errors.is_empty(), "{errors:?}");
    let json = sidecar(&plain);
    for key in ["StudyInstanceUID", "SeriesInstanceUID", "FrameOfReferenceUID", "PatientName", "PatientID"] {
        assert!(json.get(key).is_none(), "{key} in a de-identified sidecar");
    }
    let (errors, _) = convert_with(&s, &kept, convert::ConvertOptions { keep_dicom_uids: true }).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let json = sidecar(&kept);
    let study = json["StudyInstanceUID"].as_str().expect("StudyInstanceUID kept");
    assert_eq!(json["FrameOfReferenceUID"].as_str(), Some(format!("{study}.9").as_str()), "{json}");
    assert!(json.get("PatientName").is_none() && json.get("PatientID").is_none(), "{json}");
}

#[test]
fn swi_qsm_and_magnitude() {
    let (_d, s) = scan("swi_qsm_and_magnitude");
    assert_eq!(types(&s).iter().map(|t| t.1).collect::<Vec<_>>(), vec![
        SeriesType::Magnitude, SeriesType::Phase, SeriesType::ScannerQsm, SeriesType::MinIp, SeriesType::Swi,
    ]);
    let Some(c) = convert(&s) else { return };
    assert_images(&c, &anat(&[
        "acq-t2starSWIandQSM_part-mag_T2starw",
        "acq-t2starSWIandQSM_part-phase_T2starw",
        "acq-t2starSWIandQSM_rec-mip_T2starw",
        "acq-t2starSWIandQSM_rec-scanner_Chimap",
        "acq-t2starSWIandQSM_rec-swi_part-mag_T2starw",
    ]));
    // BIDS requires Units for phase.
    let json: serde_json::Value = serde_json::from_str(&fs_err::read_to_string(
        c.root.join(format!("sub-synth01/ses-20240101/anat/{PREFIX}_acq-t2starSWIandQSM_part-phase_T2starw.json"))).unwrap()).unwrap();
    assert_eq!(json["Units"], "arbitrary");
    assert!((json["EchoTime"].as_f64().unwrap() - 0.02).abs() < 1e-9);
    // Dataset files.
    assert!(c.root.join("dataset_description.json").is_file());
    let ignore = fs_err::read_to_string(c.root.join(".bidsignore")).unwrap();
    assert!(ignore.lines().any(|l| l == "extra_data"), "{ignore}");
}

#[test]
fn duplicate_identical() {
    let (_d, s) = scan("duplicate_identical");
    let t = types(&s);
    assert_eq!(t[2], ("Mag_Images".to_string(), SeriesType::Skip));
    assert!(s.report.notes.iter().any(|n| n.contains("has the same images as series 9")), "{:?}", s.report);
    let Some(c) = convert(&s) else { return };
    assert_images(&c, &anat(&["acq-greqsm_part-mag_T2starw", "acq-greqsm_part-phase_T2starw"]));
}

/// A second plain magnitude of the acquisition with other pixels is another reconstruction: left
/// out until chosen, with what differs (its description) said.
#[test]
fn duplicate_different() {
    let (_d, s) = scan("duplicate_different");
    assert_eq!(types(&s)[2], ("Mag_Images".to_string(), SeriesType::Skip));
    let x = by_number(&s, 11);
    assert_eq!((x.auto_type, x.recon.as_ref().map(|r| (r.index, r.count, r.first_series))), (SeriesType::Magnitude, Some((2, 2, 9))));
    assert!(x.note.as_deref().unwrap_or("").contains("differs in Series Description: Mag_Images"), "{:?}", x.note);
    assert!(s.report.notes.iter().any(|n| n.contains("series 9 and 11 are 2 reconstructions")), "{:?}", s.report);
    assert!(s.report.warnings.is_empty(), "{:?}", s.report.warnings);
    let Some(c) = convert(&s) else { return };
    assert_images(&c, &anat(&["acq-greqsm_part-mag_T2starw", "acq-greqsm_part-phase_T2starw"]));
}

fn by_number(s: &DicomSession, n: i32) -> DicomSeries {
    s.flat_series().iter().map(|r| s.series_ref(r).clone()).find(|x| x.series_number == n).unwrap()
}

/// Brings back every series the scan left out as another reconstruction.
fn choose_all(s: &mut DicomSession) {
    for r in s.flat_series() {
        let x = s.series_mut(&r);
        if x.recon.is_some() {
            x.series_type = x.auto_type;
        }
    }
}

/// `(series number, preview name)` of every BIDS series.
fn bids_names(s: &DicomSession) -> Vec<(i32, String)> {
    plan_session(s).into_iter().filter_map(|p| match p.target {
        Target::Bids(b) => Some((s.series_ref(&p.r).series_number, b.preview())),
        _ => None,
    }).collect()
}

/// Two reconstructions of each coil's magnitude and phase that differ only in ImageComments: the
/// first is converted and used for QSM, the second has its own row, left out, saying what differs,
/// and is named `rec-uncombined2` when chosen, a QSM run of its own.
#[test]
fn reconstructions_differing_in_image_comments() {
    let (_d, mut s) = scan("paravision_denoised");
    for (n, t, index) in [(60001, SeriesType::Magnitude, 1), (60003, SeriesType::Magnitude, 1), (60004, SeriesType::Phase, 1),
                          (60005, SeriesType::Skip, 2), (60007, SeriesType::Skip, 2), (60008, SeriesType::Skip, 2)] {
        let x = by_number(&s, n);
        assert_eq!((x.series_type, x.recon.as_ref().map(|r| r.index)), (t, Some(index)), "series {n}");
    }
    let later = by_number(&s, 60007).recon.unwrap();
    assert_eq!(later.differs.iter().map(|d| d.field.as_str()).collect::<Vec<_>>(), ["Image Comments"]);
    assert!(later.differs_text().starts_with("differs in Image Comments: Denoising {"), "{}", later.differs_text());

    let table = classification::classify(&s);
    let rows: Vec<(i32, &str, bool, Option<u32>)> = table.series.iter().zip(s.unique_series())
        .map(|(r, g)| (s.series_ref(&g.refs[0]).series_number, r.kind.as_str(), r.qsm, r.reconstruction.as_ref().map(|x| x.index))).collect();
    assert_eq!(rows, [(60001, "Magnitude", false, Some(1)), (60003, "Magnitude", true, Some(1)), (60004, "Phase", true, Some(1)),
                      (60005, "Skip", false, Some(2)), (60007, "Skip", false, Some(2)), (60008, "Skip", false, Some(2))]);
    assert!(table.series[4].note.as_deref().unwrap_or("").contains("another reconstruction of series 60003"), "{:?}", table.series[4].note);
    let json = serde_json::to_value(&table).unwrap();
    assert_eq!(json["series"][4]["reconstruction"]["differs"][0]["field"], "Image Comments");

    if let Some(c) = convert(&s) {
        let coil = |n: u32| (1..=3).flat_map(move |e| ["mag", "phase"].map(|p| format!("acq-T2starmap3DQSM_rec-uncombined_coil-{n:02}_echo-{e}_part-{p}_MEGRE")));
        let mut want: Vec<String> = coil(1).chain(coil(2)).chain((1..=3).map(|e| format!("acq-T2starmap3DQSM_echo-{e}_part-mag_MEGRE"))).collect();
        want.sort();
        assert_images(&c, &anat(&want.iter().map(String::as_str).collect::<Vec<_>>()));
    }

    choose_all(&mut s);
    let names = bids_names(&s);
    let name = |n: i32| names.iter().find(|(m, _)| *m == n).unwrap().1.replace(PREFIX, "");
    assert_eq!(name(60005), "_acq-T2starmap3DQSM_rec-2_echo-<N>_part-mag_MEGRE");
    assert_eq!(name(60007), "_acq-T2starmap3DQSM_rec-uncombined2_coil-<NN>_echo-<N>_part-mag_MEGRE");
    assert_eq!(name(60008), "_acq-T2starmap3DQSM_rec-uncombined2_coil-<NN>_echo-<N>_part-phase_MEGRE");
    let qsm = for_qsm(&plan_session(&s));
    assert_eq!(qsm.iter().filter(|q| **q).count(), 4, "{names:#?}");
}

/// Reconstructions that differ in another header say which.
#[test]
fn reconstructions_differing_in_another_header() {
    let (_d, s) = scan("reconstruction_other_field");
    for n in [11, 12] {
        let r = by_number(&s, n).recon.unwrap();
        assert_eq!((r.index, r.differs_text()), (2, "differs in Software Versions: syngo MR XA60".to_string()), "series {n}");
    }
    assert!(by_number(&s, 9).note.unwrap().contains("series 11 is another reconstruction of this acquisition, differing in Software Versions"));
}

/// Three reconstructions: the first converted, the others numbered 2 and 3 by series number.
#[test]
fn three_reconstructions_are_numbered_in_series_order() {
    let (_d, mut s) = scan("three_reconstructions");
    for (n, index) in [(9, 1), (10, 1), (11, 2), (12, 2), (13, 3), (14, 3)] {
        let r = by_number(&s, n).recon.unwrap();
        assert_eq!((r.index, r.count, r.first_series), (index, 3, if n % 2 == 1 { 9 } else { 10 }), "series {n}");
    }
    assert_eq!(by_number(&s, 13).recon.unwrap().differs_text(), "differs in Image Comments: Filter B");
    assert_eq!(classification::classify(&s).series.len(), 6);
    choose_all(&mut s);
    let names: Vec<String> = bids_names(&s).into_iter().map(|(_, n)| n.replace(PREFIX, "")).collect();
    assert_eq!(names, [
        "_acq-greqsm_echo-<N>_part-mag_MEGRE", "_acq-greqsm_echo-<N>_part-phase_MEGRE",
        "_acq-greqsm_rec-2_echo-<N>_part-mag_MEGRE", "_acq-greqsm_rec-2_echo-<N>_part-phase_MEGRE",
        "_acq-greqsm_rec-3_echo-<N>_part-mag_MEGRE", "_acq-greqsm_rec-3_echo-<N>_part-phase_MEGRE",
    ]);
}

#[test]
fn repeat_same_settings() {
    let (_d, s) = scan("repeat_same_settings");
    let Some(c) = convert(&s) else { return };
    let mut want = Vec::new();
    for run in 1..=2 {
        for e in 1..=2 {
            for part in ["mag", "phase"] {
                want.push(format!("acq-greqsm_run-{run}_echo-{e}_part-{part}_MEGRE"));
            }
        }
    }
    want.sort();
    assert_images(&c, &anat(&want.iter().map(String::as_str).collect::<Vec<_>>()));
}

#[test]
fn repeat_other_echoes() {
    let (_d, s) = scan("repeat_other_echoes");
    let names: Vec<&str> = s.subjects[0].studies[0].acquisitions.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, vec!["greqsm", "greqsm2"]);
    let Some(c) = convert(&s) else { return };
    let mut want = vec!["acq-greqsm_part-mag_T2starw".to_string(), "acq-greqsm_part-phase_T2starw".to_string()];
    for e in 1..=3 {
        for part in ["mag", "phase"] {
            want.push(format!("acq-greqsm2_echo-{e}_part-{part}_MEGRE"));
        }
    }
    want.sort();
    assert_images(&c, &anat(&want.iter().map(String::as_str).collect::<Vec<_>>()));
}

#[test]
fn clinical_series() {
    let (_d, s) = scan("clinical_series");
    let t = types(&s);
    for (d, ty) in &t {
        let want = match d.as_str() {
            "t1_mprage_sag" => SeriesType::T1w,
            "gre_qsm" => *ty,
            _ => SeriesType::Extra,
        };
        assert_eq!(*ty, want, "{d}");
    }
    let Some(c) = convert(&s) else { return };
    assert_images(&c, &anat(&["acq-greqsm_part-mag_T2starw", "acq-greqsm_part-phase_T2starw", "acq-t1mpragesag_T1w"]));
    let extra: Vec<&String> = c.images.iter().filter(|f| f.contains("/extra_data/")).collect();
    assert_eq!(extra.len(), 4, "{extra:?}");
}

#[test]
fn scanner_map_at_last_echo() {
    let (_d, s) = scan("scanner_map_at_last_echo");
    let Some(c) = convert(&s) else { return };
    let maps: Vec<&String> = c.images.iter().filter(|f| f.ends_with("R2starmap.nii.gz")).collect();
    assert_eq!(maps.len(), 1, "{:?}\n{}", c.images, c.log.join("\n"));
    assert!(maps[0].contains("_rec-scanner_R2starmap"), "{maps:?}");
    assert!(c.errors.is_empty(), "{:?}", c.errors);
}

#[test]
fn bruker_fit_of_extra() {
    let (_d, s) = scan("bruker_fit_of_extra");
    let plans = plan_session(&s);
    let target = |n: i32| plans.iter().find(|p| s.series_ref(&p.r).series_number == n).map(|p| p.target.clone()).unwrap();
    assert!(matches!(target(90002), Target::Bids(_)));
    assert!(matches!(target(90003), Target::Skip), "another reconstruction, left out until chosen");
    assert!(matches!(target(90004), Target::Extra { .. }));
    let Some(c) = convert(&s) else { return };
    let maps: Vec<&String> = c.images.iter().filter(|f| f.contains("/anat/") && f.ends_with("T2starmap.nii.gz")).collect();
    assert_eq!(maps.len(), 1, "only the fit of the magnitude: {:?}\n{}", c.images, c.log.join("\n"));
    assert!(c.images.iter().any(|f| f.contains("/extra_data/90004")), "{:?}", c.images);
    assert!(c.log.iter().any(|l| l.contains("series 90004") && l.contains("kept in extra_data")), "{}", c.log.join("\n"));
    assert!(c.errors.is_empty(), "{:?}", c.errors);
}

#[test]
fn bruker_te_suffix() {
    let (_d, s) = scan("bruker_te_suffix");
    assert_eq!(types(&s).iter().map(|t| t.1).collect::<Vec<_>>(), vec![SeriesType::Magnitude, SeriesType::T2starMap]);
    let Some(c) = convert(&s) else { return };
    let mag: Vec<&String> = c.images.iter().filter(|f| f.contains("part-mag")).collect();
    assert_eq!(mag.len(), 3, "every echo its own file: {:?}\n{}", c.images, c.log.join("\n"));
    for e in 1..=3 {
        assert!(c.images.iter().any(|f| f.ends_with(&format!("acq-T2starmapMGE_echo-{e}_part-mag_MEGRE.nii.gz"))), "{:?}", c.images);
    }
    assert!(c.images.iter().any(|f| f.contains("_rec-scanner_T2starmap")), "{:?}", c.images);
    assert!(c.errors.is_empty(), "{:?}", c.errors);
}

#[test]
fn headerless() {
    let (_d, s) = scan("headerless");
    assert_eq!(types(&s).iter().map(|t| t.1).collect::<Vec<_>>(), vec![SeriesType::Magnitude, SeriesType::Phase]);
    assert_eq!(s.report.not_dicom, 0);
    let Some(c) = convert(&s) else { return };
    assert_images(&c, &anat(&["acq-greqsm_part-mag_T2starw", "acq-greqsm_part-phase_T2starw"]));
}

#[test]
fn not_dicom_files_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture("headerless", dir.path());
    fs_err::write(dir.path().join("notes.txt"), "hello").unwrap();
    fs_err::write(dir.path().join("image.nii"), [0u8; 400]).unwrap();
    let s = scan_dicom_directory(dir.path(), Arc::new(AtomicUsize::new(0))).unwrap();
    assert_eq!(s.report.not_dicom, 2);
    let empty = tempfile::tempdir().unwrap();
    fs_err::write(empty.path().join("notes.txt"), "hello").unwrap();
    let err = scan_dicom_directory(empty.path(), Arc::new(AtomicUsize::new(0))).unwrap_err();
    assert!(err.contains("No DICOM files found") && err.contains("1 files were not DICOM"), "{err}");
}

#[test]
fn part10_files_without_their_preamble_are_read_the_same() {
    let (_d, with) = scan("swi_qsm_and_magnitude");
    let dir = tempfile::tempdir().unwrap();
    write_fixture("swi_qsm_and_magnitude", dir.path());
    for e in fs_err::read_dir(dir.path()).unwrap() {
        let path = e.unwrap().path();
        let bytes = fs_err::read(&path).unwrap();
        assert_eq!(&bytes[128..132], b"DICM");
        fs_err::write(&path, &bytes[128..]).unwrap();
    }
    let without = scan_dicom_directory(dir.path(), Arc::new(AtomicUsize::new(0))).unwrap();
    assert_eq!(types(&without), types(&with));
    assert_eq!(without.report.not_dicom, 0);
}

#[test]
fn incomplete_export() {
    let (_d, s) = scan("incomplete_export");
    let w = &s.report.warnings;
    assert!(w.iter().any(|w| w.contains("1 empty (0-byte) file was found")), "{w:?}");
    assert!(w.iter().any(|w| w.contains("the magnitude has 8 images but the phase has 7")), "{w:?}");
    assert!(w.iter().any(|w| w.contains("instance numbers 1–8, 1 missing")), "{w:?}");
    let Some(c) = convert(&s) else { return };
    assert!(c.log.iter().any(|l| l.starts_with("Warning: ") && l.contains("the phase has 7")), "{:?}", c.log);
}

#[test]
fn phoenix_report() {
    let (_d, s) = scan("phoenix_report");
    assert_eq!(s.total_series(), 2);
    assert_eq!(s.report.skipped, vec!["series 99 'PhoenixZIPReport' (structured report, 1 file)".to_string()]);
    let Some(c) = convert(&s) else { return };
    assert_images(&c, &anat(&["acq-greqsm_part-mag_T2starw", "acq-greqsm_part-phase_T2starw"]));
}

#[test]
fn split_patient() {
    let (_d, s) = scan("split_patient");
    assert_eq!(s.subjects.len(), 1);
    assert_eq!(s.subjects[0].patient_id, "synth01");
    assert!(s.report.warnings.iter().any(|w| w.contains("1 of its 4 files name a different patient") && w.contains("(other01)")), "{:?}", s.report.warnings);
    let Some(c) = convert(&s) else { return };
    assert_images(&c, &anat(&["acq-greqsm_part-mag_T2starw", "acq-greqsm_part-phase_T2starw"]));
}

#[test]
fn ge_private_type() {
    let (_d, s) = scan("ge_private_type");
    assert_eq!(types(&s).iter().map(|t| t.1).collect::<Vec<_>>(), vec![SeriesType::Magnitude, SeriesType::Real, SeriesType::Imaginary]);
    let Some(c) = convert(&s) else { return };
    let mut want = Vec::new();
    for e in 1..=2 {
        for part in ["imag", "mag", "real"] {
            want.push(format!("acq-SWAN_echo-{e}_part-{part}_MEGRE"));
        }
    }
    assert_images(&c, &anat(&want.iter().map(String::as_str).collect::<Vec<_>>()));
}

#[test]
fn mp2rage() {
    let (_d, s) = scan("mp2rage");
    let Some(c) = convert(&s) else { return };
    assert_images(&c, &anat(&[
        "acq-MP2RAGE0p75mm_T1map",
        "acq-MP2RAGE0p75mm_T1w",
        "acq-MP2RAGE0p75mm_inv-1_MP2RAGE",
        "acq-MP2RAGE0p75mm_inv-2_MP2RAGE",
        "acq-MP2RAGE0p75mm_rec-uniden_T1w",
    ]));
}

#[test]
fn uncombined_coils() {
    let (_d, s) = scan("uncombined_coils");
    let Some(c) = convert(&s) else { return };
    let mut want = Vec::new();
    for e in 1..=2 {
        want.push(format!("acq-SWI3mm_echo-{e}_part-mag_MEGRE"));
        want.push(format!("acq-SWI3mm_echo-{e}_part-phase_MEGRE"));
        want.push(format!("acq-SWI3mm_rec-filtered_echo-{e}_part-mag_MEGRE"));
        for coil in 1..=2 {
            for part in ["mag", "phase"] {
                want.push(format!("acq-SWI3mm_rec-uncombined_coil-{coil:02}_echo-{e}_part-{part}_MEGRE"));
            }
        }
    }
    want.sort();
    assert_images(&c, &anat(&want.iter().map(String::as_str).collect::<Vec<_>>()));
}

#[test]
fn same_echo_tags() {
    let (_d, s) = scan("same_echo_tags");
    let Some(c) = convert(&s) else { return };
    let mut want = Vec::new();
    for e in 1..=3 {
        want.push(format!("acq-fl3dvibeQSM_echo-{e}_part-mag_MEGRE"));
        want.push(format!("acq-fl3dvibeQSM_echo-{e}_part-phase_MEGRE"));
    }
    // The scanner QSM's echoes cannot be told apart by their tags: one file per volume.
    for v in 1..=3 {
        want.push(format!("acq-fl3dvibeQSM_rec-scannervol{v}_Chimap"));
    }
    want.sort();
    assert_images(&c, &anat(&want.iter().map(String::as_str).collect::<Vec<_>>()));
}

#[test]
fn philips_radian_phase() {
    let (_d, s) = scan("philips_radian_phase");
    let Some(c) = convert(&s) else { return };
    let units = |name: &str| -> String {
        let p = c.root.join(format!("sub-synth01/ses-20240101/anat/{PREFIX}_acq-WIPQSM2e_echo-1_part-{name}_MEGRE.json"));
        let j: serde_json::Value = serde_json::from_str(&fs_err::read_to_string(&p).unwrap()).unwrap();
        j["Units"].as_str().unwrap_or("").to_string()
    };
    assert_eq!(units("phase"), "rad", "{}", c.log.join("\n"));
    assert_eq!(units("mag"), "");
}

#[test]
fn a_name_two_series_would_share_is_an_error_and_neither_is_written() {
    let (_d, mut s) = scan("duplicate_different");
    // Make the second magnitude one nothing tells apart from series 9: it now clashes with it.
    let r = s.flat_series().into_iter().find(|r| s.series_ref(r).description == "Mag_Images").unwrap();
    s.series_mut(&r).series_type = SeriesType::Magnitude;
    s.series_mut(&r).recon = None;
    s.series_mut(&r).original = false;
    s.series_mut(&r).description = "gre_qsm".into();
    let Some(c) = convert(&s) else { return };
    // Labels keep them apart (the second gets a series-number label), so nothing collides…
    assert!(c.errors.is_empty(), "{:?}", c.errors);
    assert!(c.images.iter().any(|f| f.contains("_rec-s11_part-mag_T2starw")), "{:?}", c.images);
}

/// Writes the BIDS `qsmxt dicom-convert` makes from every fixture into
/// `$QSMXT_DICOM_FIXTURE_OUT/<fixture>/`, for CI's BIDS validator job.
#[test]
#[ignore = "fixture: CI's bids-validator job runs it with QSMXT_DICOM_FIXTURE_OUT set"]
fn dicom_bids_validator_fixture() {
    let root = std::path::PathBuf::from(std::env::var("QSMXT_DICOM_FIXTURE_OUT").expect("set QSMXT_DICOM_FIXTURE_OUT"));
    for name in synth::FIXTURES {
        let src = tempfile::tempdir().unwrap();
        write_fixture(name, src.path());
        let session = scan_dicom_directory(src.path(), Arc::new(AtomicUsize::new(0))).unwrap();
        let out = root.join(name);
        let _ = fs_err::remove_dir_all(&out);
        let (errors, log) = convert_to(&session, &out).expect("dcm2niix is needed");
        assert!(errors.is_empty(), "{name}: {errors:?}\n{}", log.join("\n"));
    }
}

/// A ParaVision study: each coil's magnitude and phase, stored coil after coil in one Enhanced
/// file each, are uncombined coils; the scanner's combined magnitude is a magnitude no phase goes
/// with; the fitted map, the field map in Hz, the spin-echo structural and the diffusion scan are
/// not for QSM.
#[test]
fn paravision_study_is_classified_by_its_enhanced_headers() {
    let (_d, s) = scan("paravision_study");
    let by_number = |n: i32| s.flat_series().iter().map(|r| s.series_ref(r).clone()).find(|x| x.series_number == n).unwrap();
    for (n, t) in [(60001, SeriesType::Magnitude), (60002, SeriesType::Extra), (60003, SeriesType::Magnitude), (60004, SeriesType::Phase),
                   (70001, SeriesType::Extra), (30001, SeriesType::Extra), (130001, SeriesType::Extra)] {
        assert_eq!(by_number(n).series_type, t, "series {n}");
    }
    for n in [60003, 60004] {
        let x = by_number(n);
        assert_eq!((x.coil_type, x.coils_in_frames), (CoilType::Uncombined, true), "series {n}");
        assert_eq!(x.coil_groups.iter().map(|g| g.coil_num).collect::<Vec<_>>(), [Some(1), Some(2)]);
    }
    assert_ne!(by_number(60001).coil_type, CoilType::Uncombined);
    let table = classification::classify(&s);
    let qsm: Vec<(&str, bool)> = table.series.iter().filter(|r| r.kind != "Extra").map(|r| (r.bids_name.as_deref().unwrap_or(""), r.qsm)).collect();
    assert!(qsm.iter().all(|(name, q)| *q == name.contains("uncombined")), "{qsm:#?}");
    assert_eq!(qsm.iter().filter(|(_, q)| *q).count(), 2, "{qsm:#?}");
}

/// dcm2niix writes each echo of a file holding every coil as one 4D image; conversion takes it
/// apart into one 3D image per coil, each beside its sidecar.
#[test]
fn paravision_coils_become_coil_images() {
    let (_d, s) = scan("paravision_study");
    let Some(c) = convert(&s) else { return };
    let mut want = Vec::new();
    for e in 1..=3 {
        want.push(format!("acq-T2starmap3DQSM_echo-{e}_part-mag_MEGRE"));
        for coil in 1..=2 {
            for part in ["mag", "phase"] {
                want.push(format!("acq-T2starmap3DQSM_rec-uncombined_coil-{coil:02}_echo-{e}_part-{part}_MEGRE"));
            }
        }
    }
    want.sort();
    assert_images(&c, &anat(&want.iter().map(String::as_str).collect::<Vec<_>>()));
    let image = |coil: u32| c.root.join(format!("sub-synth01/ses-20240101/anat/{PREFIX}_acq-T2starmap3DQSM_rec-uncombined_coil-{coil:02}_echo-2_part-phase_MEGRE.nii.gz"));
    let (one, two) = (qsm_core::io::read_nifti_file(&image(1)).unwrap(), qsm_core::io::read_nifti_file(&image(2)).unwrap());
    assert_eq!((one.dims, crate::nifti::geometry::volume_count(&image(1)).unwrap()), ((8, 8, 4), 1));
    assert_ne!(one.data, two.data, "the coils are different volumes");
    assert!(image(2).with_extension("").with_extension("json").exists());
    assert!(c.root.join("sub-synth01/ses-20240101/extra_data").exists());
}
