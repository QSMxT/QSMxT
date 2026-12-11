//! Several reconstructions of one acquisition: which series they are, what tells them apart, and
//! which one is converted.
//!
//! Scanners can reconstruct one acquisition more than once (a plain and a denoised
//! reconstruction, say) and export each as its own series. Two series of one run are
//! reconstructions of the same acquisition when they are the same kind of gradient-echo part or structural (part, coils,
//! echo times, inversion time and acquisition settings) of the same study and frame of reference,
//! and nothing QSMxT names series by tells them apart: the same ImageType markers and the same
//! description, or both plain ORIGINAL images. Two that hold the same pixels are one export
//! repeated, and the second is skipped.
//!
//! Otherwise the headers say how they differ: every top-level public header of the two series'
//! first files is compared, leaving out what differs between any two series (UIDs, dates and
//! times, series and instance numbers, sizes, pixel value ranges and scaling). The first
//! reconstruction (lowest series number) is converted. The others are kept, left out of the
//! conversion until chosen, each with a note saying what differs and a numbered `rec-` label
//! (`rec-2`, `rec-3`, …), so `qsmxt run` does not process one acquisition twice.

use serde::Serialize;

use super::classify::recon_tokens;
use super::group::{is_plain_original, same_coils, tes_overlap};
use super::{DicomSeries, ScanReport, SeriesType};

/// A header that differs between two reconstructions: its name and the later one's value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HeaderDiff {
    /// The attribute's name in words (`Image Comments`).
    pub field: String,
    /// Its value in the later reconstruction (empty when that one does not have it).
    pub value: String,
}

/// A series' place among the reconstructions of its acquisition.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reconstruction {
    /// 1 for the one converted unless another is chosen (the lowest series number); 2, 3, … for
    /// the others, in series-number order. It is the number in the `rec-` label.
    pub index: u32,
    /// How many reconstructions the acquisition has.
    pub count: u32,
    /// The series number of the first reconstruction.
    pub first_series: i32,
    /// The headers in which this one differs from the first (for the first: every header in
    /// which another one differs, with that one's value). Empty when only the pixels differ.
    pub differs: Vec<HeaderDiff>,
}

impl Reconstruction {
    /// `differs in Image Comments: Denoising {"level":100,…}`, or that only the pixels differ.
    pub fn differs_text(&self) -> String {
        if self.differs.is_empty() {
            return "the same headers, other pixel values".to_string();
        }
        const SHOWN: usize = 3;
        let mut parts: Vec<String> = self
            .differs
            .iter()
            .take(SHOWN)
            .map(|d| if d.value.is_empty() { format!("{} (empty)", d.field) } else { format!("{}: {}", d.field, shorten(&d.value, 48)) })
            .collect();
        if self.differs.len() > SHOWN {
            parts.push(format!("{} more", self.differs.len() - SHOWN));
        }
        format!("differs in {}", parts.join("; "))
    }

    /// The fields only, for the first reconstruction's note.
    fn fields_text(&self) -> String {
        if self.differs.is_empty() {
            return "only in pixel values".to_string();
        }
        let names: Vec<&str> = self.differs.iter().map(|d| d.field.as_str()).collect();
        format!("in {}", names.join(", "))
    }
}

/// `text` cut to `max` characters, with `…` when cut.
fn shorten(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(max - 1).collect::<String>())
    }
}

/// How two series of one run are compared: their pixels, and their headers.
pub trait CompareSeries {
    /// Whether the two series hold the same pixel data.
    fn identical(&mut self, a: &DicomSeries, b: &DicomSeries) -> bool;
    /// The headers in which `b` differs from `a` (empty when none does), or `None` when they are
    /// not of the same acquisition (another study or frame of reference).
    fn header_differences(&mut self, a: &DicomSeries, b: &DicomSeries) -> Option<Vec<HeaderDiff>>;
}

/// A pixel comparison alone: headers are taken to be the same.
impl<F: FnMut(&DicomSeries, &DicomSeries) -> bool> CompareSeries for F {
    fn identical(&mut self, a: &DicomSeries, b: &DicomSeries) -> bool {
        self(a, b)
    }
    fn header_differences(&mut self, _: &DicomSeries, _: &DicomSeries) -> Option<Vec<HeaderDiff>> {
        Some(Vec::new())
    }
}

/// Whether `b` could be another reconstruction of `a`'s acquisition: the same kind of image (a
/// gradient-echo part or a structural; the scanner's maps are named apart by [`super::naming`]),
/// coils, echoes, inversion time and settings, and nothing QSMxT names series by tells them apart.
fn same_kind(a: &DicomSeries, b: &DicomSeries) -> bool {
    let kind = a.series_type;
    kind == b.series_type
        && (kind.is_complex_part() || matches!(kind, SeriesType::T1w | SeriesType::Inversion))
        && same_coils(a, b)
        && tes_overlap(a, b)
        && a.inversion_times == b.inversion_times
        && a.settings == b.settings
        && recon_tokens(&a.image_type) == recon_tokens(&b.image_type)
        && (a.description == b.description || (is_plain_original(a) && is_plain_original(b)))
}

/// Finds the reconstructions of each acquisition in one run (`series` in series-number order):
/// repeated exports are skipped, and of several reconstructions only the first is converted.
pub(super) fn resolve_reconstructions<C: CompareSeries>(run_label: &str, series: &mut [DicomSeries], report: &mut ScanReport, cmp: &mut C) {
    let n = series.len();
    // For each series, the first reconstruction it is another one of, and how it differs.
    let mut first_of: Vec<Option<(usize, Vec<HeaderDiff>)>> = vec![None; n];
    for j in 1..n {
        for i in 0..j {
            let (a, b) = (&series[i], &series[j]);
            if first_of[i].is_some() || a.series_type == SeriesType::Skip || !same_kind(a, b) {
                continue;
            }
            if is_plain_original(a) && is_plain_original(b) && cmp.identical(a, b) {
                let (a_name, b_name) = (a.display_name(), b.display_name());
                report.notes.push(format!("{run_label}: {b_name} has the same images as {a_name}; converting {a_name} only"));
                let b = &mut series[j];
                b.note = Some(format!("same images as {a_name}; not converted again"));
                b.series_type = SeriesType::Skip;
                break;
            }
            if let Some(d) = cmp.header_differences(a, b) {
                first_of[j] = Some((i, d));
                break;
            }
        }
    }

    for i in 0..n {
        let others: Vec<(usize, Vec<HeaderDiff>)> =
            first_of.iter().enumerate().filter_map(|(j, f)| f.as_ref().filter(|(k, _)| *k == i).map(|(_, d)| (j, d.clone()))).collect();
        if others.is_empty() {
            continue;
        }
        let count = others.len() as u32 + 1;
        let first_series = series[i].series_number;
        let first_name = series[i].display_name();
        let mut all: Vec<HeaderDiff> = Vec::new();
        for (k, (j, differs)) in others.iter().enumerate() {
            for d in differs {
                if !all.iter().any(|x| x.field == d.field) {
                    all.push(d.clone());
                }
            }
            let r = Reconstruction { index: k as u32 + 2, count, first_series, differs: differs.clone() };
            let s = &mut series[*j];
            s.note = Some(format!("another reconstruction of {first_name}, left out unless chosen; {}", r.differs_text()));
            s.series_type = SeriesType::Skip;
            s.recon = Some(r);
        }
        let first = Reconstruction { index: 1, count, first_series, differs: all };
        let numbers: Vec<String> = others.iter().map(|(j, _)| series[*j].series_number.to_string()).collect();
        let what = if count == 2 { "another reconstruction" } else { "other reconstructions" };
        series[i].note = Some(format!("converted; series {} {} {what} of this acquisition, differing {}",
            numbers.join(", "), if count == 2 { "is" } else { "are" }, first.fields_text()));
        report.notes.push(format!(
            "{run_label}: series {first_series} and {} are {count} reconstructions of one acquisition, differing {}; \
             series {first_series} is converted, and {} can be chosen in the Series table (dicom-convert --tui)",
            numbers.join(", "), first.fields_text(), if count == 2 { "the other" } else { "the others" }
        ));
        series[i].recon = Some(first);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(differs: &[(&str, &str)]) -> Reconstruction {
        Reconstruction {
            index: 2,
            count: 2,
            first_series: 3,
            differs: differs.iter().map(|(f, v)| HeaderDiff { field: f.to_string(), value: v.to_string() }).collect(),
        }
    }

    #[test]
    fn what_differs_is_said_in_a_few_words() {
        let long = r#"Denoising {"level":100,"name":"DN4Cx_PZS_N48_L3_ExCCNorm","nickname":"Large"}"#;
        assert_eq!(r(&[("Image Comments", long)]).differs_text(), r#"differs in Image Comments: Denoising {"level":100,"name":"DN4Cx_PZS_N48_L3…"#);
        assert_eq!(r(&[("Image Comments", "")]).differs_text(), "differs in Image Comments (empty)");
        assert_eq!(r(&[]).differs_text(), "the same headers, other pixel values");
        let many = r(&[("A", "1"), ("B", "2"), ("C", "3"), ("D", "4"), ("E", "5")]);
        assert_eq!(many.differs_text(), "differs in A: 1; B: 2; C: 3; 2 more");
        assert_eq!(many.fields_text(), "in A, B, C, D, E");
    }
}
