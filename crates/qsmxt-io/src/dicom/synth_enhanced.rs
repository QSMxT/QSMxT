//! Tiny synthetic Enhanced MR (multi-frame) series for tests, laid out the way ParaVision exports
//! them: one file per reconstruction, its frames coil by coil, then echo by echo, then slice by
//! slice, each frame naming the coil element it comes from. 8×8 slices, no patient data.

use std::path::{Path, PathBuf};

use dicom::core::value::PrimitiveValue;
use dicom::core::{DataElement, Tag, VR};
use dicom::dictionary_std::{tags, uids};
use dicom::object::meta::FileMetaTableBuilder;
use dicom::object::InMemDicomObject;

/// One synthetic Enhanced MR series.
#[derive(Debug, Clone)]
pub struct Enhanced {
    pub number: i32,
    pub description: String,
    pub protocol: String,
    pub image_type: Vec<String>,
    /// ComplexImageComponent: MAGNITUDE, PHASE or REAL.
    pub component: String,
    /// Echo times (ms).
    pub tes: Vec<f64>,
    /// Coil elements the frames come from, one after another; 0 for a combined image.
    pub coils: usize,
    pub slices: usize,
    /// EchoPulseSequence: GRADIENT or SPIN.
    pub echo_pulse: String,
    pub pulse_sequence: String,
    /// Each frame carries an MR Diffusion Sequence.
    pub diffusion: bool,
    /// The Real World Value Mapping's units (e.g. `Hz`), if any.
    pub units: Option<String>,
    /// RescaleSlope and RescaleIntercept.
    pub rescale: (f64, f64),
    /// AcquisitionTime, HHMMSS.
    pub time: String,
    /// ImageComments, if any.
    pub comments: Option<String>,
}

impl Enhanced {
    /// A ParaVision-like multi-echo gradient echo `part` (MAGNITUDE or PHASE) of protocol `protocol`.
    pub fn mge(number: i32, protocol: &str, component: &str) -> Self {
        let phase = component == "PHASE";
        Enhanced {
            number,
            description: protocol.into(),
            protocol: protocol.into(),
            image_type: ["ORIGINAL", "PRIMARY", "MULTIECHO", "NONE"].map(String::from).to_vec(),
            component: component.into(),
            tes: vec![4.0, 9.0, 14.0],
            coils: 0,
            slices: 4,
            echo_pulse: "GRADIENT".into(),
            pulse_sequence: "Bruker:MGE".into(),
            diffusion: false,
            units: None,
            // Phase stored as integers scaled to radians.
            rescale: if phase { (std::f64::consts::TAU / 4096.0, -std::f64::consts::PI) } else { (1.0, 0.0) },
            time: "100000".into(),
            comments: None,
        }
    }
    pub fn coils(mut self, n: usize) -> Self { self.coils = n; self }
    pub fn tes(mut self, t: &[f64]) -> Self { self.tes = t.to_vec(); self }
    pub fn description(mut self, d: &str) -> Self { self.description = d.into(); self }
    pub fn protocol(mut self, p: &str) -> Self { self.protocol = p.into(); self }
    pub fn component(mut self, c: &str) -> Self { self.component = c.into(); self }
    pub fn image_type(mut self, it: &[&str]) -> Self { self.image_type = it.iter().map(|s| s.to_string()).collect(); self }
    pub fn sequence(mut self, echo_pulse: &str, name: &str) -> Self { self.echo_pulse = echo_pulse.into(); self.pulse_sequence = name.into(); self }
    pub fn diffusion(mut self) -> Self { self.diffusion = true; self }
    pub fn units(mut self, u: &str) -> Self { self.units = Some(u.into()); self }
    pub fn time(mut self, t: &str) -> Self { self.time = t.into(); self }
    pub fn comments(mut self, c: &str) -> Self { self.comments = Some(c.into()); self }

    fn uid(&self) -> String {
        format!("1.2.826.0.1.3680043.10.1234.7{}", self.number)
    }
}

fn strs(v: &[&str]) -> PrimitiveValue {
    PrimitiveValue::Strs(v.iter().map(|s| s.to_string()).collect())
}

fn ds(v: f64) -> String {
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn item(elements: Vec<(Tag, VR, PrimitiveValue)>) -> InMemDicomObject {
    InMemDicomObject::from_element_iter(elements.into_iter().map(|(t, vr, v)| DataElement::new(t, vr, v)))
}

fn seq(tag: Tag, items: Vec<InMemDicomObject>) -> DataElement<InMemDicomObject> {
    DataElement::new(tag, VR::SQ, dicom::core::value::DataSetSequence::from(items))
}

/// A frame's receive coil: the element it comes from marked used, the others not.
fn coil_item(coils: usize, used: usize) -> InMemDicomObject {
    let mut coil = item(vec![
        (tags::RECEIVE_COIL_NAME, VR::SH, "Synthetic coil".into()),
        (tags::RECEIVE_COIL_TYPE, VR::CS, if coils > 0 { "MULTICOIL" } else { "VOLUME" }.into()),
    ]);
    if coils > 0 {
        let elements = (0..coils)
            .map(|c| item(vec![
                (tags::MULTI_COIL_ELEMENT_NAME, VR::SH, format!("Element {}", c + 1).into()),
                (tags::MULTI_COIL_ELEMENT_USED, VR::CS, if c == used { "YES" } else { "NO" }.into()),
            ]))
            .collect();
        coil.put(seq(tags::MULTI_COIL_DEFINITION_SEQUENCE, elements));
    }
    coil
}

/// One frame's functional groups.
fn frame(s: &Enhanced, coil: usize, echo: usize, k: usize) -> InMemDicomObject {
    let mut index: Vec<u32> = Vec::new();
    if s.coils > 0 {
        index.push(coil as u32 + 1);
    }
    index.extend([echo as u32 + 1, 1, k as u32 + 1]);
    let mut f = InMemDicomObject::new_empty();
    f.put(seq(tags::FRAME_CONTENT_SEQUENCE, vec![item(vec![
        (tags::STACK_ID, VR::SH, "1".into()),
        (tags::IN_STACK_POSITION_NUMBER, VR::UL, PrimitiveValue::from(k as u32 + 1)),
        (tags::TEMPORAL_POSITION_INDEX, VR::UL, PrimitiveValue::from(1u32)),
        (tags::DIMENSION_INDEX_VALUES, VR::UL, PrimitiveValue::U32(index.into())),
    ])]));
    f.put(seq(tags::PLANE_POSITION_SEQUENCE, vec![item(vec![
        (tags::IMAGE_POSITION_PATIENT, VR::DS, PrimitiveValue::Strs(["-4".to_string(), "-4".to_string(), ds(k as f64)].into_iter().collect())),
    ])]));
    f.put(seq(tags::MR_ECHO_SEQUENCE, vec![item(vec![(tags::EFFECTIVE_ECHO_TIME, VR::FD, PrimitiveValue::from(s.tes[echo]))])]));
    if s.coils > 0 {
        f.put(seq(tags::MR_RECEIVE_COIL_SEQUENCE, vec![coil_item(s.coils, coil)]));
    }
    if s.diffusion {
        f.put(seq(tags::MR_DIFFUSION_SEQUENCE, vec![item(vec![
            (tags::DIFFUSION_B_VALUE, VR::FD, PrimitiveValue::from(1000.0f64)),
            (tags::DIFFUSION_DIRECTIONALITY, VR::CS, "ISOTROPIC".into()),
        ])]));
    }
    f
}

/// The functional groups every frame shares.
fn shared(s: &Enhanced) -> InMemDicomObject {
    let mut g = InMemDicomObject::new_empty();
    g.put(seq(tags::PIXEL_MEASURES_SEQUENCE, vec![item(vec![
        (tags::PIXEL_SPACING, VR::DS, strs(&["1", "1"])),
        (tags::SLICE_THICKNESS, VR::DS, "1".into()),
    ])]));
    g.put(seq(tags::PLANE_ORIENTATION_SEQUENCE, vec![item(vec![
        (tags::IMAGE_ORIENTATION_PATIENT, VR::DS, strs(&["1", "0", "0", "0", "1", "0"])),
    ])]));
    g.put(seq(tags::MR_IMAGE_FRAME_TYPE_SEQUENCE, vec![item(vec![
        (tags::FRAME_TYPE, VR::CS, PrimitiveValue::Strs(s.image_type.iter().cloned().collect())),
        (tags::COMPLEX_IMAGE_COMPONENT, VR::CS, s.component.as_str().into()),
    ])]));
    g.put(seq(tags::MR_TIMING_AND_RELATED_PARAMETERS_SEQUENCE, vec![item(vec![
        (tags::REPETITION_TIME, VR::FD, PrimitiveValue::from(30.0f64)),
        (tags::FLIP_ANGLE, VR::FD, PrimitiveValue::from(15.0f64)),
    ])]));
    g.put(seq(tags::PIXEL_VALUE_TRANSFORMATION_SEQUENCE, vec![item(vec![
        (tags::RESCALE_INTERCEPT, VR::DS, ds(s.rescale.1).as_str().into()),
        (tags::RESCALE_SLOPE, VR::DS, ds(s.rescale.0).as_str().into()),
        (tags::RESCALE_TYPE, VR::LO, "US".into()),
    ])]));
    if s.coils == 0 {
        g.put(seq(tags::MR_RECEIVE_COIL_SEQUENCE, vec![coil_item(0, 0)]));
    }
    if let Some(u) = &s.units {
        let code = item(vec![
            (tags::CODE_VALUE, VR::SH, u.as_str().into()),
            (tags::CODING_SCHEME_DESIGNATOR, VR::SH, "UCUM".into()),
            (tags::CODE_MEANING, VR::LO, u.as_str().into()),
        ]);
        let mut map = item(vec![
            (tags::LUT_EXPLANATION, VR::LO, "PixelUnit".into()),
            (tags::REAL_WORLD_VALUE_INTERCEPT, VR::FD, PrimitiveValue::from(0.0f64)),
            (tags::REAL_WORLD_VALUE_SLOPE, VR::FD, PrimitiveValue::from(1.0f64)),
            (tags::REAL_WORLD_VALUE_FIRST_VALUE_MAPPED, VR::US, PrimitiveValue::from(0u16)),
            (tags::REAL_WORLD_VALUE_LAST_VALUE_MAPPED, VR::US, PrimitiveValue::from(4095u16)),
        ]);
        map.put(seq(tags::MEASUREMENT_UNITS_CODE_SEQUENCE, vec![code]));
        g.put(seq(tags::REAL_WORLD_VALUE_MAPPING_SEQUENCE, vec![map]));
    }
    g
}

/// Write `s` into `dir` as one Enhanced MR file; returns it.
pub fn write_enhanced(dir: &Path, s: &Enhanced) -> PathBuf {
    fs_err::create_dir_all(dir).unwrap();
    let uid = s.uid();
    let sop_uid = format!("{uid}.1");
    let mut o = InMemDicomObject::new_empty();
    let mut put = |tag: Tag, vr: VR, v: PrimitiveValue| {
        o.put(DataElement::new(tag, vr, v));
    };
    put(tags::SPECIFIC_CHARACTER_SET, VR::CS, "ISO_IR 100".into());
    put(tags::IMAGE_TYPE, VR::CS, PrimitiveValue::Strs(s.image_type.iter().cloned().collect()));
    put(tags::SOP_CLASS_UID, VR::UI, uids::ENHANCED_MR_IMAGE_STORAGE.into());
    put(tags::SOP_INSTANCE_UID, VR::UI, sop_uid.as_str().into());
    put(tags::STUDY_DATE, VR::DA, "20240101".into());
    put(tags::CONTENT_DATE, VR::DA, "20240101".into());
    put(tags::STUDY_TIME, VR::TM, "095500".into());
    put(tags::ACQUISITION_DATE_TIME, VR::DT, format!("20240101{}", s.time).as_str().into());
    put(tags::CONTENT_TIME, VR::TM, s.time.as_str().into());
    put(tags::MODALITY, VR::CS, "MR".into());
    put(tags::MANUFACTURER, VR::LO, "Bruker BioSpin MRI GmbH".into());
    put(tags::SERIES_DESCRIPTION, VR::LO, s.description.as_str().into());
    put(tags::PATIENT_NAME, VR::PN, "synth01".into());
    put(tags::PATIENT_ID, VR::LO, "synth01".into());
    put(tags::PATIENT_POSITION, VR::CS, "HFS".into());
    put(tags::MAGNETIC_FIELD_STRENGTH, VR::DS, "7".into());
    put(tags::IMAGING_FREQUENCY, VR::DS, "300.4".into());
    put(tags::PROTOCOL_NAME, VR::LO, s.protocol.as_str().into());
    put(tags::PULSE_SEQUENCE_NAME, VR::SH, s.pulse_sequence.as_str().into());
    put(tags::ECHO_PULSE_SEQUENCE, VR::CS, s.echo_pulse.as_str().into());
    put(tags::MR_ACQUISITION_TYPE, VR::CS, "3D".into());
    put(tags::COMPLEX_IMAGE_COMPONENT, VR::CS, s.component.as_str().into());
    put(tags::STUDY_INSTANCE_UID, VR::UI, "1.2.826.0.1.3680043.10.1234.1".into());
    put(tags::SERIES_INSTANCE_UID, VR::UI, uid.as_str().into());
    put(tags::SERIES_NUMBER, VR::IS, s.number.to_string().as_str().into());
    put(tags::INSTANCE_NUMBER, VR::IS, "1".into());
    put(tags::FRAME_OF_REFERENCE_UID, VR::UI, "1.2.826.0.1.3680043.10.1234.1.9".into());
    put(tags::SAMPLES_PER_PIXEL, VR::US, PrimitiveValue::from(1u16));
    put(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2".into());
    put(tags::ROWS, VR::US, PrimitiveValue::from(8u16));
    put(tags::COLUMNS, VR::US, PrimitiveValue::from(8u16));
    put(tags::BITS_ALLOCATED, VR::US, PrimitiveValue::from(16u16));
    put(tags::BITS_STORED, VR::US, PrimitiveValue::from(12u16));
    put(tags::HIGH_BIT, VR::US, PrimitiveValue::from(11u16));
    put(tags::PIXEL_REPRESENTATION, VR::US, PrimitiveValue::from(0u16));
    if let Some(c) = &s.comments {
        put(tags::IMAGE_COMMENTS, VR::LT, c.as_str().into());
    }

    let coils = s.coils.max(1);
    let mut dims = Vec::new();
    let pointer = |t: Tag| PrimitiveValue::Tags([t].into_iter().collect());
    if s.coils > 0 {
        dims.push((tags::MULTI_COIL_DEFINITION_SEQUENCE, tags::MR_RECEIVE_COIL_SEQUENCE, "COIL"));
    }
    dims.extend([
        (tags::EFFECTIVE_ECHO_TIME, tags::MR_ECHO_SEQUENCE, "ECHO"),
        (tags::STACK_ID, tags::FRAME_CONTENT_SEQUENCE, "SLICE PACKAGE"),
        (tags::IN_STACK_POSITION_NUMBER, tags::FRAME_CONTENT_SEQUENCE, "SLICE"),
    ]);
    let dimension_items = dims
        .into_iter()
        .map(|(t, group, label)| item(vec![
            (tags::DIMENSION_INDEX_POINTER, VR::AT, pointer(t)),
            (tags::FUNCTIONAL_GROUP_POINTER, VR::AT, pointer(group)),
            (tags::DIMENSION_DESCRIPTION_LABEL, VR::LO, label.into()),
        ]))
        .collect();
    let mut frames = Vec::new();
    let mut pixels: Vec<u16> = Vec::new();
    for c in 0..coils {
        for e in 0..s.tes.len() {
            for k in 0..s.slices {
                frames.push(frame(s, c, e, k));
                pixels.extend((0..64u16).map(|i| (s.number as u16).wrapping_mul(7).wrapping_add(i * 3 + k as u16 * 11 + e as u16 * 5 + c as u16 * 101) % 4000));
            }
        }
    }
    let n = frames.len();
    o.put(DataElement::new(tags::NUMBER_OF_FRAMES, VR::IS, n.to_string()));
    o.put(seq(tags::DIMENSION_INDEX_SEQUENCE, dimension_items));
    o.put(seq(tags::SHARED_FUNCTIONAL_GROUPS_SEQUENCE, vec![shared(s)]));
    o.put(seq(tags::PER_FRAME_FUNCTIONAL_GROUPS_SEQUENCE, frames));
    o.put(DataElement::new(tags::PIXEL_DATA, VR::OW, PrimitiveValue::U16(pixels.into())));

    let path = dir.join(format!("e{}.dcm", s.number));
    o.with_meta(
        FileMetaTableBuilder::new()
            .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
            .media_storage_sop_class_uid(uids::ENHANCED_MR_IMAGE_STORAGE)
            .media_storage_sop_instance_uid(sop_uid.as_str()),
    )
    .unwrap()
    .write_to_file(&path)
    .unwrap();
    path
}

/// A ParaVision study: a multi-echo gradient echo exported as the scanner's combined magnitude,
/// and as each coil's magnitude and phase; ParaVision's fitted map of it; a field map in Hz that
/// carries the gradient echo's name as its description; a spin-echo structural; a diffusion scan.
pub fn write_paravision_study(dir: &Path) {
    let mge = "T2star_map_3D_QSM";
    write_enhanced(dir, &Enhanced::mge(60001, mge, "MAGNITUDE"));
    let fit = Enhanced::mge(60002, mge, "REAL").description("Parameter maps T2 relaxation, bg: Otsu.")
        .image_type(&["ORIGINAL", "PRIMARY", "NON_PARALLEL", "NONE"]).tes(&[4.0]);
    write_enhanced(dir, &fit);
    write_enhanced(dir, &Enhanced::mge(60003, mge, "MAGNITUDE").coils(2));
    write_enhanced(dir, &Enhanced::mge(60004, mge, "PHASE").coils(2));
    let field = Enhanced::mge(70001, mge, "MAGNITUDE").protocol("B0Map-ADJ_B0MAP").units("Hz")
        .image_type(&["ORIGINAL", "PRIMARY", "VOLUME", "NONE"]).sequence("GRADIENT", "Bruker:FieldMap").tes(&[1.6]).time("101000");
    write_enhanced(dir, &field);
    let rare = Enhanced::mge(30001, "T2_cor", "MAGNITUDE").image_type(&["ORIGINAL", "PRIMARY", "VOLUME", "NONE"])
        .sequence("SPIN", "Bruker:RARE").tes(&[30.0]).time("094000");
    write_enhanced(dir, &rare);
    let dti = Enhanced::mge(130001, "DTI_EPI", "MAGNITUDE").image_type(&["ORIGINAL", "PRIMARY", "VOLUME", "NONE"])
        .sequence("GRADIENT", "Bruker:DtiEpi").diffusion().tes(&[32.0]).time("103000");
    write_enhanced(dir, &dti);
}

/// A ParaVision multi-echo gradient echo reconstructed twice, plain (combined magnitude 60001,
/// each coil's magnitude and phase 60003, 60004) and denoised (60005, 60007, 60008): the
/// reconstructions differ only in ImageComments, as ParaVision writes its denoising.
pub fn write_paravision_denoised(dir: &Path) {
    let mge = "T2star_map_3D_QSM";
    let denoised = r#"Denoising {"level":100,"name":"synthetic","nickname":"Large"}"#;
    write_enhanced(dir, &Enhanced::mge(60001, mge, "MAGNITUDE"));
    write_enhanced(dir, &Enhanced::mge(60005, mge, "MAGNITUDE").comments(denoised));
    write_enhanced(dir, &Enhanced::mge(60003, mge, "MAGNITUDE").coils(2));
    write_enhanced(dir, &Enhanced::mge(60004, mge, "PHASE").coils(2));
    write_enhanced(dir, &Enhanced::mge(60007, mge, "MAGNITUDE").coils(2).comments(denoised));
    write_enhanced(dir, &Enhanced::mge(60008, mge, "PHASE").coils(2).comments(denoised));
}
