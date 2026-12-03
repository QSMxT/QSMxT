use std::sync::atomic::AtomicUsize;
use std::sync::{mpsc, Arc};

use crate::cli::DicomConvertArgs;
use qsmxt_io::dicom;
use qsmxt_io::dicom::{convert::ConvertMessage, unique_target_label};
use qsmxt_io::error::QsmxtError;

/// `dicom-convert --dry-run --json`'s classification of `dicom_dir`, in-process.
pub(crate) fn plan_json(dicom_dir: &std::path::Path) -> serde_json::Value {
    let scanned = dicom::scan_dicom_directory(dicom_dir, Arc::new(AtomicUsize::new(0))).map_err(QsmxtError::Dicom);
    match scanned {
        Ok(session) => match session.unique_series() {
            unique if unique.is_empty() => serde_json::json!({ "series": [], "warnings": [format!("no DICOM series found in {}", dicom_dir.display())] }),
            unique => classification_json(&session, &unique, &qsmxt_engine::dicom::plan_session(&session)),
        },
        Err(e) => serde_json::json!({ "series": [], "warnings": [e.to_string()] }),
    }
}

/// Non-interactive DICOM → BIDS conversion. Scans the directory, auto-classifies
/// every series (best guess — same logic the TUI uses), prints the result, and
/// converts. Use `--dry-run` to preview the classification without converting.
pub fn execute(args: DicomConvertArgs) -> qsmxt_io::Result<()> {
    if !args.json {
        println!("Scanning {} for DICOM series...", args.dicom_dir.display());
    }
    let scanned = dicom::scan_dicom_directory(&args.dicom_dir, Arc::new(AtomicUsize::new(0)))
        .map_err(QsmxtError::Dicom)
        .and_then(|mut session| {
            if let Some(path) = &args.subject_map {
                let text = std::fs::read_to_string(path).map_err(|e| QsmxtError::Config(format!("--subject-map {}: {e}", path.display())))?;
                session.set_subject_labels_from(&text).map_err(|e| QsmxtError::Config(format!("--subject-map {}: {e}", path.display())))?;
            }
            set_subjects(&mut session, &args.subjects)?;
            Ok(session)
        })
        .and_then(|session| match session.unique_series() {
            unique if unique.is_empty() => Err(QsmxtError::Dicom(format!("no DICOM series found in {}", args.dicom_dir.display()))),
            unique => Ok((session, unique)),
        });
    if args.json {
        let json = match &scanned {
            Ok((session, unique)) => classification_json(session, unique, &qsmxt_engine::dicom::plan_session(session)),
            Err(e) => serde_json::json!({ "series": [], "warnings": [e.to_string()] }),
        };
        println!("{}", serde_json::to_string_pretty(&json).unwrap_or_default());
        return scanned.map(|_| ());
    }
    let (session, unique) = scanned?;

    let plans = qsmxt_engine::dicom::plan_session(&session);
    println!("\nDetected {} unique series (auto-classified):", unique.len());
    for line in classification_lines(&session, &unique, &plans) {
        println!("{line}");
    }
    println!("\nSubjects (--subject PATIENT=LABEL to rename):");
    for sub in &session.subjects {
        println!("  {} → sub-{}", sub.patient_id, sub.label());
    }
    for line in report_lines(&session.report) {
        println!("{line}");
    }

    if args.dry_run {
        println!("\n(dry run — not converting)");
        return Ok(());
    }

    println!("\nConverting to BIDS at {}...", args.output_dir.display());
    let (tx, rx) = mpsc::channel();
    let out = args.output_dir.clone();
    let options = dicom::convert::ConvertOptions { keep_dicom_uids: args.keep_dicom_uids };
    let handle = std::thread::spawn(move || {
        dicom::convert::convert_session_streaming(&session, &out, options, &tx);
    });

    let mut had_error = false;
    for msg in rx {
        match msg {
            ConvertMessage::Log(line) => println!("{}", line),
            ConvertMessage::Error(e) => {
                eprintln!("ERROR: {}", e);
                had_error = true;
            }
            ConvertMessage::Done { bids_dir } => {
                println!("\nBIDS written to {}", bids_dir.display());
            }
        }
    }
    let _ = handle.join();

    if had_error {
        return Err(QsmxtError::Dicom(
            "one or more series failed to convert (see errors above)".to_string(),
        ));
    }
    Ok(())
}

/// `--subject PATIENT=LABEL`: each patient's subject label.
fn set_subjects(session: &mut qsmxt_engine::dicom::DicomSession, given: &[String]) -> qsmxt_io::Result<()> {
    for pair in given {
        let (patient, label) = pair.split_once('=')
            .ok_or_else(|| QsmxtError::Config(format!("--subject {pair}: give PATIENT=LABEL")))?;
        session.set_subject_label(patient.trim(), Some(label)).map_err(|e| QsmxtError::Config(format!("--subject {pair}: {e}")))?;
    }
    Ok(())
}

/// One line per unique series: acquisition, description, type, echoes, coils, subjects, and the
/// name it gets.
pub fn classification_lines(session: &qsmxt_engine::dicom::DicomSession, unique: &[qsmxt_engine::dicom::UniqueSeries], plans: &[qsmxt_engine::dicom::SeriesPlan]) -> Vec<String> {
    unique
        .iter()
        .map(|g| {
            let s = session.series_ref(&g.refs[0]);
            let echo = match g.echo_times.as_slice() {
                [] => String::new(),
                [te] => format!(" TE={:.1}ms", te),
                tes => format!(" {}×TEs=[{:.1}…{:.1}]ms", tes.len(), tes[0], tes[tes.len() - 1]),
            };
            let n_subjects = g.subject_count();
            let subjects = if n_subjects > 1 { format!(" ×{} subjects", n_subjects) } else { String::new() };
            let coil = if s.coil_type == qsmxt_engine::dicom::CoilType::Uncombined {
                format!(" (uncombined, {} coils)", s.coil_groups.len())
            } else {
                String::new()
            };
            let target = plans.iter().find(|p| p.r == g.refs[0]).map(|p| unique_target_label(g, &p.target)).unwrap_or_default();
            let note = s.note.as_ref().map(|n| format!(" ({n})")).unwrap_or_default();
            format!(
                "  acq-{:<22} {:<26} [{}]{}{}{} -> {}{}",
                g.acq_name, s.description, s.series_type.label(), echo, coil, subjects, target, note
            )
        })
        .collect()
}

/// `--dry-run --json`: [`classification_lines`] and [`report_lines`] as data.
fn classification_json(session: &qsmxt_engine::dicom::DicomSession, unique: &[qsmxt_engine::dicom::UniqueSeries], plans: &[qsmxt_engine::dicom::SeriesPlan]) -> serde_json::Value {
    let series: Vec<serde_json::Value> = unique.iter().map(|g| {
        let s = session.series_ref(&g.refs[0]);
        let target = plans.iter().find(|p| p.r == g.refs[0]).map(|p| unique_target_label(g, &p.target));
        serde_json::json!({
            "acquisition": g.acq_name,
            "description": s.description,
            "type": s.series_type.label(),
            "echoes": g.echo_times.len(),
            "echo_times_ms": g.echo_times,
            "field_strength_t": s.magnetic_field_strength,
            "manufacturer": s.manufacturer,
            "uncombined_coils": (s.coil_type == qsmxt_engine::dicom::CoilType::Uncombined).then_some(s.coil_groups.len()),
            "subjects": g.subject_count(),
            "images": s.num_images,
            "bids_name": target,
            "note": s.note,
        })
    }).collect();
    let r = &session.report;
    // Each patient and the subject label it gets (`--subject` changes it).
    let subjects: Vec<serde_json::Value> = session.subjects.iter()
        .map(|sub| serde_json::json!({ "patient": sub.patient_id, "label": sub.label() }))
        .collect();
    serde_json::json!({
        "series": series, "subjects": subjects, "warnings": r.warnings, "notes": r.notes, "skipped": r.skipped, "not_dicom": r.not_dicom,
    })
}

/// The scan's warnings, notes and skipped series.
pub fn report_lines(r: &qsmxt_engine::dicom::ScanReport) -> Vec<String> {
    let mut out = Vec::new();
    if r.not_dicom > 0 {
        out.push(format!("\n{} file{} not DICOM and {} ignored.", r.not_dicom, if r.not_dicom == 1 { " is" } else { "s are" }, if r.not_dicom == 1 { "was" } else { "were" }));
    }
    if !r.skipped.is_empty() {
        out.push("\nNot images, not converted:".to_string());
        out.extend(r.skipped.iter().map(|s| format!("  {s}")));
    }
    if !r.notes.is_empty() {
        out.push("\nNotes:".to_string());
        out.extend(r.notes.iter().map(|s| format!("  {s}")));
    }
    if !r.warnings.is_empty() {
        out.push("\nWarnings:".to_string());
        out.extend(r.warnings.iter().map(|s| format!("  {s}")));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    use qsmxt_io::dicom::synth::write_fixture;
    use qsmxt_engine::dicom::plan_session;
    use qsmxt_io::dicom::scan_dicom_directory;

    #[test]
    fn convert_command_dry_run_lists_names() {
        let dir = tempfile::tempdir().unwrap();
        write_fixture("swi_qsm_and_magnitude", dir.path());
        let s = scan_dicom_directory(dir.path(), Arc::new(AtomicUsize::new(0))).unwrap();
        let plans = plan_session(&s);
        let lines = crate::commands::dicom::classification_lines(&s, &s.unique_series(), &plans);
        assert!(lines.iter().any(|l| l.contains("[Scanner QSM]") && l.contains("rec-scanner_Chimap")), "{lines:#?}");
    }
}
