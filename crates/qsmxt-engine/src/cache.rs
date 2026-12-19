//! Step cache keys: what decides whether a step's earlier output can be reused.
//!
//! A front end keeps outputs between runs however it likes (`qsmxt` in its step directories and
//! state file); whether one is still valid is decided here, from the configuration, so every front
//! end reuses exactly the same outputs.

use crate::config::PipelineConfig;
use crate::plan::{Pass, Stage};

/// Suffix on the reliable pass's step names: two-pass runs masking, background removal and
/// inversion a second time under these names.
pub const RELIABLE_SUFFIX: &str = "-reliable";

/// Compute a hash of the pipeline config for change detection.
pub fn config_hash(config: &PipelineConfig) -> String {
    // Dismissed recommendations, the pipeline label and the record of required changes change
    // nothing a run computes, nor do the settings the pipeline does not use: a config and its
    // settings file, which leaves them out, hash the same.
    let config = PipelineConfig {
        dismissed_recommendations: Vec::new(), reference_pipeline: None, required_changes: Vec::new(), ..config.used_only()
    };
    let toml = config.to_toml().unwrap_or_default();
    format!("{:x}", md5_simple(&toml))
}

/// Compute a hash of step parameters (algorithm + params JSON) for per-step cache invalidation.
pub fn step_params_hash(algorithm: Option<&str>, params: &serde_json::Value) -> String {
    let s = format!("{}:{}", algorithm.unwrap_or(""), params);
    format!("{:x}", md5_simple(&s))
}

/// Simple hash (not cryptographic, just for change detection).
fn md5_simple(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// The configuration a step reads, serialised whole, so that every field of it is part of the step's
/// cache key — a new config field is keyed without anyone remembering to (#272). The step's own
/// `parameters` (what provenance records) stay as they are; this is added beside them.
///
/// Sections are as narrow as the step actually reads: an upstream step keyed on a section it does
/// not read would be recomputed, and invalidate everything after it, whenever that section
/// changed. Two-pass steps read what their main-pass twin reads. Every step is listed, so a new one
/// is decided here.
pub fn consumed_config(stage: Stage, config: &PipelineConfig) -> serde_json::Value {
    use serde_json::json;
    let crop = json!({
        "crop_to_mask": config.pipeline.crop_to_mask,
        "fft_padding": config.pipeline.fft_padding,
        "crop_margin_mm": config.pipeline.crop_margin_mm,
    });
    // The published two-pass algorithm (`two_pass_mode = original`) is left out, so the keys of
    // its runs from before the mode existed still match; the default, `local`, is keyed.
    let masking = || {
        let mut m = serde_json::to_value(&config.masking).unwrap_or_default();
        if config.masking.two_pass_mode == crate::enums::TwoPassMode::Original {
            if let Some(o) = m.as_object_mut() {
                o.remove("two_pass_mode");
            }
        }
        // The supplied mask's threshold, left out at its default, so the keys of runs from
        // before it existed still match.
        if config.masking.supplied_threshold == crate::enums::SuppliedMaskThreshold::default() {
            if let Some(o) = m.as_object_mut() {
                o.shift_remove("supplied_threshold");
            }
        }
        m
    };
    // The single-echo offset polynomial, left out when off (0), so the keys of runs from before it
    // existed still match.
    let bg_removal = || {
        let mut b = serde_json::to_value(&config.bg_removal).unwrap_or_default();
        if matches!(config.bg_removal.offset_order, None | Some(0)) {
            if let Some(o) = b.as_object_mut() {
                o.remove("offset_order");
            }
        }
        b
    };
    match stage {
        // The unwrapper and PRELUDE's settings it runs on the HIP are in its parameters.
        Stage::CoilCombination => json!({ "coil_combination_sigma": config.field_mapping.coil_combination_sigma }),
        // Its taper ratio is in its parameters.
        Stage::TukeyWindow => json!({ "tukey_window": config.pipeline.tukey_window }),
        Stage::InhomogeneityCorrection | Stage::Magnitude => json!({
            "inhomogeneity_correction": config.masking.inhomogeneity_correction,
            "inhomogeneity_method": config.masking.inhomogeneity_method,
            "homogeneity": config.homogeneity,
            "n4": config.n4,
            "n4_geometry": config.masking.n4_geometry,
        }),
        // The main mask is not the two-pass one, so its settings stay out of the main mask's key.
        Stage::Mask(Pass::Main) => {
            let mut m = masking();
            if let Some(o) = m.as_object_mut() {
                o.remove("two_pass");
                o.remove("two_pass_sections");
                o.remove("two_pass_combine");
                o.remove("two_pass_mode");
            }
            let mut c = json!({ "masking": m, "bet": config.bet });
            // The mask reads the echoes the inhomogeneity correction corrected, or corrects them
            // itself when it falls back from a supplied mask the correction was not planned for:
            // keyed on those settings too. Only when on, so a run without it keeps its key.
            if config.masking.inhomogeneity_correction {
                c["inhomogeneity"] = crate::stages::magnitude::params(config);
            }
            c
        }
        Stage::Mask(Pass::Reliable) => {
            // Unset, the reliable mask's combine mode is the main mask's, already in the key:
            // left out, so the keys of runs from before it existed still match.
            let mut m = masking();
            if config.masking.two_pass_combine.is_none() {
                if let Some(o) = m.as_object_mut() {
                    o.remove("two_pass_combine");
                }
            }
            json!({ "masking": m, "bet": config.bet, "homogeneity": config.homogeneity, "n4": config.n4 })
        }
        Stage::Motion => json!({ "motion_correction": config.motion_correction, "registration": config.registration }),
        Stage::Swi => json!({ "swi": config.swi }),
        Stage::FieldMap => json!({ "field_mapping": field_mapping_read(config) }),
        // The reliable pass of a `local` two-pass run fills background removal's eroded rim
        // around the holes (qsm-core `fill_eroded_rim`).
        Stage::BackgroundRemoval(Pass::Reliable) if config.masking.two_pass_mode == crate::enums::TwoPassMode::Local =>
            json!({ "bg_removal": bg_removal(), "crop": crop, "two_pass_mode": config.masking.two_pass_mode }),
        Stage::BackgroundRemoval(_) => json!({ "bg_removal": bg_removal(), "crop": crop }),
        // A two-pass run inverts each pass without HEIDI and fills the combined map ("twopass"),
        // so HEIDI's settings leave its passes as they are. (Where the plan drops two-pass, the
        // inversion's own parameters carry them: `stages::inversion::params`.)
        Stage::Inversion(_) if config.masking.two_pass => json!({ "inversion": inversion_read(config, false), "crop": crop }),
        Stage::Inversion(_) | Stage::Tgv(_) | Stage::Qsmart(_) => json!({ "inversion": inversion_read(config, true), "crop": crop }),
        // A two-pass run's HEIDI fills the combined map here (left out when off, so the keys of
        // runs from before it existed still match).
        Stage::TwoPassCombination if config.inversion.heidi.enabled => json!({ "masking": masking(), "heidi": config.inversion.heidi }),
        Stage::TwoPassCombination => json!({ "masking": masking() }),
        Stage::Reference | Stage::SinglePassReference => json!({ "qsm": qsm_read(config) }),
        Stage::Segmentation => json!({ "segmentation": config.segmentation }),
        Stage::Smwi => json!({ "smwi": config.smwi }),
        Stage::ChiSeparation => json!({ "separation": config.separation }),
        Stage::OutputSpace => json!({ "output_space": config.pipeline.output_space }),
        // Keyed by their own parameters alone: R2*/T2* (ARLO has no settings), R2/R2′ (its
        // separation settings are in its parameters; keying the whole section would recompute the
        // MESE fit whenever the χ-separation method changed), the statistics, and the conversion
        // and phase scaling (no settings).
        Stage::Relaxometry | Stage::R2 | Stage::Analysis | Stage::Load | Stage::ResampleAxial | Stage::ComplexToMagPhase
        | Stage::ScalePhase => serde_json::Value::Null,
    }
}

/// The `field_mapping` section the field map is keyed on: the coil combination, phase scaling and
/// field-strength source each left out at its default (keeping the other keys' order), so the
/// keys of runs from before they existed still match. The field strength itself is in the field
/// map's parameters.
fn field_mapping_read(config: &PipelineConfig) -> serde_json::Value {
    let mut f = serde_json::to_value(&config.field_mapping).unwrap_or_default();
    let (fm, d) = (&config.field_mapping, crate::config::FieldMappingConfig::default());
    if let Some(o) = f.as_object_mut() {
        for (key, default) in [
            ("coil_combination", fm.coil_combination == d.coil_combination),
            ("phase_scaling", fm.phase_scaling == d.phase_scaling),
            ("field_strength_source", fm.field_strength_source == d.field_strength_source),
        ] {
            if default {
                o.shift_remove(key);
            }
        }
    }
    f
}

/// The `qsm` section the reference is keyed on: a region reference's statistic and erosion left
/// out at their defaults (the mean, none).
fn qsm_read(config: &PipelineConfig) -> serde_json::Value {
    let mut q = serde_json::to_value(&config.qsm).unwrap_or_default();
    if config.qsm.reference_statistic == crate::enums::ReferenceStatistic::default() {
        if let Some(o) = q.as_object_mut() {
            o.shift_remove("reference_statistic");
        }
    }
    if config.qsm.reference_erosion_mm == 0.0 {
        if let Some(o) = q.as_object_mut() {
            o.shift_remove("reference_erosion_mm");
        }
    }
    q
}

/// The part of the `inversion` section an inversion step reads: the algorithm, its own settings
/// (QSMART's, its inner inversion's and iLSQR's, whose tolerance its inner solves take), the
/// deep-learning tiling and, when on and `heidi` is asked for, HEIDI's. Another algorithm's
/// settings are left out, so changing them recomputes nothing.
fn inversion_read(config: &PipelineConfig, heidi: bool) -> serde_json::Value {
    use crate::enums::QsmAlgorithm as A;
    let inv = &config.inversion;
    let mut all = serde_json::to_value(inv).unwrap_or_default();
    // TFI's offset term, left out when off (0), so the keys of TFI runs from before it existed
    // still match.
    if matches!(inv.tfi.offset_order, None | Some(0)) {
        if let Some(o) = all.get_mut("tfi").and_then(|t| t.as_object_mut()) {
            o.remove("offset_order");
        }
    }
    let section = |a: A| match a {
        A::FansiTgv => "fansi".to_string(),
        a => a.to_string().replace('-', "_"),
    };
    let mut keys = vec!["algorithm".to_string(), "tile_size".into(), "tile_halo".into(), section(inv.algorithm)];
    if inv.algorithm == A::Qsmart {
        keys.extend(["ilsqr".to_string(), section(inv.qsmart.inversion)]);
    }
    if heidi && inv.heidi.enabled {
        keys.push("heidi".into());
    }
    let read: serde_json::Map<String, serde_json::Value> = keys.iter()
        .filter_map(|k| all.get(k).map(|v| (k.clone(), v.clone())))
        .collect();
    serde_json::Value::Object(read)
}

/// A key's 16-hex-digit hash: what names a chained key's entry in a shared store
/// ([`chained_key`]); the full key text decides reuse.
pub fn key_hash(key: &str) -> String {
    format!("{:016x}", md5_simple(key))
}

/// A step's key chained to what it reads: its own key ([`step_cache_key`]), then each item it
/// reads (in the plan's order) with the hash ([`key_hash`]) of the chained key of the step that
/// wrote it, or of the load step for what the scan supplies.
///
/// A store shared between configurations (`qsmxt run --variant`'s step store) keys on this: any
/// change upstream gives every step downstream a new key, without the invalidation walk a single
/// state file uses ([`crate::graph::readers`]).
pub fn chained_key(own: &str, inputs: &[(String, String)]) -> String {
    let mut text = own.to_string();
    for (item, producer) in inputs {
        text.push_str(&format!("|{item}={producer}"));
    }
    text
}

/// A step's cache key: its algorithm and recorded parameters, plus the configuration it reads.
///
/// The configuration is read as its settings file holds it ([`PipelineConfig::used_only`]): a
/// setting the pipeline does not use changes no key, so a run and a job reading back the run's
/// `pipeline_config.toml` (which leaves such settings out) share their keys.
pub fn step_cache_key(
    stage: Stage, algorithm: Option<&str>, params: &serde_json::Value, config: &PipelineConfig,
) -> String {
    let consumed = consumed_config(stage, &config.used_only());
    if consumed.is_null() {
        return step_params_hash(algorithm, params);
    }
    step_params_hash(
        algorithm, &serde_json::json!({ "params": params, "config": consumed }))
}

#[cfg(test)]
mod tests {
    /// The step a name is.
    fn st(name: &str) -> crate::plan::Stage {
        crate::plan::Stage::from_name(name).unwrap_or_else(|| panic!("no step {name}"))
    }

    use super::*;

    /// Every leaf of `value`, as a JSON pointer.
    fn leaves(value: &serde_json::Value, path: String, out: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(m) => for (k, v) in m { leaves(v, format!("{path}/{k}"), out) },
            serde_json::Value::Array(a) if !a.is_empty() && !a[0].is_object() => out.push(format!("{path}/0")),
            serde_json::Value::Array(a) => for (i, v) in a.iter().enumerate() { leaves(v, format!("{path}/{i}"), out) },
            _ => out.push(path),
        }
    }

    /// A different value of the same type, or `None` where there is no generic one (strings —
    /// enum names — and absent options).
    fn changed(v: &serde_json::Value) -> Option<serde_json::Value> {
        use serde_json::Value as V;
        Some(match v {
            V::Bool(b) => V::Bool(!b),
            V::Number(n) if n.is_u64() => serde_json::json!(n.as_u64().unwrap() + 1),
            V::Number(n) if n.is_i64() => serde_json::json!(n.as_i64().unwrap() + 1),
            V::Number(n) => serde_json::json!(n.as_f64().unwrap() * 1.5 + 0.125),
            _ => return None,
        })
    }

    /// Change each leaf of a config section, one at a time, and the step that reads the section
    /// must no longer be cached when the pipeline uses that setting, and stay cached when it does
    /// not (another method's, [`PipelineConfig::used_only`]). Generated from the serialised config
    /// like `param_coverage`, so a field added later is covered without anyone listing it.
    #[test]
    fn every_leaf_of_a_consumed_section_is_in_the_cache_key() {
        let mut base = PipelineConfig::default();
        let p = &mut base.pipeline;
        (p.do_chi_separation, p.do_swi, p.do_smwi) = (true, true, true);
        base.masking.two_pass = true;
        let base = base.normalised().0;
        let base_json = serde_json::to_value(&base).unwrap();
        let params = serde_json::json!({});
        let mut used = 0;
        for (section, step) in [("bg_removal", "bgremove"),
                                ("field_mapping", "unwrap"), ("separation", "chi_separation"),
                                ("masking", "mask-reliable"), ("swi", "swi"), ("smwi", "smwi")] {
            let mut paths = Vec::new();
            leaves(&base_json[section], format!("/{section}"), &mut paths);
            let mut tested = 0;
            for p in &paths {
                let Some(new) = changed(base_json.pointer(p).unwrap()) else { continue };
                let mut j = base_json.clone();
                *j.pointer_mut(p).unwrap() = new;
                let Ok(cfg) = serde_json::from_value::<PipelineConfig>(j) else { continue };
                tested += 1;
                let uses = cfg.used_only() != base.used_only();
                used += usize::from(uses);
                let recomputed = step_cache_key(st(step), None, &params, &cfg) != step_cache_key(st(step), None, &params, &base);
                assert_eq!(recomputed, uses, "changing {p} (used: {uses}) for {step}");
            }
            assert!(tested * 2 >= paths.len().min(4), "{section}: only {tested} of {} leaves exercised", paths.len());
        }
        assert!(used >= 40, "only {used} used leaves exercised");
    }

    /// The inversion step reads only the chosen algorithm's settings: every leaf of its
    /// subsection (and the algorithm, the tiling and, when on, HEIDI's) keys the step, and a leaf
    /// of another algorithm's does not. Generated from the serialised config for every algorithm
    /// with settings of its own, so one added later is covered.
    #[test]
    fn the_inversion_is_keyed_on_the_chosen_algorithms_settings_only() {
        use crate::enums::QsmAlgorithm as A;
        let params = serde_json::json!({});
        let base_json = serde_json::to_value(PipelineConfig::default()).unwrap();
        let subsections: Vec<String> = base_json["inversion"].as_object().unwrap().iter()
            .filter(|(_, v)| v.is_object()).map(|(k, _)| k.clone()).collect();
        let mut algorithms = 0;
        for sub in subsections.iter().filter(|s| *s != "heidi") {
            let Ok(algorithm) = serde_json::from_value::<A>(serde_json::json!(sub.replace('_', "-"))) else { continue };
            algorithms += 1;
            let step = match algorithm { A::Tgv => "tgv", A::Qsmart => "qsmart", _ => "invert" };
            // HEIDI's leaves with HEIDI on, once: they are the same for every seed.
            for heidi in [false, true].into_iter().filter(|h| !h || sub == "rts") {
                let mut cfg = PipelineConfig::default();
                cfg.inversion.algorithm = algorithm;
                cfg.inversion.heidi.enabled = heidi;
                let j = serde_json::to_value(&cfg).unwrap();
                let key = |c: &PipelineConfig| step_cache_key(st(step), None, &params, c);
                let mut paths = Vec::new();
                leaves(&j["inversion"], "/inversion".into(), &mut paths);
                // Another algorithm's subsection is checked on its first leaf that can change.
                let mut others_seen: Vec<&str> = Vec::new();
                for p in paths.iter().filter(|p| !heidi || p.starts_with("/inversion/heidi/")) {
                    let owner = p.split('/').nth(2).unwrap_or_default();
                    let own = owner == sub.as_str() || owner == "heidi" || (algorithm == A::Qsmart && owner == "ilsqr")
                        || !subsections.iter().any(|s| s == owner);
                    if !own && others_seen.contains(&owner) {
                        continue;
                    }
                    let Some(new) = changed(j.pointer(p).unwrap()) else { continue };
                    if !own {
                        others_seen.push(owner);
                    }
                    let mut k = j.clone();
                    *k.pointer_mut(p).unwrap() = new;
                    let Ok(edited) = serde_json::from_value::<PipelineConfig>(k) else { continue };
                    let read = owner == sub.as_str() || (owner == "heidi" && (heidi || p.ends_with("/enabled")))
                        || (algorithm == A::Qsmart && owner == "ilsqr")
                        || !subsections.iter().any(|s| s == owner);
                    if read && edited.used_only() != cfg.used_only() {
                        assert_ne!(key(&edited), key(&cfg), "{sub}: changing {p} leaves {step} cached");
                    } else {
                        assert_eq!(key(&edited), key(&cfg), "{sub}: changing {p} recomputes {step}");
                    }
                }
            }
        }
        assert!(algorithms >= 15, "only {algorithms} algorithms exercised");
    }

    /// A chained key changes with its own key and with the key of anything it reads, so any change
    /// upstream gives every step downstream a new key.
    #[test]
    fn a_chained_key_follows_what_it_reads() {
        let k = |own: &str, producer: &str| chained_key(own, &[("phase".into(), key_hash(producer))]);
        assert_eq!(k("a", "p"), k("a", "p"));
        assert_ne!(k("a", "p"), k("b", "p"));
        assert_ne!(k("a", "p"), k("a", "q"), "a new producer key is a new key");
        assert_eq!(chained_key("a", &[]), "a");
        assert_eq!(key_hash("x").len(), 16);
    }

    /// The inhomogeneity correction's method and N4's settings key the steps that correct the
    /// magnitude: the combined magnitude and the reliable mask (the main mask is recomputed
    /// whenever the combined magnitude is).
    #[test]
    fn the_inhomogeneity_method_and_n4_settings_are_keyed() {
        let base = PipelineConfig::default();
        let p = serde_json::json!({});
        let mut n4 = base.clone();
        n4.masking.inhomogeneity_method = crate::enums::InhomogeneityMethod::N4;
        let mut shrink = n4.clone();
        shrink.n4.shrink_factor += 1;
        let mut levels = n4.clone();
        levels.n4.max_iterations.push(10);
        let mut make_nii = n4.clone();
        make_nii.masking.n4_geometry = crate::enums::N4Geometry::MakeNii;
        assert_ne!(step_cache_key(st("mask"), None, &p, &make_nii), step_cache_key(st("mask"), None, &p, &n4));
        for step in ["magnitude", "mask-reliable"] {
            assert_ne!(step_cache_key(st(step), None, &p, &make_nii), step_cache_key(st(step), None, &p, &n4), "{step}");
            assert_ne!(step_cache_key(st(step), None, &p, &n4), step_cache_key(st(step), None, &p, &base), "{step}");
            assert_ne!(step_cache_key(st(step), None, &p, &shrink), step_cache_key(st(step), None, &p, &n4), "{step}");
            assert_ne!(step_cache_key(st(step), None, &p, &levels), step_cache_key(st(step), None, &p, &n4), "{step}");
        }
    }

    /// QSMART's vessel magnitude and units, the echo fit's threshold, the unmasked Laplacian
    /// unwrapping and PRELUDE's settings are keyed where they are read.
    #[test]
    fn qsmarts_input_choices_are_keyed() {
        let p = serde_json::json!({});
        let base = PipelineConfig::default();
        let mut qsmart = base.clone();
        qsmart.inversion.algorithm = crate::enums::QsmAlgorithm::Qsmart;
        // Each setting on a base that uses it: QSMART's echo fit, Laplacian or PRELUDE unwrapping.
        let mut echofit = base.clone();
        echofit.field_mapping.b0_estimation = crate::enums::B0Estimation::QsmartEchofit;
        let mut laplacian = base.clone();
        laplacian.field_mapping.unwrapping_algorithm = crate::enums::UnwrappingAlgorithm::Laplacian;
        let mut prelude = base.clone();
        prelude.field_mapping.unwrapping_algorithm = crate::enums::UnwrappingAlgorithm::Prelude;
        let changed_on = |base: &PipelineConfig, edit: fn(&mut PipelineConfig), step: &str| {
            let mut c = base.clone();
            edit(&mut c);
            step_cache_key(st(step), None, &p, &c) != step_cache_key(st(step), None, &p, base)
        };
        // The QSMART step reads QSMART's settings when it is the inversion.
        let changed = |edit: fn(&mut PipelineConfig), step: &str| changed_on(if step == "qsmart" { &qsmart } else { &base }, edit, step);
        assert!(changed_on(&echofit, |c| c.field_mapping.qsmart_fit_threshold = 30.0, "unwrap")
            || changed_on(&echofit, |c| c.field_mapping.qsmart_fit_percentile = 90.0, "unwrap"));
        assert!(changed_on(&echofit, |c| c.field_mapping.qsmart_fit_threshold_mode = crate::enums::QsmartFitThresholdMode::Percentile, "unwrap"));
        assert!(changed(|c| c.field_mapping.b0_estimation = crate::enums::B0Estimation::QsmartEchofit, "unwrap"));
        assert!(changed_on(&laplacian, |c| c.field_mapping.laplacian_solver = crate::enums::LaplacianSolver::Mirror, "unwrap"));
        assert!(changed_on(&laplacian, |c| c.field_mapping.laplacian_solver = crate::enums::LaplacianSolver::Mgpcg, "unwrap"));
        assert!(changed_on(&laplacian, |c| c.field_mapping.laplacian_unmasked = true, "unwrap"));
        assert!(changed(|c| c.field_mapping.unwrapping_algorithm = crate::enums::UnwrappingAlgorithm::Prelude, "unwrap"));
        assert!(changed(|c| c.field_mapping.unwrapping_algorithm = crate::enums::UnwrappingAlgorithm::MediRegionGrowing, "unwrap"));
        assert!(changed_on(&prelude, |c| c.field_mapping.prelude.num_phase_partitions = 6, "unwrap"));
        assert!(changed_on(&prelude, |c| c.field_mapping.prelude.labelling = crate::enums::PreludeLabelling::Volume, "unwrap"));
        assert!(changed(|c| c.inversion.qsmart.vessel_magnitude = crate::enums::QsmartVesselMagnitude::Combined, "qsmart"));
        assert!(changed(|c| c.inversion.qsmart.vessel_size_units = crate::enums::VesselSizeUnits::Mm, "qsmart"));
        assert!(changed(|c| c.inversion.qsmart.frangi_c_mode = crate::enums::QsmartFrangiCMode::Relative, "qsmart"));
        let mut relative = qsmart.clone();
        relative.inversion.qsmart.frangi_c_mode = crate::enums::QsmartFrangiCMode::Relative;
        assert!(changed_on(&relative, |c| c.inversion.qsmart.frangi_c_factor = 0.3, "qsmart"));
        // A new field map invalidates QSMART, which reads it and its reliability map.
        assert!(crate::graph::downstream_of("unwrap").iter().any(|s| s == "qsmart"));
    }

    /// Cropping changes what background removal and the inversion compute, so it is in their keys
    /// — and not in the field map's, which it does not touch.
    #[test]
    fn cropping_is_in_the_reconstruction_keys() {
        let base = PipelineConfig::default();
        let mut c = base.clone();
        c.pipeline.crop_to_mask = !c.pipeline.crop_to_mask;
        let p = serde_json::json!({});
        for step in ["bgremove", "invert", "tgv", "qsmart", "invert-reliable"] {
            assert_ne!(step_cache_key(st(step), None, &p, &c), step_cache_key(st(step), None, &p, &base), "{step}");
        }
        assert_eq!(step_cache_key(st("unwrap"), None, &p, &c), step_cache_key(st("unwrap"), None, &p, &base));
        // The two-pass settings are the reliable pass's business, not the main mask's.
        let mut t = base.clone();
        t.masking.two_pass = true;
        // Two reliable-mask sections, so how they are combined is used.
        t.masking.two_pass_sections = Some(vec![t.masking.sections[0].clone(); 2]);
        assert_eq!(step_cache_key(st("mask"), None, &p, &t), step_cache_key(st("mask"), None, &p, &base));
        assert_ne!(step_cache_key(st("mask-reliable"), None, &p, &t), step_cache_key(st("mask-reliable"), None, &p, &base));
        // So is the reliable mask's own combine mode; unset, the key is what it was before the
        // setting existed (the masking section without it).
        let mut u = t.clone();
        u.masking.two_pass_combine = Some(crate::masking::MaskCombine::And);
        assert_eq!(step_cache_key(st("mask"), None, &p, &u), step_cache_key(st("mask"), None, &p, &t));
        assert_ne!(step_cache_key(st("mask-reliable"), None, &p, &u), step_cache_key(st("mask-reliable"), None, &p, &t));
        let mut old = serde_json::to_value(&t.masking).unwrap();
        old.as_object_mut().unwrap().remove("two_pass_combine");
        old.as_object_mut().unwrap().shift_remove("supplied_threshold");
        assert_eq!(consumed_config(st("mask-reliable"), &t)["masking"], old);
    }

    /// The two-pass mode keys the reliable side (its mask, its background removal's rim fill and
    /// the merge), not the main pass. `original` leaves it out, so runs from before it existed keep
    /// their keys.
    #[test]
    fn the_two_pass_mode_keys_the_reliable_side_only() {
        let p = serde_json::json!({});
        let mut local = PipelineConfig::default();
        local.masking.two_pass = true;
        let mut original = local.clone();
        original.masking.two_pass_mode = crate::enums::TwoPassMode::Original;
        for step in ["mask-reliable", "bgremove-reliable", "twopass"] {
            assert_ne!(step_cache_key(st(step), None, &p, &local), step_cache_key(st(step), None, &p, &original), "{step}");
        }
        for step in ["mask", "bgremove", "invert", "invert-reliable"] {
            assert_eq!(step_cache_key(st(step), None, &p, &local), step_cache_key(st(step), None, &p, &original), "{step}");
        }
        assert!(consumed_config(st("mask-reliable"), &original)["masking"].get("two_pass_mode").is_none());
        assert!(consumed_config(st("bgremove-reliable"), &original).get("two_pass_mode").is_none());
    }
}
