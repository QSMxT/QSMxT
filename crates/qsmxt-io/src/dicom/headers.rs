//! How two series' headers differ, for telling reconstructions of one acquisition apart
//! ([`qsmxt_engine::dicom::recon`]).
//!
//! The first file of each series is read up to its pixel data and every top-level public
//! attribute with a text or number value is compared. Left out: sequences, binary values, UIDs,
//! dates and times, and the attributes that differ between any two series or files (series,
//! instance and acquisition numbers, sizes, pixel value ranges, scaling and display windows), so
//! what is left is what the reconstructions were made with.

use std::path::Path;

use dicom::core::dictionary::{DataDictionary, DataDictionaryEntry};
use dicom::core::{Tag, VR};
use dicom::dictionary_std::{tags, StandardDataDictionary};
use dicom::object::{InMemDicomObject, OpenFileOptions};

use qsmxt_engine::dicom::{DicomSeries, HeaderDiff};

use super::{element_str, read_headerless};

/// Attributes that differ between any two series or files of one acquisition.
const IGNORED: &[Tag] = &[
    tags::SERIES_NUMBER,
    tags::INSTANCE_NUMBER,
    tags::ACQUISITION_NUMBER,
    tags::NUMBER_OF_FRAMES,
    tags::ROWS,
    tags::COLUMNS,
    tags::IMAGES_IN_ACQUISITION,
    tags::SMALLEST_IMAGE_PIXEL_VALUE,
    tags::LARGEST_IMAGE_PIXEL_VALUE,
    tags::SMALLEST_PIXEL_VALUE_IN_SERIES,
    tags::LARGEST_PIXEL_VALUE_IN_SERIES,
    tags::WINDOW_CENTER,
    tags::WINDOW_WIDTH,
    tags::WINDOW_CENTER_WIDTH_EXPLANATION,
    tags::RESCALE_INTERCEPT,
    tags::RESCALE_SLOPE,
    tags::IMAGE_POSITION_PATIENT,
    tags::SLICE_LOCATION,
    tags::ECHO_TIME,
    tags::ECHO_NUMBERS,
    tags::IN_STACK_POSITION_NUMBER,
    tags::TEMPORAL_POSITION_IDENTIFIER,
    tags::TRIGGER_TIME,
    tags::IMAGE_INDEX,
];

/// The header of a series' first file, up to its pixel data.
fn read_header(path: &Path) -> Option<InMemDicomObject> {
    match OpenFileOptions::new().read_until(tags::PIXEL_DATA).open_file(path) {
        Ok(o) => Some(o.into_inner()),
        Err(_) => read_headerless(path, false),
    }
}

/// The attributes compared, as `(tag, value)` in tag order.
fn compared(obj: &InMemDicomObject) -> Vec<(Tag, String)> {
    obj.iter()
        .filter(|e| {
            let tag = e.header().tag;
            tag.group() % 2 == 0
                && tag.group() > 0x0002
                && !IGNORED.contains(&tag)
                && !matches!(e.vr(), VR::SQ | VR::UI | VR::DA | VR::TM | VR::DT | VR::OB | VR::OW | VR::OF | VR::OD | VR::OL | VR::OV | VR::UN)
        })
        .filter_map(|e| e.to_str().ok().map(|v| (e.header().tag, v.trim().trim_end_matches('\0').trim().to_string())))
        .collect()
}

/// Two values that are the same: equal text, or numbers equal to a millionth.
fn same_value(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let nums = |s: &str| s.split('\\').map(|v| v.trim().parse::<f64>()).collect::<Result<Vec<_>, _>>();
    match (nums(a), nums(b)) {
        (Ok(x), Ok(y)) => x.len() == y.len() && x.iter().zip(&y).all(|(p, q)| (p - q).abs() <= 1e-6 * p.abs().max(q.abs()).max(1e-12)),
        _ => false,
    }
}

/// `ImageComments` → `Image Comments`.
fn words(alias: &str) -> String {
    let mut out = String::new();
    for (i, c) in alias.chars().enumerate() {
        if i > 0 && c.is_ascii_uppercase() && !out.ends_with(' ') && out.chars().last().is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit()) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

fn field_name(tag: Tag) -> String {
    StandardDataDictionary.by_tag(tag).map(|e| words(e.alias())).unwrap_or_else(|| format!("({:04X},{:04X})", tag.group(), tag.element()))
}

/// The headers in which `b` differs from `a`, or `None` when they are not of the same acquisition
/// (another study or frame of reference) or a header cannot be read.
pub(super) fn header_differences(a: &DicomSeries, b: &DicomSeries) -> Option<Vec<HeaderDiff>> {
    let (ha, hb) = (read_header(a.files.first()?)?, read_header(b.files.first()?)?);
    for tag in [tags::STUDY_INSTANCE_UID, tags::FRAME_OF_REFERENCE_UID] {
        let (x, y) = (element_str(&ha, tag), element_str(&hb, tag));
        if !x.is_empty() && !y.is_empty() && x != y {
            return None;
        }
    }
    let (va, vb) = (compared(&ha), compared(&hb));
    let mut tags_all: Vec<Tag> = va.iter().chain(&vb).map(|(t, _)| *t).collect();
    tags_all.sort();
    tags_all.dedup();
    let value = |v: &[(Tag, String)], t: Tag| v.iter().find(|(x, _)| *x == t).map(|(_, s)| s.clone()).unwrap_or_default();
    Some(
        tags_all
            .into_iter()
            .filter(|&t| !same_value(&value(&va, t), &value(&vb, t)))
            .map(|t| HeaderDiff { field: field_name(t), value: value(&vb, t) })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribute_names_are_words() {
        assert_eq!(words("ImageComments"), "Image Comments");
        assert_eq!(field_name(tags::SOFTWARE_VERSIONS), "Software Versions");
        assert_eq!(field_name(Tag(0x0019, 0x1001)), "(0019,1001)");
    }

    #[test]
    fn numbers_equal_to_a_millionth_are_the_same() {
        assert!(same_value("7.05638519497067", "7.05638519497066"));
        assert!(same_value("1\\2", "1.0\\2.0"));
        assert!(!same_value("1", "1.1"));
        assert!(!same_value("a", "b"));
    }
}
