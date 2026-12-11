//! A DICOM folder's classification as data: `qsmxt dicom-convert --dry-run --json` prints it, and
//! the TUI's Convert task draws its Series table from it, so both show the same thing.

use serde::Serialize;

use qsmxt_engine::dicom::{for_qsm, plan_session, CoilType, DicomSession, Reconstruction, SeriesType, UniqueSeries};

use super::unique_target_label;

/// One unique series (shared by every subject that has it).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SeriesRow {
    pub acquisition: String,
    pub description: String,
    /// Its type's label ([`SeriesType::label`]): what it becomes, or `Skip`.
    #[serde(rename = "type")]
    pub kind: String,
    pub echoes: usize,
    pub echo_times_ms: Vec<f64>,
    pub field_strength_t: Option<f64>,
    pub manufacturer: String,
    /// The coils of an uncombined series.
    pub uncombined_coils: Option<usize>,
    pub subjects: usize,
    pub images: usize,
    /// The BIDS name it gets (none when it is not converted).
    pub bids_name: Option<String>,
    /// Why it was classified so, or what to check.
    pub note: Option<String>,
    /// Whether `qsmxt run` reconstructs QSM from it ([`for_qsm`]): the phase of a run, its
    /// magnitude, or a real/imaginary pair. Other series are converted but not used for QSM.
    pub qsm: bool,
    /// Its place among several reconstructions of one acquisition: which one it is, of how many,
    /// and the headers that differ. Only the first is converted unless another is chosen.
    pub reconstruction: Option<Reconstruction>,
}

/// A patient and the subject label its scans get.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubjectRow {
    pub patient: String,
    pub label: String,
}

/// The whole classification, with the scan's report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Classification {
    pub series: Vec<SeriesRow>,
    pub subjects: Vec<SubjectRow>,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
    pub skipped: Vec<String>,
    pub not_dicom: usize,
}

/// The classification of `session`: one row per unique series ([`DicomSession::unique_series`],
/// in that order), each patient's label, and the scan's warnings, notes and what it left out.
pub fn classify(session: &DicomSession) -> Classification {
    let unique = session.unique_series();
    let plans = plan_session(session);
    let qsm = for_qsm(&plans);
    let series = unique.iter().map(|g| row(session, g, &plans, &qsm)).collect();
    let r = &session.report;
    Classification {
        series,
        subjects: session.subjects.iter().map(|s| SubjectRow { patient: s.patient_id.clone(), label: s.label().to_string() }).collect(),
        warnings: r.warnings.clone(),
        notes: r.notes.clone(),
        skipped: r.skipped.clone(),
        not_dicom: r.not_dicom,
    }
}

fn row(session: &DicomSession, g: &UniqueSeries, plans: &[qsmxt_engine::dicom::SeriesPlan], qsm: &[bool]) -> SeriesRow {
    let s = session.series_ref(&g.refs[0]);
    SeriesRow {
        acquisition: g.acq_name.clone(),
        description: s.description.clone(),
        kind: s.series_type.label().to_string(),
        echoes: g.echo_times.len(),
        echo_times_ms: g.echo_times.clone(),
        field_strength_t: s.magnetic_field_strength,
        manufacturer: s.manufacturer.clone(),
        uncombined_coils: (s.coil_type == CoilType::Uncombined).then_some(s.coil_groups.len()),
        subjects: g.subject_count(),
        images: s.num_images,
        bids_name: plans.iter().find(|p| p.r == g.refs[0]).map(|p| unique_target_label(g, &p.target)),
        note: s.note.clone(),
        qsm: plans.iter().zip(qsm).any(|(p, &q)| q && g.refs.contains(&p.r)),
        reconstruction: s.recon.clone(),
    }
}

impl SeriesRow {
    /// Whether it is left out of the conversion.
    pub fn skipped(&self) -> bool {
        self.kind == SeriesType::Skip.label()
    }
}
