use super::*;
use crate::enums::{BfAlgorithm, QsmAlgorithm};

fn slugs(e: &Expansion) -> Vec<&str> {
    e.variants.iter().map(|v| v.slug.as_str()).collect()
}

/// The design's example: two background removals crossed with RTS, iLSQR, and TV at three λ
/// (a map axis), less one combination, plus a toolbox pipeline: 2 × 5 − 1 + 1 = 10 variants,
/// each set exactly as its name says and nothing else changed.
#[test]
fn a_sweep_file_expands_to_its_product_less_the_exclusions_plus_the_explicit_variants() {
    let spec = SweepSpec::parse(r#"
        name = "inv"
        mode = "product"
        [axes]
        "bg_removal.algorithm" = ["vsharp", "pdf"]
        [axes."inversion.algorithm"]
        rts = {}
        ilsqr = {}
        tv = { "inversion.tv.lambda" = [1e-3, 2e-3, 5e-3] }
        [[variant]]
        label = "medi-paper"
        pipeline = "medi-toolbox"
        [[exclude]]
        "bg_removal.algorithm" = "pdf"
        "inversion.algorithm" = "ilsqr"
    "#).unwrap();
    let base = PipelineConfig::default();
    let e = expand(&spec, &base, &builtin_only);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    assert_eq!(e.variants.len(), 10, "{:?}", slugs(&e));
    assert_eq!(e.excluded, ["inv.bf-pdf_qsm-ilsqr"]);
    assert!(slugs(&e).contains(&"inv.bf-vsharp_qsm-tv_tv-lambda-0.002"), "{:?}", slugs(&e));
    assert_eq!(e.variants.last().unwrap().slug, "medi-paper");
    let tv = e.variants.iter().find(|v| v.slug == "inv.bf-pdf_qsm-tv_tv-lambda-0.005").unwrap();
    assert_eq!((tv.config.bg_removal.algorithm, tv.config.inversion.algorithm), (BfAlgorithm::Pdf, QsmAlgorithm::Tv));
    assert_eq!(tv.config.inversion.tv.lambda, 5e-3);
    // Nothing but the axis settings differs from the base.
    let changed: Vec<&str> = crate::saved_pipeline::differences(&base, &tv.config).iter().map(|d| d.path).collect();
    assert!(changed.iter().all(|p| ["bg_removal.algorithm", "inversion.algorithm", "inversion.tv.lambda"].contains(p)), "{changed:?}");
    // The toolbox pipeline is chosen as --pipeline chooses it.
    assert_eq!(e.variants.last().unwrap().config, builtin_only(&base, "medi-toolbox").unwrap());
}

/// A setting is named by its path or its `qsmxt run` option, with or without the dashes; values
/// on the command line are taken as the setting takes them.
#[test]
fn axes_name_settings_by_path_or_option_and_values_take_the_settings_type() {
    assert_eq!(resolve_key("qsm-algorithm").unwrap(), "inversion.algorithm");
    assert_eq!(resolve_key("--bf-algorithm").unwrap(), "bg_removal.algorithm");
    assert_eq!(resolve_key("inversion.tv.lambda").unwrap(), "inversion.tv.lambda");
    assert_eq!(resolve_key("pipeline").unwrap(), PIPELINE_AXIS);
    assert!(resolve_key("no-such-option").unwrap_err().contains("no-such-option"));
    let axis = axis_from_flag("tv-lambda=0.001, 0.002").unwrap();
    assert_eq!(axis.key, "inversion.tv.lambda");
    assert_eq!(axis.values.iter().map(|v| v.value.clone()).collect::<Vec<_>>(), [serde_json::json!(0.001), serde_json::json!(0.002)]);
    let algs = axis_from_flag("qsm-algorithm=RTS,tkd").unwrap();
    assert_eq!(algs.values[0].value, serde_json::json!("rts"));
    assert!(axis_from_flag("qsm-algorithm").is_err() && axis_from_flag("qsm-algorithm=").is_err());
}

/// A value the setting does not take is a problem naming the variant and the setting, never a
/// variant with something else in its place.
#[test]
fn a_value_the_setting_refuses_is_a_problem_naming_the_variant() {
    let spec = SweepSpec {
        name: "s".into(), max_variants: MAX_VARIANTS,
        axes: vec![axis_from_flag("qsm-algorithm=rts,nonsense").unwrap()], ..Default::default()
    };
    let e = expand(&spec, &PipelineConfig::default(), &builtin_only);
    assert_eq!(slugs(&e), ["s.qsm-rts"]);
    assert_eq!(e.problems.len(), 1);
    assert!(e.problems[0].contains("s.qsm-nonsense") && e.problems[0].contains("inversion.algorithm"), "{:?}", e.problems);
}

/// Variants that compute the same are one: an RTS parameter swept under TV changes nothing a TV
/// run reads, so only the first is kept, and the dropped ones say which they duplicate.
#[test]
fn variants_that_compute_the_same_are_run_once() {
    let mut spec = SweepSpec { name: "d".into(), max_variants: MAX_VARIANTS, ..Default::default() };
    spec.axes = vec![axis_from_flag("qsm-algorithm=tv").unwrap(), axis_from_flag("rts-delta=0.1,0.2").unwrap()];
    let e = expand(&spec, &PipelineConfig::default(), &builtin_only);
    let (kept, dropped) = dedupe(e.variants, &crate::plan::tests::facts());
    assert_eq!(kept.iter().map(|v| v.slug.as_str()).collect::<Vec<_>>(), ["d.qsm-tv_rts-delta-0.1"]);
    assert_eq!(dropped, [("d.qsm-tv_rts-delta-0.2".to_string(), "d.qsm-tv_rts-delta-0.1".to_string())]);
    // Under RTS the same parameter is read: both are kept.
    spec.axes[0] = axis_from_flag("qsm-algorithm=rts").unwrap();
    let e = expand(&spec, &PipelineConfig::default(), &builtin_only);
    assert_eq!(dedupe(e.variants, &crate::plan::tests::facts()).0.len(), 2);
}

/// What a sweep file refuses: no name, no axes or variants, an unknown key or mode, an unknown
/// setting. The template `qsmxt sweep init` prints is a sweep file that expands.
#[test]
fn sweep_files_are_checked_and_the_template_expands() {
    for (text, says) in [
        ("[axes]\nqsm-algorithm = [\"rts\"]", "name"),
        ("name = \"x\"", "at least one axis"),
        ("name = \"x\"\ncolour = \"red\"", "colour"),
        ("name = \"x\"\nmode = \"random\"\n[axes]\nqsm-algorithm = [\"rts\"]", "random"),
        ("name = \"x\"\n[axes]\nfavourite = [1]", "favourite"),
    ] {
        let e = SweepSpec::parse(text).unwrap_err();
        assert!(e.contains(says), "{text}: {e}");
    }
    let spec = SweepSpec::parse(TEMPLATE).unwrap();
    assert_eq!((spec.name.as_str(), spec.max_variants, spec.skip_invalid), ("inv", 32, false));
    let e = expand(&spec, &PipelineConfig::default(), &builtin_only);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    assert_eq!(slugs(&e), ["inv.bf-vsharp_qsm-rts", "inv.bf-vsharp_qsm-tv_tv-lambda-0.001", "inv.bf-vsharp_qsm-tv_tv-lambda-0.002",
                           "inv.bf-pdf_qsm-rts", "inv.bf-pdf_qsm-tv_tv-lambda-0.001", "inv.bf-pdf_qsm-tv_tv-lambda-0.002"]);
}

/// A pipeline axis is applied first, as --pipeline resets the stages it covers, and named by the
/// pipeline alone; a slug too long for a folder name keeps a hash of the whole.
#[test]
fn a_pipeline_axis_comes_first_and_long_slugs_stay_distinct() {
    let mut spec = SweepSpec { name: "p".into(), max_variants: MAX_VARIANTS, ..Default::default() };
    spec.axes = vec![axis_from_flag("tv-lambda=0.004").unwrap(),
                     Axis { key: PIPELINE_AXIS.into(), values: vec![AxisValue { value: "medi-toolbox".into(), axes: vec![] }] }];
    let e = expand(&spec, &PipelineConfig::default(), &builtin_only);
    assert_eq!(slugs(&e), ["p.medi-toolbox_tv-lambda-0.004"]);
    let mut want = builtin_only(&PipelineConfig::default(), "medi-toolbox").unwrap();
    want.inversion.tv.lambda = 0.004;
    assert_eq!(e.variants[0].config, want);
    let long = |v: &str| combination_slug(&"x".repeat(40), &[("inversion.tv.lambda".into(), serde_json::json!(v))]).unwrap();
    let (a, b) = (long("0.00100000000000000001"), long("0.00100000000000000002"));
    assert!(a.len() <= 64 && b.len() <= 64 && a != b, "{a} {b}");
}

/// The sweep's methods text: the base's text, then each varied setting with its values, the
/// number of reconstructions, and what was left out or run once.
#[test]
fn the_sweep_methods_say_what_was_varied() {
    let spec = SweepSpec::parse(TEMPLATE).unwrap();
    let base = PipelineConfig::default();
    let e = expand(&spec, &base, &builtin_only);
    let text = crate::methods::sweep::sweep_methods(&base, &e.variants, &["inv.x".into()], &[],
        &[("inv.y".into(), "inv.z".into())], "qsmxt");
    assert!(text.starts_with(&crate::methods::generate_methods(&base)), "{text}");
    assert!(text.contains("This gave 6 reconstructions of each run."), "{text}");
    assert!(text.contains("RTS or TV") && text.contains("V-SHARP or PDF"), "{text}");
    assert!(text.contains("Not run: `inv.x`.") && text.contains("`inv.y` (as `inv.z`)"), "{text}");
}

/// A sweep written as a file reads back as the same sweep: list and map axes, explicit variants,
/// exclusions and the limits.
#[test]
fn a_sweep_written_as_a_file_reads_back_the_same() {
    let mut spec = SweepSpec::parse(TEMPLATE).unwrap();
    spec.variants.push(ExplicitVariant { label: Some("medi-paper".into()), pipeline: Some("medi-toolbox".into()),
        settings: [("inversion.tv.lambda".to_string(), serde_json::json!(0.004))].into() });
    spec.exclude.push([("bg_removal.algorithm".to_string(), serde_json::json!("pdf"))].into());
    spec.skip_invalid = true;
    spec.max_variants = 40;
    spec.base = Some("My pipeline".into());
    let text = spec.to_toml();
    assert_eq!(SweepSpec::parse(&text).unwrap(), spec, "{text}");
}

/// Every built-in pipeline, named in a sweep by its id or its display name, expands to that
/// pipeline (or, for one this build cannot run, says why), never to an unknown name.
#[test]
fn every_built_in_pipeline_expands_by_its_id_or_its_display_name() {
    for p in crate::pipelines::pipelines() {
        for name in [p.id, p.name] {
            let spec = SweepSpec {
                name: "s".into(), max_variants: MAX_VARIANTS,
                variants: vec![ExplicitVariant { pipeline: Some(name.into()), ..Default::default() }],
                ..Default::default()
            };
            let e = expand(&spec, &PipelineConfig::default(), &builtin_only);
            match crate::pipelines::unavailable(&PipelineConfig::default(), p.id) {
                Some(why) => assert!(e.problems.iter().any(|x| x.contains(why)), "{name}: {:?}", e.problems),
                None => {
                    assert!(e.problems.is_empty(), "{name}: {:?}", e.problems);
                    let want = (p.id != crate::pipelines::QSMXT_DEFAULTS).then(|| p.id.to_string());
                    assert_eq!(e.variants[0].config.reference_pipeline, want, "{name}");
                }
            }
        }
    }
}

/// Settings a step reads through its parameters or the load step, and not through the part of
/// the configuration a step key names, still tell variants apart.
#[test]
fn variants_that_differ_in_a_setting_a_step_reads_are_all_kept() {
    for axes in [
        ["qsm-algorithm=qsmnet", "dl-isotropic=finest,off"],
        ["qsm-algorithm=xqsm", "dl-b0-aligned=rotate,off"],
        ["qsm-algorithm=rts", "ignore-slice-gap=true,false"],
    ] {
        let mut spec = SweepSpec { name: "d".into(), max_variants: MAX_VARIANTS, ..Default::default() };
        spec.axes = axes.iter().map(|a| axis_from_flag(a).unwrap()).collect();
        let e = expand(&spec, &PipelineConfig::default(), &builtin_only);
        assert!(e.problems.is_empty(), "{:?}", e.problems);
        let (kept, dropped) = dedupe(e.variants, &crate::plan::tests::facts());
        assert_eq!(kept.len(), 2, "{axes:?}: {dropped:?}");
    }
    // What no step reads does not tell variants apart: the pipeline's label, a dismissed
    // recommendation.
    let facts = crate::plan::tests::facts();
    let labelled = PipelineConfig {
        reference_pipeline: Some("qsmxt-defaults".into()),
        dismissed_recommendations: vec![crate::config::Dismissal { rule: "rts.bg-vsharp".into(), chosen: "pdf".into() }],
        ..Default::default()
    };
    assert_eq!(fingerprint(&labelled, &facts), fingerprint(&PipelineConfig::default(), &facts));
}
