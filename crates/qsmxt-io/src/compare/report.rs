//! `report.html`: one self-contained page showing the variants side by side. It has the
//! variants' table, one dot plot per structure of the mean χ each variant gave (one dot per
//! subject), and a grid of each variant's susceptibility map through the middle slice at one
//! window, with links to each variant's methods text.

use std::fmt::Write as _;
use std::path::Path;

use crate::variants::{self, Record};

/// The window the slices are drawn at, in ppm.
const WINDOW_PPM: f64 = 0.1;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Standard base64, for the slices' data URIs.
fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A grayscale PNG of `pixels` (row by row, `w` wide), as a data URI.
fn png_uri(pixels: &[u8], w: usize, h: usize) -> Option<String> {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, w as u32, h as u32);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(pixels).ok()?;
    }
    Some(format!("data:image/png;base64,{}", base64(&buf)))
}

/// The middle axial slice of the map at `path`, windowed to ±[`WINDOW_PPM`], flipped so anterior
/// is up, as a data URI.
pub(super) fn mid_slice(path: &Path) -> Option<String> {
    let nii = qsm_core::io::read_nifti_file(path).ok()?;
    let (nx, ny, nz) = nii.dims;
    let z = nz / 2;
    let mut px = Vec::with_capacity(nx * ny);
    for y in (0..ny).rev() {
        for x in 0..nx {
            let v = *nii.data.get(x + y * nx + z * nx * ny)?;
            let t = ((v + WINDOW_PPM) / (2.0 * WINDOW_PPM)).clamp(0.0, 1.0);
            px.push((t * 255.0).round() as u8);
        }
    }
    png_uri(&px, nx, ny)
}

/// Each variant's susceptibility maps, by subject label (`sub-01`, `sub-01_ses-pre`): its
/// published `*_Chimap.nii*` that are not a variant of the map (`desc-`).
fn chimaps(dir: &Path) -> Vec<(String, std::path::PathBuf)> {
    let pattern = format!("{}/sub-*/**/*_Chimap.nii*", dir.display());
    let mut out: Vec<(String, std::path::PathBuf)> = glob::glob(&pattern).map(|g| g.flatten().filter_map(|p| {
        let name = p.file_name()?.to_string_lossy().into_owned();
        if name.contains("desc-") || !p.to_string_lossy().contains("/anat/") {
            return None;
        }
        Some((name.trim_end_matches(".gz").trim_end_matches(".nii").trim_end_matches("_Chimap").to_string(), p))
    }).collect()).unwrap_or_default();
    out.sort();
    out
}

/// The mean χ per (structure, variant, subject) in the stacked statistics, Chimap rows only.
fn means(stats: &str) -> Vec<(String, String, String, f64)> {
    let mut lines = stats.lines();
    let Some(header) = lines.next() else { return vec![] };
    let cols: Vec<&str> = header.split('\t').collect();
    let at = |c: &str| cols.iter().position(|h| *h == c);
    let (Some(v), Some(s), Some(m), Some(n), Some(mean)) = (at("variant"), at("subject"), at("map"), at("name"), at("mean")) else {
        return vec![];
    };
    lines.filter_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        (f.get(m) == Some(&crate::pipeline::stats::CHIMAP)).then_some(())?;
        Some((f.get(n)?.to_string(), f.get(v)?.to_string(), f.get(s)?.to_string(), f.get(mean)?.parse().ok()?))
    }).collect()
}

/// One structure's dot plot: a row per variant, a dot per subject's mean χ.
fn dot_plot(structure: &str, rows: &[(String, String, String, f64)], variants: &[String]) -> String {
    let vals: Vec<f64> = rows.iter().map(|r| r.3).collect();
    let (lo, hi) = vals.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
    let (lo, hi) = if hi - lo < 1e-9 { (lo - 0.01, hi + 0.01) } else { (lo, hi) };
    let (left, width, row_h) = (220.0, 420.0, 18.0);
    let x = |v: f64| left + (v - lo) / (hi - lo) * width;
    let h = row_h * variants.len() as f64 + 30.0;
    let mut svg = format!("<figure><figcaption>{}</figcaption><svg width=\"{}\" height=\"{h}\" role=\"img\">",
        esc(structure), left + width + 20.0);
    for (i, v) in variants.iter().enumerate() {
        let y = 10.0 + row_h * i as f64 + row_h / 2.0;
        let _ = write!(svg, "<text x=\"{}\" y=\"{}\" text-anchor=\"end\">{}</text>", left - 8.0, y + 4.0, esc(v));
        let _ = write!(svg, "<line x1=\"{left}\" x2=\"{}\" y1=\"{y}\" y2=\"{y}\" class=\"grid\"/>", left + width);
        for r in rows.iter().filter(|r| r.1 == *v) {
            let _ = write!(svg, "<circle cx=\"{:.1}\" cy=\"{y}\" r=\"4\"><title>{} {}: {:.4} ppm</title></circle>",
                x(r.3), esc(&r.2), esc(v), r.3);
        }
    }
    let base = 10.0 + row_h * variants.len() as f64 + 14.0;
    let _ = write!(svg, "<text x=\"{left}\" y=\"{base}\">{lo:.4}</text><text x=\"{}\" y=\"{base}\" text-anchor=\"end\">{hi:.4} ppm</text>",
        left + width);
    svg.push_str("</svg></figure>\n");
    svg
}

/// The report for `records`, written in `dir` (its links are relative to it), from the stacked
/// statistics `stats` when there are any.
pub(super) fn html(base: &Path, dir: &Path, records: &[Record], stats: Option<&str>) -> String {
    let container = variants::container(base);
    let link = |slug: &str, file: &str| {
        let target = container.join(slug).join(file);
        pathdiff(&target, dir).unwrap_or(target).display().to_string()
    };
    let mut s = String::from("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
        <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>QSMxT variants</title><style>\
        body{font-family:system-ui,sans-serif;margin:16px;color:#1d1d1f;background:#fff}\
        table{border-collapse:collapse}td,th{border:1px solid #ccc;padding:3px 8px;text-align:left}\
        svg text{font-size:12px}circle{fill:#3366cc;opacity:.8}.grid{stroke:#ddd}\
        .grid-maps img{image-rendering:pixelated;width:160px}figure{margin:12px 0}\
        @media (prefers-color-scheme: dark){body{background:#111;color:#eee}td,th{border-color:#444}svg text{fill:#eee}}\
        </style></head><body><h1>QSMxT variants</h1>\n");
    s.push_str("<p>The variants' results side by side. No variant is ranked or scored: without a reference \
        there is no ground truth to measure them against.</p>\n<h2>Variants</h2>\n<table><tr><th>Variant</th>\
        <th>Name</th><th>Status</th><th>Runs</th><th>Axis values</th><th>Methods</th></tr>\n");
    for r in records {
        let axes: Vec<String> = r.axis_values.iter().map(|(k, v)| format!("{k} = {}", v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))).collect();
        let _ = writeln!(s, "<tr><td>{}</td><td>{}</td><td>{}</td><td>{} ok, {} failed</td><td>{}</td><td><a href=\"{}\">methods.md</a></td></tr>",
            esc(&r.slug), esc(&r.name), esc(&r.status), r.runs_ok, r.runs_failed, esc(&axes.join("; ")), esc(&link(&r.slug, "methods.md")));
    }
    s.push_str("</table>\n");
    let slugs: Vec<String> = records.iter().map(|r| r.slug.clone()).collect();
    let rows = stats.map(means).unwrap_or_default();
    if !rows.is_empty() {
        s.push_str("<h2>Mean χ per structure</h2>\n<p>One dot per subject.</p>\n");
        let mut structures: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        structures.dedup();
        let mut seen = std::collections::BTreeSet::new();
        for st in structures.into_iter().filter(|st| seen.insert(st.to_string())) {
            let these: Vec<_> = rows.iter().filter(|r| r.0 == st).cloned().collect();
            s.push_str(&dot_plot(st, &these, &slugs));
        }
    }
    let maps: Vec<(String, Vec<(String, std::path::PathBuf)>)> = records.iter().map(|r| (r.slug.clone(), chimaps(&container.join(&r.slug)))).collect();
    let mut subjects: Vec<String> = maps.iter().flat_map(|(_, m)| m.iter().map(|(s, _)| s.clone())).collect();
    subjects.sort();
    subjects.dedup();
    if !subjects.is_empty() {
        let _ = writeln!(s, "<h2>Susceptibility, middle slice</h2>\n<p>Each map at ±{WINDOW_PPM} ppm.</p>\n<table class=\"grid-maps\"><tr><th></th>");
        for sub in &subjects {
            let _ = write!(s, "<th>{}</th>", esc(sub));
        }
        s.push_str("</tr>\n");
        for (slug, m) in &maps {
            let _ = write!(s, "<tr><th>{}</th>", esc(slug));
            for sub in &subjects {
                match m.iter().find(|(x, _)| x == sub).and_then(|(_, p)| mid_slice(p)) {
                    Some(uri) => { let _ = write!(s, "<td><img alt=\"{} {}\" src=\"{uri}\"></td>", esc(slug), esc(sub)); }
                    None => s.push_str("<td>—</td>"),
                }
            }
            s.push_str("</tr>\n");
        }
        s.push_str("</table>\n");
    }
    s.push_str("</body></html>\n");
    s
}

/// `target` relative to the folder `from`, when both are absolute or both relative.
fn pathdiff(target: &Path, from: &Path) -> Option<std::path::PathBuf> {
    let (t, f): (Vec<_>, Vec<_>) = (target.components().collect(), from.components().collect());
    let common = t.iter().zip(&f).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return None;
    }
    let mut out = std::path::PathBuf::new();
    for _ in common..f.len() {
        out.push("..");
    }
    for c in &t[common..] {
        out.push(c.as_os_str());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_relative_links_are_right() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(pathdiff(Path::new("/d/qsmxt-variants/a/methods.md"), Path::new("/d/qsmxt-variants/sweeps/inv")),
                   Some(std::path::PathBuf::from("../../a/methods.md")));
    }
}
