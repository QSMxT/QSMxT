use super::*;

/// A variant folder with a record, the dataset-level tables and one subject's χ map.
fn variant(base: &Path, slug: &str, sweep: Option<&str>, lambda: Option<f64>, mean: f64) {
    let dir = variants::container(base).join(slug);
    fs_err::create_dir_all(dir.join("sub-01/anat")).unwrap();
    let mut axis_values = std::collections::BTreeMap::new();
    axis_values.insert("inversion.algorithm".to_string(), serde_json::json!(slug.rsplit('-').next().unwrap()));
    if let Some(l) = lambda {
        axis_values.insert("inversion.tv.lambda".to_string(), serde_json::json!(l));
    }
    let record = Record { slug: slug.into(), name: slug.into(), config_hash: "h".into(), sweep: sweep.map(str::to_string),
        axis_values, status: "done".into(), runs_ok: 1, ..Default::default() };
    fs_err::write(dir.join(variants::RECORD), serde_json::to_string(&record).unwrap()).unwrap();
    let stats = format!("subject\tsession\tacquisition\treconstruction\tinversion\trun\t{}\
        01\t\t\t\t\t\tChimap\tppm\t10\tThalamus\t100\t100\t100\t{mean}\t0.01\t{mean}\t0\t0.1\t0\t0.1\tmean\t0\n",
        crate::pipeline::stats::HEADER);
    fs_err::write(dir.join("desc-segmentation_stats.tsv"), stats).unwrap();
    fs_err::write(dir.join("methods.md"), "methods").unwrap();
    qsm_core::io::save_nifti_to_file(&dir.join("sub-01/anat/sub-01_Chimap.nii"), &vec![0.05; 4 * 4 * 3], (4, 4, 3), (1.0, 1.0, 1.0),
        &[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]).unwrap();
}

/// The tables stack each variant's own, under a `variant` column and one column per axis; the
/// summary has a row per variant; the report shows the variants, a dot plot and a slice each.
#[test]
fn compare_stacks_each_variants_tables_and_reports_them() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    variant(base, "inv.qsm-rts", Some("inv"), None, 0.02);
    variant(base, "inv.qsm-tv", Some("inv"), Some(0.002), 0.03);
    variant(base, "other", None, None, 0.04);
    let c = compare(base, &Selection::Sweep("inv".into())).unwrap();
    assert_eq!(c.dir, variants::sweep_dir(base, "inv"));
    assert_eq!(c.variants, ["inv.qsm-rts", "inv.qsm-tv"]);
    let stats = fs_err::read_to_string(c.dir.join("desc-variants_stats.tsv")).unwrap();
    let mut lines = stats.lines();
    assert!(lines.next().unwrap().starts_with("variant\taxis-inversion.algorithm\taxis-inversion.tv.lambda\tsubject\t"));
    let rows: Vec<&str> = lines.collect();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].starts_with("inv.qsm-rts\trts\t\t01\t") && rows[1].starts_with("inv.qsm-tv\ttv\t0.002\t01\t"), "{rows:?}");
    let summary = fs_err::read_to_string(c.dir.join("desc-variants_summary.tsv")).unwrap();
    assert_eq!(summary.lines().count(), 3, "{summary}");
    assert!(!c.dir.join("desc-variants_reference.tsv").exists(), "no variant has a reference summary");
    let report = fs_err::read_to_string(c.dir.join("report.html")).unwrap();
    assert!(report.contains("<figcaption>Thalamus</figcaption>") && report.matches("<circle").count() == 2, "dot plot");
    assert!(report.matches("data:image/png;base64,").count() == 2, "a slice per variant");
    assert!(report.contains("href=\"../../inv.qsm-rts/methods.md\""));
    assert!(!report.contains("other"));
    // Every variant, into compare/; one by name; an unknown one or none is refused.
    let all = compare(base, &Selection::All).unwrap();
    assert_eq!((all.dir.file_name().unwrap().to_str(), all.variants.len()), (Some("compare"), 3));
    assert_eq!(select(base, &Selection::Variants(vec!["Other".into()])).unwrap()[0].slug, "other");
    assert!(select(base, &Selection::Variants(vec!["nope".into()])).is_err());
    assert!(select(base, &Selection::Sweep("none".into())).is_err());
}
