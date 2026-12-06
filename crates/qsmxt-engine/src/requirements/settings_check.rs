//! Combinations of settings a run refuses (or warns of) whatever its data: the region reference
//! names no region, background removal the inversion never uses, an orientation group whose
//! members would have no local field. Worded by the settings' labels, so every front end can show
//! them; `qsmxt` refuses the errors before it looks at any data ([`config_check`]), and a plan
//! carries them with its scan's problems ([`scan_check`]).

use super::*;

/// The problems the settings have on their own, whatever the data: errors (the run refuses) and
/// warnings (it goes ahead).
pub fn config_check(config: &PipelineConfig) -> Check {
    let mut out = Check::default();
    config_problems_into(config, &mut out);
    out
}

pub(super) fn config_problems_into(config: &PipelineConfig, out: &mut Check) {
    reference_region_problem(config, out);
    inversion_input_problem(config, out);
    multi_orientation_problem(config, out);
    own_results_supplied_problem(config, out);
}

/// QSMxT's own results are not "another tool's": a supplied map named from `qsmxt-variants/`
/// (or `qsmxt`) is refused, pointing to `--from`, which takes a results set's items through the
/// step store (decided 5 Dec 2026, QSMxT#697 D11).
fn own_results_supplied_problem(config: &PipelineConfig, out: &mut Check) {
    let words = Words::labels();
    for (path, flag, need, tool) in [
        ("masking.custom_mask_tool", "--use-custom-masks", "mask", &config.masking.custom_mask_tool),
        ("segmentation.custom_dseg_tool", "--use-custom-dseg", "segmentation", &config.segmentation.custom_dseg_tool),
        ("separation.custom_qsm_tool", "--use-custom-qsm", "chi", &config.separation.custom_qsm_tool),
        ("separation.custom_r2_tool", "--use-custom-r2", "", &config.separation.custom_r2_tool),
        ("separation.custom_r2prime_tool", "--use-custom-r2prime", "", &config.separation.custom_r2prime_tool),
    ] {
        let Some(t) = tool.as_deref().map(|t| t.trim().trim_end_matches('/')) else { continue };
        let own = t == "qsmxt" || t == "qsmxt-variants" || t.starts_with("qsmxt-variants/");
        if !own {
            continue;
        }
        let set = t.strip_prefix("qsmxt-variants/").unwrap_or("<set>");
        let instead = if need.is_empty() { "run that output in this pipeline instead".to_string() }
            else { format!("take it from the results set with --from {need}={set} instead") };
        push(out, Severity::Error, path, &words, format!(
            "{flag} {t} names QSMxT's own results; {flag} is for other tools' files: {instead}"));
    }
}

/// One problem, the same words for the command line and for a front end.
fn push(out: &mut Check, severity: Severity, setting: &'static str, words: &Words, message: String) {
    match severity {
        Severity::Error => out.errors.push(message.clone()),
        Severity::Warning => out.warnings.push(message.clone()),
    }
    let mut settings = vec![setting];
    settings.extend(words.named().into_iter().filter(|s| *s != setting));
    out.problems.push(Problem { severity, setting: Some(setting), implied_by: None, settings, reason: message.clone(), message });
}

/// A region reference has to name labels the chosen SynthSeg generation has: a mistyped region
/// is otherwise a run that finishes hours later referenced to something nobody asked for.
fn reference_region_problem(config: &PipelineConfig, out: &mut Check) {
    if config.qsm.reference != QsmReference::Region {
        return;
    }
    let spec = config.qsm.reference_region.as_deref().unwrap_or_default();
    if let Err(e) = crate::regions::resolve(spec, config.segmentation.version) {
        let words = Words::labels();
        let region = words.setting("qsm.reference_region", "");
        push(out, Severity::Error, "qsm.reference_region", &words, format!("{region}: {e}"));
    }
}

/// Background removal the inversion would never use (#276). Background removal, iQFM included,
/// produces a local field, and only a local-field inversion reads one (QSM.rs `InversionInput`).
/// With a total-field or wrapped-phase inversion iQFM has no effect, and used to leave field
/// mapping off while the inversion read a total field that was never written: an error. Another
/// non-default method is a warning, since nothing else depends on it.
fn inversion_input_problem(config: &PipelineConfig, out: &mut Check) {
    if !config.pipeline.do_qsm || !crate::bridge::skips_bgremove(config) {
        return;
    }
    let bg = config.bg_removal.algorithm;
    if bg == crate::BgRemovalConfig::default().algorithm {
        return;
    }
    let takes = if crate::bridge::inversion_input(config, 2).needs_field_mapping() {
        "the total field and removes the background itself"
    } else {
        "the wrapped phase"
    };
    let words = Words::labels();
    let inv = words.choice("inversion.algorithm", &config.inversion.algorithm.to_string(), "");
    let removal = words.choice("bg_removal.algorithm", &bg.to_string(), "");
    if bg == BfAlgorithm::Iqfm {
        push(out, Severity::Error, "bg_removal.algorithm", &words, format!(
            "{removal} produces a local field, and {inv} takes {takes}, so iQFM would have no effect. \
             Choose another inversion or another background field removal"));
    } else {
        push(out, Severity::Warning, "bg_removal.algorithm", &words, format!("{removal} has no effect: {inv} takes {takes}"));
    }
}

/// An orientation group whose members cannot contribute (#270). COSMOS and STI combine each
/// orientation's local field, which only background field removal writes: an inversion that
/// skips that step (TFI, TGV, QSMART, the end-to-end networks), or a run with the QSM
/// reconstruction off, leaves every member without one, and the group would fail after every
/// member had been processed.
fn multi_orientation_problem(config: &PipelineConfig, out: &mut Check) {
    if !config.multi_orientation.enabled() {
        return;
    }
    let words = Words::labels();
    let group = words.setting("multi_orientation.group_by", "");
    if !config.pipeline.do_qsm {
        let qsm = words.setting("pipeline.do_qsm", "");
        push(out, Severity::Error, "multi_orientation.group_by", &words, format!(
            "{group} combines each orientation's local field, which only the QSM reconstruction produces: \
             it needs {qsm} on"));
    } else if crate::bridge::skips_bgremove(config) {
        let inv = words.choice("inversion.algorithm", &config.inversion.algorithm.to_string(), "");
        push(out, Severity::Error, "multi_orientation.group_by", &words, format!(
            "{group} combines each orientation's local field, and {inv} has no background field removal \
             step, so no orientation would have one. Use an inversion that takes a local field (e.g. RTS, \
             TV, TKD, NLTV, iLSQR, MEDI)"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errors(c: &PipelineConfig) -> Vec<String> {
        config_check(c).errors
    }

    /// The default configuration has nothing to refuse or warn of.
    #[test]
    fn the_defaults_pass() {
        let check = config_check(&PipelineConfig::default());
        assert!(check.errors.is_empty() && check.warnings.is_empty() && check.problems.is_empty(), "{check:?}");
    }

    /// Each problem names its settings by their labels, never a flag.
    fn no_flags(check: &Check) {
        for p in &check.problems {
            assert!(!p.message.contains("--"), "{}", p.message);
        }
    }

    #[test]
    fn a_region_reference_naming_no_region_is_refused() {
        let mut c = PipelineConfig::default();
        c.qsm.reference = QsmReference::Region;
        c.qsm.reference_region = Some("no-such-region".into());
        let check = config_check(&c);
        assert_eq!(check.errors.len(), 1, "{check:?}");
        assert_eq!(check.problems[0].setting, Some("qsm.reference_region"));
        no_flags(&check);
        c.qsm.reference_region = Some("ventricles".into());
        assert!(errors(&c).is_empty());
    }

    #[test]
    fn background_removal_the_inversion_never_uses() {
        let mut c = PipelineConfig::default();
        c.inversion.algorithm = QsmAlgorithm::Tgv;
        assert!(config_check(&c).problems.is_empty(), "the default background removal is not mentioned");
        c.bg_removal.algorithm = BfAlgorithm::Iqfm;
        let check = config_check(&c);
        assert_eq!(check.errors.len(), 1, "{check:?}");
        assert!(check.problems[0].settings.contains(&"inversion.algorithm"), "{check:?}");
        no_flags(&check);
        c.bg_removal.algorithm = BfAlgorithm::Pdf;
        let check = config_check(&c);
        assert!(check.errors.is_empty() && check.warnings.len() == 1, "{check:?}");
        assert_eq!(check.problems[0].severity, Severity::Warning);
        // With the QSM reconstruction off nothing reads it.
        c.pipeline.do_qsm = false;
        assert!(config_check(&c).problems.is_empty());
    }

    #[test]
    fn an_orientation_group_needs_a_local_field() {
        let mut c = PipelineConfig::default();
        c.multi_orientation.group_by = "acq".into();
        assert!(errors(&c).is_empty(), "the default inversion takes a local field");
        c.inversion.algorithm = QsmAlgorithm::Tgv;
        let check = config_check(&c);
        assert_eq!(check.errors.len(), 1, "{check:?}");
        assert!(check.errors[0].contains("TGV"), "{check:?}");
        no_flags(&check);
        c.inversion.algorithm = PipelineConfig::default().inversion.algorithm;
        c.pipeline.do_qsm = false;
        let check = config_check(&c);
        assert_eq!(check.errors.len(), 1, "{check:?}");
        assert!(check.problems[0].settings.contains(&"pipeline.do_qsm"), "{check:?}");
        no_flags(&check);
    }

    /// A plan carries them with its scan's problems, for a front end that shows a plan.
    #[test]
    fn a_scans_check_includes_them() {
        let mut c = PipelineConfig::default();
        c.multi_orientation.group_by = "acq".into();
        c.inversion.algorithm = QsmAlgorithm::Tgv;
        let check = scan_check(&crate::plan::tests::facts(), &c);
        assert!(check.problems.iter().any(|p| p.setting == Some("multi_orientation.group_by")), "{check:?}");
    }
}
