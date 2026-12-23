//! Export final QSM maps as DICOM series.
//!
//! When `--export-dicom` is enabled, each completed run's final NIfTI maps are
//! additionally written as a DICOM series (one instance per axial slice) under
//! `sub-X/[ses-Y/]extra_files/<basename>_<suffix>_dicoms/`.
//!
//! The DICOMs are written as *MR Image Storage* instances, synthesized from the
//! output volume plus the run's geometry and acquisition metadata. Floating-point
//! map values are linearly rescaled into 16-bit integers with
//! `RescaleSlope`/`RescaleIntercept` so a viewer recovers the true values (e.g.
//! susceptibility in ppm).
//!
//! When `--source-dicom <dir>` is given, patient/study identity (PatientID,
//! StudyInstanceUID, FrameOfReferenceUID, etc.) is inherited from a representative
//! original DICOM so the derived series slot alongside the source study in a PACS.
//! Otherwise that identity is synthesized (patient fields left empty; a stable
//! StudyInstanceUID is derived from the subject/session). New Series/SOP UIDs are
//! always generated — these are distinct derived series.
//!
//! The run's segmentation goes out as a DICOM Segmentation object referencing the χ series
//! ([`seg`]).

mod geometry;
mod identity;
mod seg;

use std::hash::{Hash, Hasher};
use std::path::Path;

use dicom::core::value::PrimitiveValue;
use dicom::core::{DataElement, VR};
use dicom::dictionary_std::{tags, uids};
use dicom::object::meta::FileMetaTableBuilder;
use dicom::object::InMemDicomObject;
use log::{info, warn};

use self::geometry::SliceGeometry;
use self::identity::{build_identity, DicomIdentity};
use crate::bids::derivatives::DerivativeOutputs;
use crate::bids::discovery::QsmRun;
use crate::error::QsmxtError;
use qsm_core::io;

/// Root OID prefix for synthesized UIDs. `2.25` is the DICOM-sanctioned arc for
/// UUID-derived UIDs; we substitute a stable hash of the run identity so repeat
/// exports of the same run are reproducible.
const UID_ROOT: &str = "2.25";

/// Options controlling DICOM export for a run.
pub struct DicomExportOptions<'a> {
    /// Export the SWI and minIP maps if present.
    pub export_swi: bool,
    /// Export SWI's filtered phase (`desc-swi_phase`) if present.
    pub export_swi_phase: bool,
    /// Export the SMWI maps and their minIPs (paramagnetic and diamagnetic) if present.
    pub export_smwi: bool,
    /// Export the T2* map if present.
    pub export_t2star: bool,
    /// Export the R2* map if present.
    pub export_r2star: bool,
    /// Export the R2 map (from MESE) if present.
    pub export_r2: bool,
    /// Export the R2' map if present.
    pub export_r2prime: bool,
    /// Export the chi-separation maps (paramagnetic / diamagnetic / total) if present.
    pub export_chisep: bool,
    /// Optional source DICOM directory to inherit patient/study identity from.
    pub source_dicom: Option<&'a Path>,
    /// Optional subset of map suffixes to export (case-insensitive tokens like
    /// `magnitude`, `chimap`, `swi`, `minip`, `desc-swi_phase`, `desc-paramagnetic_smwi`, `desc-paramagneticsmwi_minip` (and
    /// the diamagnetic pair), `t2starmap`, `r2starmap`, `r2map`, `r2primemap`,
    /// `desc-paramagnetic_chimap`, `desc-diamagnetic_chimap`, `desc-total_chimap`, `dseg`).
    /// `None` = all produced.
    pub outputs_filter: Option<&'a [String]>,
    /// Export the segmentation as a DICOM SEG, when the run makes or reads one.
    pub segmentation: Option<SegmentationExport>,
}

/// How the run's segmentation is to be described in its DICOM SEG.
pub struct SegmentationExport {
    /// The labels are SynthSeg's FreeSurfer ids, which have standard codes; otherwise (a supplied
    /// segmentation) each label is coded generically and named from the `dseg.tsv`.
    pub synthseg: bool,
    /// What made it: "SynthSeg 1.0", or the derivatives tool a supplied one came from.
    pub algorithm: String,
}

/// The SMWI series' suffixes, (SMWI, its minIP), paramagnetic then diamagnetic: the published
/// names' tails ([`qsmxt_engine::bids::naming::smwi`], `smwi_minip`).
const SMWI_SUFFIXES: [(&str, &str); 2] = [
    ("desc-paramagnetic_smwi", "desc-paramagneticsmwi_minIP"),
    ("desc-diamagnetic_smwi", "desc-diamagneticsmwi_minIP"),
];

/// A final map eligible for DICOM export.
struct MapExport {
    /// BIDS suffix (also used in the output folder name), e.g. "Chimap".
    suffix: &'static str,
    /// Path to the final NIfTI, if it exists.
    path: std::path::PathBuf,
    /// Human-readable series description.
    description: String,
}

/// Export all enabled final maps for a completed run as DICOM series.
///
/// Geometry (dims, voxel size, affine) is read from each output NIfTI so it
/// reflects any resampling applied during processing; acquisition metadata
/// (echo time, field strength) comes from the run.
///
/// Returns how many series were written: none when no map it was set to export exists. Errors
/// from a single map are propagated; callers may choose to treat DICOM export as best-effort (see
/// the runner hook).
pub fn export_run_dicoms(
    run: &QsmRun,
    output: &DerivativeOutputs,
    opts: &DicomExportOptions,
) -> crate::Result<usize> {
    let key = &run.key;
    // The names the run published under (its working space, when it stayed there).
    let output = &output.published(key);
    let mut maps: Vec<MapExport> = vec![
        MapExport { suffix: "magnitude", path: output.magnitude_path(key), description: "QSMxT magnitude".to_string() },
        MapExport { suffix: "Chimap", path: output.qsm_path(key), description: "QSMxT Chimap".to_string() },
    ];
    if opts.export_swi {
        maps.push(MapExport { suffix: "swi", path: output.swi_path(key), description: "QSMxT SWI".to_string() });
        maps.push(MapExport { suffix: "minIP", path: output.swi_mip_path(key), description: "QSMxT SWI minIP".to_string() });
    }
    if opts.export_swi_phase {
        maps.push(MapExport {
            suffix: "desc-swi_phase", path: output.swi_phase_path(key), description: "QSMxT SWI filtered phase".to_string(),
        });
    }
    if opts.export_smwi {
        use qsmxt_engine::store::Contrast;
        for (contrast, name) in [(Contrast::Paramagnetic, "paramagnetic"), (Contrast::Diamagnetic, "diamagnetic")] {
            let (smwi, minip) = SMWI_SUFFIXES[usize::from(contrast == Contrast::Diamagnetic)];
            maps.push(MapExport { suffix: smwi, path: output.smwi_path(key, contrast), description: format!("QSMxT {name} SMWI") });
            maps.push(MapExport { suffix: minip, path: output.smwi_mip_path(key, contrast), description: format!("QSMxT {name} SMWI minIP") });
        }
    }
    if opts.export_t2star {
        maps.push(MapExport { suffix: "T2starmap", path: output.t2star_path(key), description: "QSMxT T2* map".to_string() });
    }
    if opts.export_r2star {
        maps.push(MapExport { suffix: "R2starmap", path: output.r2star_path(key), description: "QSMxT R2* map".to_string() });
    }
    if opts.export_r2 {
        maps.push(MapExport { suffix: "R2map", path: output.r2_path(key), description: "QSMxT R2 map".to_string() });
    }
    if opts.export_r2prime {
        maps.push(MapExport { suffix: "R2primemap", path: output.r2prime_path(key), description: "QSMxT R2' map".to_string() });
    }
    if opts.export_chisep {
        maps.push(MapExport { suffix: "desc-paramagnetic_Chimap", path: output.chi_para_path(key), description: "QSMxT paramagnetic chi".to_string() });
        maps.push(MapExport { suffix: "desc-diamagnetic_Chimap", path: output.chi_dia_path(key), description: "QSMxT diamagnetic chi".to_string() });
        maps.push(MapExport { suffix: "desc-total_Chimap", path: output.chi_sep_total_path(key), description: "QSMxT total chi".to_string() });
    }

    // Apply the optional output subset filter.
    if let Some(filter) = opts.outputs_filter {
        maps.retain(|m| suffix_selected(m.suffix, filter));
    }

    // Build the shared identity — inherited from source DICOM or synthesized.
    let identity = build_identity(run, opts.source_dicom);
    let field_strength = run.magnetic_field_strength;
    let first_te = run.echo_times.first().copied();

    let mut written = 0;
    let mut exported: Vec<(&'static str, &Path)> = Vec::new();
    for map in &maps {
        if !map.path.exists() {
            continue;
        }
        let dir = output.dicom_dir(key, map.suffix);
        let n = export_map(ExportMap {
            nifti_path: &map.path,
            out_dir: &dir,
            description: &map.description,
            suffix: map.suffix,
            identity: &identity,
            field_strength,
            first_te,
            key,
        })?;
        info!("{}: -> {} ({} slices)", key, dir.display(), n);
        written += 1;
        exported.push((map.suffix, map.path.as_path()));
    }

    if let Some(seg) = &opts.segmentation {
        let selected = opts.outputs_filter.is_none_or(|f| suffix_selected("dseg", f));
        let dseg = output.dseg_path(key);
        if selected && dseg.exists() && export_segmentation(key, output, seg, &dseg, &identity, &exported) {
            written += 1;
        }
    }

    Ok(written)
}

/// The series a DICOM SEG may be drawn on, in the order it prefers them: the magnitude the
/// segmentation is usually made from, then χ, then the other maps. Projections (minIPs) are not
/// the slices a segmentation was cut from, so they are not among them. The published maps share
/// one grid, so the first of these the run exports is the reference.
pub const SEG_REFERENCES: [&str; 12] = [
    "magnitude", "Chimap", "swi", "T2starmap", "R2starmap", "R2map", "R2primemap",
    "desc-paramagnetic_Chimap", "desc-diamagnetic_Chimap", "desc-total_Chimap",
    "desc-paramagnetic_smwi", "desc-diamagnetic_smwi",
];

/// Refuse, before a run, a DICOM export that selects the segmentation (`dseg`) and none of the
/// maps its SEG could be drawn on ([`SEG_REFERENCES`]) among those the run makes.
pub fn check_outputs(filter: Option<&[String]>, config: &qsmxt_engine::PipelineConfig) -> Result<(), String> {
    let Some(filter) = filter else { return Ok(()) };
    let p = &config.pipeline;
    let segmentation = p.do_segmentation || config.segmentation.custom_dseg_tool.is_some();
    if !config.pipeline.export_dicom || !segmentation || !suffix_selected("dseg", filter) {
        return Ok(());
    }
    let made = |suffix: &str| match suffix {
        "magnitude" => p.do_magnitude,
        "Chimap" => p.do_qsm,
        "swi" => p.do_swi,
        "T2starmap" => p.do_t2starmap,
        "R2starmap" => p.do_r2starmap,
        "R2map" => p.do_r2map,
        "R2primemap" => p.do_r2primemap,
        "desc-paramagnetic_smwi" | "desc-diamagnetic_smwi" => p.do_smwi,
        _ => p.do_chi_separation,
    };
    if SEG_REFERENCES.iter().any(|s| made(s) && suffix_selected(s, filter)) {
        return Ok(());
    }
    Err("--dicom-outputs selects the segmentation (dseg) but no map its DICOM SEG can be drawn on: \
         add chimap, magnitude (with --do-magnitude) or another map the run makes (swi, r2starmap, \
         ...) to --dicom-outputs".into())
}

/// The segmentation as a DICOM SEG on the first exported series on its grid ([`SEG_REFERENCES`]);
/// whether one was written. Best-effort: the maps are out already, so a problem here is a
/// warning, not a failed export.
fn export_segmentation(
    key: &crate::bids::entities::AcquisitionKey, output: &DerivativeOutputs, seg: &SegmentationExport,
    dseg: &Path, identity: &DicomIdentity, exported: &[(&'static str, &Path)],
) -> bool {
    let grid = match io::read_nifti_file(dseg) {
        Ok(v) => (v.dims, v.affine),
        Err(e) => {
            warn!("{key}: DICOM SEG not written: {}: {e}", dseg.display());
            return false;
        }
    };
    let same_grid = |path: &Path| io::read_nifti_file(path).ok()
        .filter(|v| v.dims == grid.0 && v.affine.iter().zip(&grid.1).all(|(a, b)| (a - b).abs() < 1e-4));
    let found = SEG_REFERENCES.iter()
        .filter_map(|r| exported.iter().find(|(s, _)| s == r))
        .find_map(|&(suffix, path)| same_grid(path).map(|v| (suffix, v)));
    let Some((suffix, reference)) = found else {
        warn!("{key}: the segmentation is not exported as DICOM: its SEG is drawn on an exported series on its grid \
               (magnitude, χ or another map), and this run exports none");
        return false;
    };
    info!("{key}: DICOM SEG drawn on the {suffix} series");
    let lookup = output.dseg_lookup_path(key);
    let out_dir = output.dicom_dir(key, "dseg");
    let result = seg::export_segmentation(seg::SegExport {
        source: seg::SegSource {
            dseg,
            lookup: lookup.exists().then_some(lookup.as_path()),
            synthseg: seg.synthseg,
            algorithm: &seg.algorithm,
        },
        reference: seg::Reference {
            series_uid: &make_uid(&[&key.basename(), suffix]),
            dims: reference.dims,
            affine: &reference.affine,
        },
        identity,
        key,
        out_dir: &out_dir,
    });
    match result {
        Ok(0) => {
            warn!("{key}: DICOM SEG not written: the segmentation has no labelled voxel");
            false
        }
        Ok(n) => {
            info!("{}: -> {} ({} segments)", key, out_dir.display(), n);
            true
        }
        Err(e) => {
            warn!("{key}: DICOM SEG not written: {e}");
            false
        }
    }
}

struct ExportMap<'a> {
    nifti_path: &'a Path,
    out_dir: &'a Path,
    description: &'a str,
    suffix: &'a str,
    identity: &'a DicomIdentity,
    field_strength: f64,
    first_te: Option<f64>,
    key: &'a crate::bids::entities::AcquisitionKey,
}

/// Export one map (one NIfTI volume) as a DICOM series of axial slices.
/// Returns the number of slices written.
fn export_map(m: ExportMap) -> crate::Result<usize> {
    let volume = io::read_nifti_file(m.nifti_path)
        .map_err(|e| QsmxtError::NiftiIo(format!("{}: {}", m.nifti_path.display(), e)))?;

    let (nx, ny, nz) = volume.dims;
    let slice_len = nx * ny;
    if slice_len == 0 || volume.data.len() < slice_len * nz {
        return Err(QsmxtError::Dicom(format!(
            "{}: volume has {} voxels, expected at least {}",
            m.nifti_path.display(),
            volume.data.len(),
            slice_len * nz
        )));
    }

    fs_err::create_dir_all(m.out_dir)?;

    // Per-volume linear rescale of f64 -> u16 [0, 65535], with the slope and intercept as
    // written, so the values read back are the ones the pixels were made from.
    let (slope, intercept) = rescale_params(&volume.data);
    let as_written = |x: f64| fmt_ds(x).parse::<f64>().expect("fmt_ds writes a number");
    let (slope, intercept) = (as_written(slope), as_written(intercept));

    let geometry = SliceGeometry::from_affine(&volume.affine, volume.voxel_size);
    let series_uid = make_uid(&[&m.key.basename(), m.suffix]);
    let series_number = series_number_for(m.suffix);

    for k in 0..nz {
        let start = k * slice_len;
        let slice = &volume.data[start..start + slice_len];
        let pixels: Vec<u16> = slice
            .iter()
            .map(|&v| (((v - intercept) / slope).round()).clamp(0.0, 65535.0) as u16)
            .collect();

        let sop_uid = seg::slice_uid(&series_uid, k);
        let obj = build_slice(BuildSlice {
            pixels,
            nx,
            ny,
            k,
            slope,
            intercept,
            description: m.description,
            suffix: m.suffix,
            series_uid: &series_uid,
            sop_uid: &sop_uid,
            identity: m.identity,
            series_number,
            geometry: &geometry,
            field_strength: m.field_strength,
            first_te: m.first_te,
        });

        let file_obj = obj
            .with_meta(
                FileMetaTableBuilder::new()
                    .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
                    .media_storage_sop_class_uid(uids::MR_IMAGE_STORAGE)
                    .media_storage_sop_instance_uid(sop_uid.as_str()),
            )
            .map_err(|e| QsmxtError::Dicom(format!("build file meta: {}", e)))?;

        let path = m.out_dir.join(format!("{}_{}_{:04}.dcm", m.key.basename(), m.suffix, k + 1));
        file_obj
            .write_to_file(&path)
            .map_err(|e| QsmxtError::Dicom(format!("{}: {}", path.display(), e)))?;
    }

    Ok(nz)
}

struct BuildSlice<'a> {
    pixels: Vec<u16>,
    nx: usize,
    ny: usize,
    k: usize,
    slope: f64,
    intercept: f64,
    description: &'a str,
    suffix: &'a str,
    series_uid: &'a str,
    sop_uid: &'a str,
    identity: &'a DicomIdentity,
    series_number: i32,
    geometry: &'a SliceGeometry,
    field_strength: f64,
    first_te: Option<f64>,
}

/// Build a single MR Image Storage slice as an in-memory DICOM object.
fn build_slice(s: BuildSlice) -> InMemDicomObject {
    let id = s.identity;
    let mut obj = InMemDicomObject::new_empty();

    // SOP Common
    obj.put(DataElement::new(tags::SOP_CLASS_UID, VR::UI, uids::MR_IMAGE_STORAGE));
    obj.put(DataElement::new(tags::SOP_INSTANCE_UID, VR::UI, s.sop_uid));
    // DERIVED (computed), SECONDARY (not the original acquisition), and the MR image flavour: a
    // minimum-intensity projection is a PROJECTION IMAGE; no other defined term fits a QSMxT map
    // (T2 MAP is T2, not T2*), so OTHER.
    let flavour = if s.suffix.ends_with("minIP") { "PROJECTION IMAGE" } else { "OTHER" };
    obj.put(DataElement::new(tags::IMAGE_TYPE, VR::CS, PrimitiveValue::Strs(
        ["DERIVED", "SECONDARY", flavour].into_iter().map(str::to_string).collect())));

    // Patient module (Type 2 — present, possibly empty).
    obj.put(DataElement::new(tags::PATIENT_NAME, VR::PN, id.patient_name.as_str()));
    obj.put(DataElement::new(tags::PATIENT_ID, VR::LO, id.patient_id.as_str()));
    obj.put(DataElement::new(tags::PATIENT_BIRTH_DATE, VR::DA, id.patient_birth_date.as_str()));
    obj.put(DataElement::new(tags::PATIENT_SEX, VR::CS, id.patient_sex.as_str()));

    // General Study module
    obj.put(DataElement::new(tags::STUDY_INSTANCE_UID, VR::UI, id.study_uid.as_str()));
    obj.put(DataElement::new(tags::STUDY_DATE, VR::DA, id.study_date.as_str()));
    obj.put(DataElement::new(tags::STUDY_TIME, VR::TM, id.study_time.as_str()));
    obj.put(DataElement::new(tags::REFERRING_PHYSICIAN_NAME, VR::PN, id.referring_physician.as_str()));
    obj.put(DataElement::new(tags::STUDY_ID, VR::SH, id.study_id.as_str()));
    obj.put(DataElement::new(tags::ACCESSION_NUMBER, VR::SH, id.accession_number.as_str()));

    // General Series / Frame of Reference / Equipment
    obj.put(DataElement::new(tags::SERIES_INSTANCE_UID, VR::UI, s.series_uid));
    obj.put(DataElement::new(tags::MODALITY, VR::CS, "MR"));
    obj.put(DataElement::new(tags::SERIES_DESCRIPTION, VR::LO, s.description));
    obj.put(DataElement::new(tags::SERIES_NUMBER, VR::IS, s.series_number.to_string()));
    // Type 2C. Laterality is for a paired body part: the source's when it has one; absent when the
    // source names an (unpaired) body part, which is then copied; else present and empty, as
    // QSMxT does not know the body part. The patient position is the source's or empty.
    if !id.laterality.is_empty() || id.body_part.is_empty() {
        obj.put(DataElement::new(tags::LATERALITY, VR::CS, id.laterality.as_str()));
    }
    if !id.body_part.is_empty() {
        obj.put(DataElement::new(tags::BODY_PART_EXAMINED, VR::CS, id.body_part.as_str()));
    }
    obj.put(DataElement::new(tags::PATIENT_POSITION, VR::CS, id.patient_position.as_str()));
    obj.put(DataElement::new(tags::FRAME_OF_REFERENCE_UID, VR::UI, id.frame_of_reference_uid.as_str()));
    obj.put(DataElement::new(tags::POSITION_REFERENCE_INDICATOR, VR::LO, ""));
    obj.put(DataElement::new(tags::MANUFACTURER, VR::LO, id.manufacturer.as_str()));
    obj.put(DataElement::new(tags::INSTANCE_NUMBER, VR::IS, (s.k + 1).to_string()));

    // MR Image module (Type 1 basics for a derived image).
    obj.put(DataElement::new(tags::SCANNING_SEQUENCE, VR::CS, "RM")); // Research Mode
    obj.put(DataElement::new(tags::SEQUENCE_VARIANT, VR::CS, "NONE"));
    obj.put(DataElement::new(tags::SCAN_OPTIONS, VR::CS, ""));
    obj.put(DataElement::new(tags::MR_ACQUISITION_TYPE, VR::CS, "3D"));
    // Type 2C/2: the acquisition's, when --source-dicom gives them; QSMxT does not know them
    // otherwise (BIDS sidecars need not carry them), so empty rather than guessed.
    obj.put(DataElement::new(tags::REPETITION_TIME, VR::DS, id.repetition_time.as_str()));
    obj.put(DataElement::new(tags::ECHO_TRAIN_LENGTH, VR::IS, id.echo_train_length.as_str()));

    // Acquisition metadata (best-effort).
    if s.field_strength > 0.0 {
        obj.put(DataElement::new(tags::MAGNETIC_FIELD_STRENGTH, VR::DS, fmt_ds(s.field_strength)));
    }
    if let Some(te) = s.first_te {
        // BIDS/qsmxt echo times are seconds; DICOM EchoTime is milliseconds.
        obj.put(DataElement::new(tags::ECHO_TIME, VR::DS, fmt_ds(te * 1000.0)));
    }

    // Geometry
    obj.put(DataElement::new(
        tags::IMAGE_ORIENTATION_PATIENT,
        VR::DS,
        PrimitiveValue::Strs(s.geometry.orientation.iter().map(|v| fmt_ds(*v)).collect()),
    ));
    obj.put(DataElement::new(
        tags::IMAGE_POSITION_PATIENT,
        VR::DS,
        PrimitiveValue::Strs(s.geometry.position(s.k).iter().map(|v| fmt_ds(*v)).collect()),
    ));
    obj.put(DataElement::new(
        tags::PIXEL_SPACING,
        VR::DS,
        PrimitiveValue::Strs([fmt_ds(s.geometry.row_spacing), fmt_ds(s.geometry.col_spacing)].into_iter().collect()),
    ));
    obj.put(DataElement::new(tags::SLICE_THICKNESS, VR::DS, fmt_ds(s.geometry.slice_thickness)));
    obj.put(DataElement::new(tags::SLICE_LOCATION, VR::DS, fmt_ds(s.geometry.slice_location(s.k))));

    // Pixel module
    obj.put(DataElement::new(tags::SAMPLES_PER_PIXEL, VR::US, PrimitiveValue::U16([1].as_ref().into())));
    obj.put(DataElement::new(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2"));
    obj.put(DataElement::new(tags::ROWS, VR::US, PrimitiveValue::U16([s.ny as u16].as_ref().into())));
    obj.put(DataElement::new(tags::COLUMNS, VR::US, PrimitiveValue::U16([s.nx as u16].as_ref().into())));
    obj.put(DataElement::new(tags::BITS_ALLOCATED, VR::US, PrimitiveValue::U16([16].as_ref().into())));
    obj.put(DataElement::new(tags::BITS_STORED, VR::US, PrimitiveValue::U16([16].as_ref().into())));
    obj.put(DataElement::new(tags::HIGH_BIT, VR::US, PrimitiveValue::U16([15].as_ref().into())));
    obj.put(DataElement::new(tags::PIXEL_REPRESENTATION, VR::US, PrimitiveValue::U16([0].as_ref().into())));

    // Rescale so viewers recover the true map values.
    obj.put(DataElement::new(tags::RESCALE_INTERCEPT, VR::DS, fmt_ds(s.intercept)));
    obj.put(DataElement::new(tags::RESCALE_SLOPE, VR::DS, fmt_ds(s.slope)));

    obj.put(DataElement::new(tags::PIXEL_DATA, VR::OW, PrimitiveValue::U16(s.pixels.into())));

    obj
}

/// Compute a linear map value -> integer: `pixel = (value - intercept) / slope`,
/// spanning the data range across [0, 65535].
fn rescale_params(data: &[f64]) -> (f64, f64) {
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for &v in data {
        if v.is_finite() {
            if v < min { min = v; }
            if v > max { max = v; }
        }
    }
    if !min.is_finite() || !max.is_finite() || (max - min) <= 0.0 {
        // Constant or empty volume: unit slope, intercept at the constant value
        // (so every voxel maps to 0), avoiding divide-by-zero.
        let intercept = if min.is_finite() { min } else { 0.0 };
        return (1.0, intercept);
    }
    let slope = (max - min) / 65535.0;
    (slope, min)
}

/// Format an f64 as a DICOM DS (decimal string) of at most 16 characters, as near to `v` as
/// that allows: fixed point or, for small and large values, scientific notation.
fn fmt_ds(v: f64) -> String {
    let fits = |s: &String| s.len() <= 16;
    let trim = |mut s: String| {
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        s
    };
    let fixed = (0..=15).rev().map(|p| trim(format!("{v:.p$}"))).find(fits);
    let scientific = (0..=15).rev().map(|p| format!("{v:.p$e}")).find(fits);
    let error = |s: &String| (s.parse::<f64>().unwrap_or(f64::NAN) - v).abs();
    match (fixed, scientific) {
        (Some(f), Some(e)) if error(&e) < error(&f) => e,
        (Some(f), _) => f,
        (None, e) => e.unwrap_or_default(),
    }
}

/// Whether a map suffix is selected by a `--dicom-outputs` filter (case-insensitive).
fn suffix_selected(suffix: &str, filter: &[String]) -> bool {
    filter.iter().any(|f| f.eq_ignore_ascii_case(suffix))
}

/// Stable series numbers per map so viewers order them predictably.
fn series_number_for(suffix: &str) -> i32 {
    match suffix {
        "Chimap" => 1,
        "swi" => 2,
        "minIP" => 3,
        "T2starmap" => 4,
        "R2starmap" => 5,
        "R2map" => 6,
        "R2primemap" => 7,
        "desc-paramagnetic_Chimap" => 8,
        "desc-diamagnetic_Chimap" => 9,
        "desc-total_Chimap" => 10,
        "desc-paramagnetic_smwi" => 11,
        "desc-diamagnetic_smwi" => 12,
        "desc-paramagneticsmwi_minIP" => 13,
        "desc-diamagneticsmwi_minIP" => 14,
        "dseg" => 15,
        "magnitude" => 16,
        "desc-swi_phase" => 17,
        _ => 99,
    }
}

/// Build a valid, reproducible UID under `UID_ROOT` from string components.
fn make_uid(parts: &[&str]) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for p in parts {
        p.hash(&mut hasher);
        0u8.hash(&mut hasher); // separator to avoid collisions
    }
    let h = hasher.finish();
    format!("{}.{}", UID_ROOT, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dicom::object::open_file;

    #[test]
    fn test_fmt_ds_trims_zeros() {
        assert_eq!(fmt_ds(1.5), "1.5");
        assert_eq!(fmt_ds(3.0), "3");
        assert_eq!(fmt_ds(0.001), "0.001");
    }

    #[test]
    fn test_fmt_ds_len_bounded() {
        assert!(fmt_ds(123456789.123456).len() <= 16);
        assert!(fmt_ds(-0.000000123456).len() <= 16);
    }

    #[test]
    fn a_ds_keeps_the_precision_16_characters_allow() {
        for v in [0.3 / 65535.0, -0.1, 0.02 / 65535.0, 1.0 / 3.0, -123456.789, 1e-300] {
            let s = fmt_ds(v);
            assert!(s.len() <= 16, "{s}");
            assert!((s.parse::<f64>().unwrap() - v).abs() <= v.abs() * 1e-10, "{v} written as {s}");
        }
    }

    #[test]
    fn a_small_range_map_reads_back_its_values() {
        use crate::bids::entities::AcquisitionKey;
        let tmp = tempfile::tempdir().unwrap();
        let nii = tmp.path().join("in.nii");
        let (nx, ny, nz) = (4usize, 4usize, 1usize);
        let data: Vec<f64> = (0..nx * ny).map(|i| -0.1 + 0.3 * i as f64 / 15.0).collect();
        let affine = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        io::save_nifti_to_file(&nii, &data, (nx, ny, nz), (1.0, 1.0, 1.0), &affine).unwrap();
        let key = AcquisitionKey { subject: "01".into(), session: None, acquisition: None, reconstruction: None,
                                   inversion: None, run: None, suffix: "MEGRE".into() };
        let out_dir = tmp.path().join("dicoms");
        export_map(ExportMap {
            nifti_path: &nii, out_dir: &out_dir, description: "QSMxT Chimap", suffix: "Chimap",
            identity: &DicomIdentity::default(), field_strength: 3.0, first_te: None, key: &key,
        }).unwrap();
        let obj = open_file(out_dir.join(format!("{}_Chimap_0001.dcm", key.basename()))).unwrap();
        let ds = |tag| obj.element(tag).unwrap().to_str().unwrap().trim().parse::<f64>().unwrap();
        let (slope, intercept) = (ds(tags::RESCALE_SLOPE), ds(tags::RESCALE_INTERCEPT));
        let px = obj.element(tags::PIXEL_DATA).unwrap().to_bytes().unwrap();
        for (i, v) in data.iter().enumerate() {
            let read = u16::from_le_bytes([px[2 * i], px[2 * i + 1]]) as f64 * slope + intercept;
            assert!((read - v).abs() <= slope, "voxel {i}: {v} reads back as {read}");
        }
    }

    #[test]
    fn test_rescale_spans_range() {
        let data = vec![-0.1, 0.0, 0.1];
        let (slope, intercept) = rescale_params(&data);
        assert!((intercept - (-0.1)).abs() < 1e-12);
        // top of range maps to ~65535
        let top = ((0.1 - intercept) / slope).round();
        assert!((top - 65535.0).abs() < 1.0);
    }

    #[test]
    fn test_rescale_constant_volume() {
        let (slope, _) = rescale_params(&[2.0, 2.0, 2.0]);
        assert!(slope != 0.0);
    }

    #[test]
    fn test_make_uid_valid_and_stable() {
        let a = make_uid(&["01", "pre"]);
        let b = make_uid(&["01", "pre"]);
        assert_eq!(a, b);
        assert!(a.starts_with("2.25."));
        assert!(a.chars().all(|c| c.is_ascii_digit() || c == '.'));
        assert!(a.len() <= 64);
        // Different inputs differ.
        assert_ne!(a, make_uid(&["01", "post"]));
    }

    #[test]
    fn test_export_map_roundtrip() {
        use crate::bids::entities::AcquisitionKey;

        let tmp = tempfile::tempdir().unwrap();
        let nii = tmp.path().join("in.nii");
        let (nx, ny, nz) = (3usize, 4usize, 2usize);
        // Ramp data so the volume has a real range.
        let data: Vec<f64> = (0..nx * ny * nz).map(|i| i as f64 * 0.01 - 0.1).collect();
        let affine = [
            1.0, 0.0, 0.0, 5.0,
            0.0, 1.0, 0.0, 6.0,
            0.0, 0.0, 2.0, 7.0,
            0.0, 0.0, 0.0, 1.0,
        ];
        io::save_nifti_to_file(&nii, &data, (nx, ny, nz), (1.0, 1.0, 2.0), &affine).unwrap();

        let key = AcquisitionKey {
            subject: "01".to_string(),
            session: None,
            acquisition: None,
            reconstruction: None,
            inversion: None,
            run: None,
            suffix: "MEGRE".to_string(),
        };
        let out_dir = tmp.path().join("dicoms");
        let identity = DicomIdentity {
            study_uid: "2.25.123".to_string(),
            frame_of_reference_uid: "2.25.456".to_string(),
            manufacturer: "QSMxT".to_string(),
            ..Default::default()
        };
        let n = export_map(ExportMap {
            nifti_path: &nii,
            out_dir: &out_dir,
            description: "QSMxT Chimap",
            suffix: "Chimap",
            identity: &identity,
            field_strength: 3.0,
            first_te: Some(0.02),
            key: &key,
        })
        .unwrap();
        assert_eq!(n, nz);

        // One .dcm per slice.
        let dcms: Vec<_> = fs_err::read_dir(&out_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "dcm"))
            .collect();
        assert_eq!(dcms.len(), nz);

        // Read one back and validate key attributes.
        let first = out_dir.join(format!("{}_Chimap_0001.dcm", key.basename()));
        let obj = open_file(&first).expect("valid DICOM");
        let rows = obj.element(tags::ROWS).unwrap().to_int::<u16>().unwrap();
        let cols = obj.element(tags::COLUMNS).unwrap().to_int::<u16>().unwrap();
        assert_eq!(rows, ny as u16);
        assert_eq!(cols, nx as u16);
        assert_eq!(obj.element(tags::MODALITY).unwrap().to_str().unwrap(), "MR");
        // Written as MR Image Storage.
        assert_eq!(obj.element(tags::SOP_CLASS_UID).unwrap().to_str().unwrap(), uids::MR_IMAGE_STORAGE);
        assert_eq!(obj.meta().media_storage_sop_class_uid.trim_end_matches('\0'), uids::MR_IMAGE_STORAGE);
        // Identity threaded through.
        assert_eq!(obj.element(tags::STUDY_INSTANCE_UID).unwrap().to_str().unwrap(), "2.25.123");
        assert_eq!(obj.element(tags::FRAME_OF_REFERENCE_UID).unwrap().to_str().unwrap(), "2.25.456");
        // Pixel data present and correctly sized (u16 => 2 bytes per voxel).
        let px = obj.element(tags::PIXEL_DATA).unwrap().to_bytes().unwrap();
        assert_eq!(px.len(), nx * ny * 2);
        // Rescale present.
        assert!(obj.element(tags::RESCALE_SLOPE).is_ok());
        // MR Image Type has its third value, and the Type 2/2C attributes are present, empty
        // without a source DICOM.
        let image_type: Vec<String> = obj.element(tags::IMAGE_TYPE).unwrap().to_multi_str().unwrap().to_vec();
        assert_eq!(image_type, ["DERIVED", "SECONDARY", "OTHER"]);
        for tag in [tags::LATERALITY, tags::PATIENT_POSITION, tags::REPETITION_TIME, tags::ECHO_TRAIN_LENGTH] {
            assert_eq!(obj.element(tag).unwrap().to_str().unwrap().trim(), "", "{tag}");
        }
    }

    #[test]
    fn test_source_dicom_inheritance() {
        use crate::bids::entities::AcquisitionKey;

        // Hand-build a minimal source DICOM carrying patient/study identity.
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("src");
        fs_err::create_dir_all(&src_dir).unwrap();
        let mut src = InMemDicomObject::new_empty();
        src.put(DataElement::new(tags::SOP_CLASS_UID, VR::UI, uids::MR_IMAGE_STORAGE));
        src.put(DataElement::new(tags::SOP_INSTANCE_UID, VR::UI, "2.25.999"));
        src.put(DataElement::new(tags::PATIENT_ID, VR::LO, "P123"));
        src.put(DataElement::new(tags::PATIENT_NAME, VR::PN, "Doe^Jane"));
        src.put(DataElement::new(tags::STUDY_INSTANCE_UID, VR::UI, "1.2.3.4"));
        src.put(DataElement::new(tags::FRAME_OF_REFERENCE_UID, VR::UI, "5.6.7.8"));
        src.put(DataElement::new(tags::MANUFACTURER, VR::LO, "ACME"));
        src.put(DataElement::new(tags::PATIENT_POSITION, VR::CS, "HFS"));
        src.put(DataElement::new(tags::REPETITION_TIME, VR::DS, "28"));
        src.put(DataElement::new(tags::ECHO_TRAIN_LENGTH, VR::IS, "4"));
        src.put(DataElement::new(tags::BODY_PART_EXAMINED, VR::CS, "HEAD"));
        src.with_meta(
            FileMetaTableBuilder::new()
                .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
                .media_storage_sop_class_uid(uids::MR_IMAGE_STORAGE)
                .media_storage_sop_instance_uid("2.25.999"),
        )
        .unwrap()
        .write_to_file(src_dir.join("template.dcm"))
        .unwrap();

        // A minimal run.
        let key = AcquisitionKey {
            subject: "01".to_string(),
            session: None,
            acquisition: None,
            reconstruction: None,
            inversion: None,
            run: None,
            suffix: "MEGRE".to_string(),
        };
        let run = crate::bids::discovery::QsmRun {
            key,
            echoes: vec![],
            coils: None,
            magnetic_field_strength: 3.0,
            echo_times: vec![0.02],
            b0_dir: None,
            dims: (2, 2, 2),
            has_magnitude: true,
            magnitude_reorientation: None, magnitude_unused: None,
            mese: None,
        };

        let id = build_identity(&run, Some(&src_dir));
        assert_eq!(id.patient_id, "P123");
        assert_eq!(id.patient_name, "Doe^Jane");
        assert_eq!(id.study_uid, "1.2.3.4");
        assert_eq!(id.frame_of_reference_uid, "5.6.7.8");
        assert_eq!(id.manufacturer, "ACME");
        assert_eq!((id.patient_position.as_str(), id.repetition_time.as_str(), id.echo_train_length.as_str()), ("HFS", "28", "4"));
        assert!(id.laterality.is_empty(), "absent from the source: empty");
        assert_eq!(id.body_part, "HEAD");

        // Without a source, identity is synthesized (empty patient, non-empty UIDs).
        let synth = build_identity(&run, None);
        assert!(synth.patient_id.is_empty());
        assert!(synth.study_uid.starts_with("2.25."));
        assert_eq!(synth.manufacturer, "QSMxT");
    }

    /// Without a source DICOM the acquisition fields come from the run's sidecar (dcm2niix's
    /// names, TR in seconds); a source DICOM's values win where it has them.
    #[test]
    fn acquisition_fields_come_from_the_sidecar_unless_a_source_dicom_has_them() {
        use crate::bids::entities::AcquisitionKey;
        let tmp = tempfile::tempdir().unwrap();
        let json = tmp.path().join("echo-1_part-phase_MEGRE.json");
        fs_err::write(&json, r#"{"RepetitionTime": 0.028, "EchoTrainLength": 4, "PatientPosition": "HFS",
            "BodyPart": "BRAIN", "Manufacturer": "Siemens", "EchoTime": 0.004,
            "StudyInstanceUID": "1.3.12.2.1107.5.2.43.1", "FrameOfReferenceUID": "1.3.12.2.1107.5.2.43.2",
            "StudyID": "7", "PatientName": "Doe^Jane"}"#).unwrap();
        let run = crate::bids::discovery::QsmRun {
            key: AcquisitionKey { subject: "01".into(), session: None, acquisition: None, reconstruction: None,
                                  inversion: None, run: None, suffix: "MEGRE".into() },
            echoes: vec![crate::bids::discovery::EchoFiles {
                echo_number: 1, phase_nifti: tmp.path().join("p.nii"), phase_json: json,
                magnitude_nifti: None, magnitude_json: None, imaginary_nifti: None,
            }],
            coils: None, magnetic_field_strength: 3.0, echo_times: vec![0.004], b0_dir: None,
            dims: (2, 2, 2), has_magnitude: false, magnitude_reorientation: None, magnitude_unused: None, mese: None,
        };
        let id = build_identity(&run, None);
        assert_eq!((id.repetition_time.as_str(), id.echo_train_length.as_str()), ("28", "4"));
        assert_eq!((id.patient_position.as_str(), id.body_part.as_str(), id.manufacturer.as_str()), ("HFS", "BRAIN", "Siemens"));
        assert!(id.patient_name.is_empty(), "no patient identity from a sidecar, even one that has it");
        // UIDs a --keep-dicom-uids conversion kept: the series file into the original study.
        assert_eq!((id.study_uid.as_str(), id.frame_of_reference_uid.as_str(), id.study_id.as_str()),
                   ("1.3.12.2.1107.5.2.43.1", "1.3.12.2.1107.5.2.43.2", "7"));

        // A source DICOM with only some of them: its values win, the sidecar fills the rest.
        let src_dir = tmp.path().join("src");
        fs_err::create_dir_all(&src_dir).unwrap();
        let mut src = InMemDicomObject::new_empty();
        src.put(DataElement::new(tags::SOP_CLASS_UID, VR::UI, uids::MR_IMAGE_STORAGE));
        src.put(DataElement::new(tags::SOP_INSTANCE_UID, VR::UI, "2.25.999"));
        src.put(DataElement::new(tags::REPETITION_TIME, VR::DS, "30"));
        src.with_meta(FileMetaTableBuilder::new().transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
            .media_storage_sop_class_uid(uids::MR_IMAGE_STORAGE).media_storage_sop_instance_uid("2.25.999"))
            .unwrap().write_to_file(src_dir.join("t.dcm")).unwrap();
        let id = build_identity(&run, Some(&src_dir));
        assert_eq!((id.repetition_time.as_str(), id.echo_train_length.as_str(), id.body_part.as_str()), ("30", "4", "BRAIN"));
    }

    #[test]
    fn test_suffix_selected() {
        let filter = vec!["chimap".to_string(), "T2starmap".to_string()];
        assert!(suffix_selected("Chimap", &filter));
        assert!(suffix_selected("T2starmap", &filter));
        assert!(!suffix_selected("swi", &filter));
        assert!(!suffix_selected("R2starmap", &filter));
    }

    #[test]
    fn test_series_numbers_unique_for_all_maps() {
        // Every exportable suffix maps to a distinct, non-fallback series number.
        let suffixes = [
            "Chimap", "swi", "minIP", "T2starmap", "R2starmap", "R2map", "R2primemap",
            "desc-paramagnetic_Chimap", "desc-diamagnetic_Chimap", "desc-total_Chimap",
            "desc-paramagnetic_smwi", "desc-diamagnetic_smwi", "desc-paramagneticsmwi_minIP",
            "desc-diamagneticsmwi_minIP", "dseg", "magnitude", "desc-swi_phase",
        ];
        let mut nums: Vec<i32> = suffixes.iter().map(|s| series_number_for(s)).collect();
        assert!(nums.iter().all(|&n| n != 99), "a known suffix fell through to the fallback");
        nums.sort();
        nums.dedup();
        assert_eq!(nums.len(), suffixes.len(), "series numbers must be unique");
    }

    #[test]
    fn test_export_run_dicoms_covers_chisep_r2_r2prime_smwi() {
        use crate::bids::entities::AcquisitionKey;

        let tmp = tempfile::tempdir().unwrap();
        let output = DerivativeOutputs::new(tmp.path());
        let key = AcquisitionKey {
            subject: "01".to_string(),
            session: None,
            acquisition: None,
            reconstruction: None,
            inversion: None,
            run: None,
            suffix: "MEGRE".to_string(),
        };

        // Write a small volume to every final-map path the exporter should pick up.
        let (nx, ny, nz) = (2usize, 2usize, 2usize);
        let data: Vec<f64> = (0..nx * ny * nz).map(|i| i as f64 * 0.01).collect();
        let affine = [
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0,
        ];
        let write = |p: std::path::PathBuf| {
            fs_err::create_dir_all(p.parent().unwrap()).unwrap();
            io::save_nifti_to_file(&p, &data, (nx, ny, nz), (1.0, 1.0, 1.0), &affine).unwrap();
        };
        write(output.qsm_path(&key));
        write(output.r2star_path(&key));
        write(output.r2_path(&key));
        write(output.r2prime_path(&key));
        write(output.chi_para_path(&key));
        write(output.chi_dia_path(&key));
        write(output.chi_sep_total_path(&key));
        write(output.swi_phase_path(&key));
        assert!(output.swi_phase_path(&key).to_string_lossy().ends_with("_desc-swi_phase.nii"));
        use qsmxt_engine::store::Contrast;
        for c in [Contrast::Paramagnetic, Contrast::Diamagnetic] {
            write(output.smwi_path(&key, c));
            write(output.smwi_mip_path(&key, c));
        }
        // The series are named after the published files' tails.
        for (c, (smwi, minip)) in [Contrast::Paramagnetic, Contrast::Diamagnetic].into_iter().zip(SMWI_SUFFIXES) {
            assert!(output.smwi_path(&key, c).to_string_lossy().ends_with(&format!("_{smwi}.nii")), "{smwi}");
            assert!(output.smwi_mip_path(&key, c).to_string_lossy().ends_with(&format!("_{minip}.nii")), "{minip}");
        }

        let run = crate::bids::discovery::QsmRun {
            key: key.clone(),
            echoes: vec![],
            coils: None,
            magnetic_field_strength: 3.0,
            echo_times: vec![0.02],
            b0_dir: None,
            dims: (nx, ny, nz),
            has_magnitude: true,
            magnitude_reorientation: None, magnitude_unused: None,
            mese: None,
        };

        let opts = DicomExportOptions {
            export_swi: false,
            export_smwi: true,
            export_swi_phase: true,
            export_t2star: false,
            export_r2star: true,
            export_r2: true,
            export_r2prime: true,
            export_chisep: true,
            source_dicom: None,
            outputs_filter: None,
            segmentation: None,
        };
        assert_eq!(export_run_dicoms(&run, &output, &opts).unwrap(), 12);
        // Nothing to export is no series, which the run's record then does not claim.
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(export_run_dicoms(&run, &DerivativeOutputs::new(empty.path()), &opts).unwrap(), 0);

        // Each enabled map produced its own DICOM series folder with nz slices.
        for suffix in [
            "Chimap", "R2starmap", "R2map", "R2primemap",
            "desc-paramagnetic_Chimap", "desc-diamagnetic_Chimap", "desc-total_Chimap",
            "desc-paramagnetic_smwi", "desc-diamagnetic_smwi", "desc-paramagneticsmwi_minIP",
            "desc-diamagneticsmwi_minIP", "desc-swi_phase",
        ] {
            let dir = output.dicom_dir(&key, suffix);
            assert!(dir.is_dir(), "missing DICOM dir for {suffix}");
            let n = fs_err::read_dir(&dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .filter(|e| e.path().extension().is_some_and(|x| x == "dcm"))
                .count();
            assert_eq!(n, nz, "expected {nz} slices for {suffix}");
        }
    }

    #[test]
    fn test_geometry_ras_to_lps() {
        // Identity-ish RAS affine, 1mm iso, origin at (10,20,30) RAS.
        let affine = [
            1.0, 0.0, 0.0, 10.0,
            0.0, 1.0, 0.0, 20.0,
            0.0, 0.0, 1.0, 30.0,
            0.0, 0.0, 0.0, 1.0,
        ];
        let g = SliceGeometry::from_affine(&affine, (1.0, 1.0, 1.0));
        // RAS origin (10,20,30) -> LPS (-10,-20,30)
        assert_eq!(g.position(0), [-10.0, -20.0, 30.0]);
        // slice 2 steps +2 in z
        assert_eq!(g.position(2), [-10.0, -20.0, 32.0]);
        assert!((g.row_spacing - 1.0).abs() < 1e-12);
        assert!((g.col_spacing - 1.0).abs() < 1e-12);
    }

    /// A run with χ and a segmentation on a 3x4x2 grid: left thalamus (10) on both slices, right
    /// thalamus (49) and CSF (24) on the second only.
    fn seg_fixture(tsv: Option<&str>) -> (tempfile::TempDir, DerivativeOutputs, crate::bids::discovery::QsmRun) {
        use crate::bids::entities::AcquisitionKey;
        let tmp = tempfile::tempdir().unwrap();
        let output = DerivativeOutputs::new(tmp.path());
        let key = AcquisitionKey {
            subject: "01".to_string(), session: None, acquisition: None, reconstruction: None,
            inversion: None, run: None, suffix: "MEGRE".to_string(),
        };
        let (dims, vox) = ((3usize, 4usize, 2usize), (1.0, 1.0, 2.0));
        let affine = [1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 6.0, 0.0, 0.0, 2.0, 7.0, 0.0, 0.0, 0.0, 1.0];
        let mut labels = vec![0.0; 24];
        labels[0] = 10.0;
        labels[12] = 10.0;
        labels[13] = 49.0;
        labels[23] = 24.0;
        let chi: Vec<f64> = (0..24).map(|i| i as f64 * 0.01).collect();
        let magnitude: Vec<f64> = (0..24).map(|i| 100.0 + i as f64).collect();
        for (p, d) in [(output.qsm_path(&key), &chi), (output.magnitude_path(&key), &magnitude), (output.dseg_path(&key), &labels)] {
            fs_err::create_dir_all(p.parent().unwrap()).unwrap();
            io::save_nifti_to_file(&p, d, dims, vox, &affine).unwrap();
        }
        if let Some(t) = tsv {
            fs_err::write(output.dseg_lookup_path(&key), t).unwrap();
        }
        let run = crate::bids::discovery::QsmRun {
            key, echoes: vec![], coils: None, magnetic_field_strength: 3.0, echo_times: vec![0.02],
            b0_dir: None, dims, has_magnitude: true, magnitude_reorientation: None, magnitude_unused: None, mese: None,
        };
        (tmp, output, run)
    }

    fn seg_opts(synthseg: bool, filter: Option<&[String]>) -> DicomExportOptions<'_> {
        DicomExportOptions {
            export_swi: false, export_swi_phase: false, export_smwi: false, export_t2star: false, export_r2star: false, export_r2: false,
            export_r2prime: false, export_chisep: false, source_dicom: None, outputs_filter: filter,
            segmentation: Some(SegmentationExport { synthseg, algorithm: "SynthSeg 1.0".into() }),
        }
    }

    fn items(obj: &InMemDicomObject, tag: dicom::core::Tag) -> Vec<InMemDicomObject> {
        obj.element(tag).unwrap().items().unwrap().to_vec()
    }

    fn text(obj: &InMemDicomObject, tag: dicom::core::Tag) -> String {
        obj.element(tag).unwrap().to_str().unwrap().trim().to_string()
    }

    #[test]
    fn the_segmentation_is_a_seg_on_the_chi_series() {
        let (_tmp, output, run) = seg_fixture(Some("index\tname\n10\tleft thalamus\n49\tright thalamus\n24\tcsf\n"));
        // Without the magnitude, χ is the series it is drawn on.
        let filter = vec!["chimap".to_string(), "dseg".to_string()];
        assert_eq!(export_run_dicoms(&run, &output, &seg_opts(true, Some(&filter))).unwrap(), 2, "χ and the SEG");
        let key = &run.key;
        let file = output.dicom_dir(key, "dseg").join(format!("{}_dseg.dcm", key.basename()));
        let obj = open_file(&file).expect("a DICOM SEG");
        assert_eq!(text(&obj, tags::SOP_CLASS_UID), uids::SEGMENTATION_STORAGE);
        assert_eq!(text(&obj, tags::MODALITY), "SEG");
        assert_eq!(text(&obj, tags::SEGMENTATION_TYPE), "BINARY");
        // Segments in label order (CSF 24, left thalamus 10 → 10 first), one frame per slice each is on.
        let segs = items(&obj, tags::SEGMENT_SEQUENCE);
        let names: Vec<String> = segs.iter().map(|s| text(s, tags::SEGMENT_LABEL)).collect();
        assert_eq!(names, ["left thalamus", "csf", "right thalamus"]);
        assert_eq!(text(&obj, tags::NUMBER_OF_FRAMES), "4");
        assert_eq!(obj.element(tags::PIXEL_DATA).unwrap().to_bytes().unwrap().len(), 6, "4 frames x 12 bits, even");
        let ty = &items(&segs[0], tags::SEGMENTED_PROPERTY_TYPE_CODE_SEQUENCE)[0];
        assert_eq!(text(ty, tags::CODE_VALUE), "42695009");
        let lab = segs[0].element(tags::RECOMMENDED_DISPLAY_CIE_LAB_VALUE).unwrap().to_multi_int::<u16>().unwrap();
        assert_eq!(lab, seg::dicom_lab([0, 118, 14]), "FreeSurfer's thalamus green");
        assert_eq!(text(&items(ty, tags::SEGMENTED_PROPERTY_TYPE_MODIFIER_CODE_SEQUENCE)[0], tags::CODE_VALUE), "7771000");
        // It references the χ series that was exported with it, slice by slice.
        let chi_series = make_uid(&[&key.basename(), "Chimap"]);
        let refs = items(&obj, tags::REFERENCED_SERIES_SEQUENCE);
        assert_eq!(text(&refs[0], tags::SERIES_INSTANCE_UID), chi_series);
        assert_eq!(items(&refs[0], tags::REFERENCED_INSTANCE_SEQUENCE).len(), 2);
        let chi_slice = open_file(output.dicom_dir(key, "Chimap").join(format!("{}_Chimap_0002.dcm", key.basename()))).unwrap();
        let frame = &items(&obj, tags::PER_FRAME_FUNCTIONAL_GROUPS_SEQUENCE)[1];
        let source = &items(&items(frame, tags::DERIVATION_IMAGE_SEQUENCE)[0], tags::SOURCE_IMAGE_SEQUENCE)[0];
        assert_eq!(text(source, tags::REFERENCED_SOP_INSTANCE_UID), text(&chi_slice, tags::SOP_INSTANCE_UID));
        assert_eq!(text(&obj, tags::FRAME_OF_REFERENCE_UID), text(&chi_slice, tags::FRAME_OF_REFERENCE_UID));
    }

    /// The magnitude is exported as a series of its own, and is the SEG's first choice of series.
    #[test]
    fn the_segmentation_is_drawn_on_the_magnitude_first() {
        let (_tmp, output, run) = seg_fixture(None);
        assert_eq!(export_run_dicoms(&run, &output, &seg_opts(true, None)).unwrap(), 3, "magnitude, χ and the SEG");
        let key = &run.key;
        let obj = open_file(output.dicom_dir(key, "dseg").join(format!("{}_dseg.dcm", key.basename()))).unwrap();
        let refs = items(&obj, tags::REFERENCED_SERIES_SEQUENCE);
        assert_eq!(text(&refs[0], tags::SERIES_INSTANCE_UID), make_uid(&[&key.basename(), "magnitude"]));
        let mag_slice = open_file(output.dicom_dir(key, "magnitude").join(format!("{}_magnitude_0001.dcm", key.basename()))).unwrap();
        assert_eq!(text(&mag_slice, tags::SERIES_NUMBER), "16");
        let frame = &items(&obj, tags::PER_FRAME_FUNCTIONAL_GROUPS_SEQUENCE)[0];
        let source = &items(&items(frame, tags::DERIVATION_IMAGE_SEQUENCE)[0], tags::SOURCE_IMAGE_SEQUENCE)[0];
        assert_eq!(text(source, tags::REFERENCED_SOP_INSTANCE_UID), text(&mag_slice, tags::SOP_INSTANCE_UID));
    }

    /// A run refuses a DICOM export that selects the segmentation and nothing to draw it on.
    #[test]
    fn dseg_alone_is_refused_before_the_run() {
        let mut config = qsmxt_engine::PipelineConfig::default();
        config.pipeline.export_dicom = true;
        config.pipeline.do_segmentation = true;
        let f = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(check_outputs(None, &config).is_ok(), "everything exported");
        let err = check_outputs(Some(&f(&["dseg"])), &config).unwrap_err();
        assert!(err.contains("chimap, magnitude (with --do-magnitude)"), "{err}");
        assert!(check_outputs(Some(&f(&["dseg", "swi"])), &config).is_err(), "SWI is not made");
        config.pipeline.do_swi = true;
        assert!(check_outputs(Some(&f(&["dseg", "swi"])), &config).is_ok());
        assert!(check_outputs(Some(&f(&["dseg", "magnitude"])), &config).is_err(), "the magnitude is not published");
        config.pipeline.do_magnitude = true;
        assert!(check_outputs(Some(&f(&["dseg", "magnitude"])), &config).is_ok());
        assert!(check_outputs(Some(&f(&["chimap"])), &config).is_ok(), "no segmentation selected");
    }

    #[test]
    fn without_a_series_to_be_drawn_on_there_is_no_seg() {
        let (_tmp, output, run) = seg_fixture(None);
        let only_seg = vec!["dseg".to_string()];
        assert_eq!(export_run_dicoms(&run, &output, &seg_opts(true, Some(&only_seg))).unwrap(), 0);
        assert!(!output.dicom_dir(&run.key, "dseg").exists());
        // Filtered out, it is not written either.
        let only_chi = vec!["chimap".to_string()];
        assert_eq!(export_run_dicoms(&run, &output, &seg_opts(true, Some(&only_chi))).unwrap(), 1);
        assert!(!output.dicom_dir(&run.key, "dseg").exists());
    }

    #[test]
    fn a_supplied_segmentation_is_coded_generically_and_named_from_its_table() {
        let (_tmp, output, run) = seg_fixture(Some("index\tname\n10\tlesion\n"));
        assert_eq!(export_run_dicoms(&run, &output, &seg_opts(false, None)).unwrap(), 3);
        let file = output.dicom_dir(&run.key, "dseg").join(format!("{}_dseg.dcm", run.key.basename()));
        let segs = items(&open_file(&file).unwrap(), tags::SEGMENT_SEQUENCE);
        let names: Vec<String> = segs.iter().map(|s| text(s, tags::SEGMENT_LABEL)).collect();
        assert_eq!(names, ["lesion", "label 24", "label 49"]);
        let ty = &items(&segs[0], tags::SEGMENTED_PROPERTY_TYPE_CODE_SEQUENCE)[0];
        assert_eq!(text(ty, tags::CODE_VALUE), "128319008");
        assert!(ty.element(tags::SEGMENTED_PROPERTY_TYPE_MODIFIER_CODE_SEQUENCE).is_err());
    }

    #[test]
    fn every_synthseg_label_has_a_code_and_a_colour() {
        for version in [qsm_core::segment::SynthSegVersion::V1, qsm_core::segment::SynthSegVersion::V2] {
            for &id in version.labels().ids.iter().filter(|&&id| id != 0) {
                assert!(seg::synthseg_code(id as i64).is_some(), "SynthSeg label {id} has no DICOM code");
                assert!(seg::synthseg_rgb(id as i64).is_some(), "SynthSeg label {id} has no colour");
            }
        }
    }

    /// White is L* 100 with no colour; the primaries land where CIELab puts them.
    #[test]
    fn colours_are_scaled_cielab() {
        assert_eq!(seg::dicom_lab([255, 255, 255]), [65535, 32896, 32896]);
        assert_eq!(seg::dicom_lab([0, 0, 0]), [0, 32896, 32896]);
        let [l, a, b] = seg::dicom_lab([255, 0, 0]); // L* 53.2, a* 80.1, b* 67.2
        let unscale = |v: u16, lo: f64, hi: f64| lo + f64::from(v) / 65535.0 * (hi - lo);
        assert!((unscale(l, 0.0, 100.0) - 53.24).abs() < 0.1);
        assert!((unscale(a, -128.0, 127.0) - 80.09).abs() < 0.1);
        assert!((unscale(b, -128.0, 127.0) - 67.20).abs() < 0.1);
    }
}

