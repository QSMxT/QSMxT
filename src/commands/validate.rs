use std::path::Path;

use qsmxt_io::bids::discovery::{self, DiscoveryFilter, QsmRun};
use crate::cli::ValidateArgs;

mod segmentation;

/// Tool (derivatives subdirectory) names that provide a matching file for this run.
fn deriv_tools_with(bids_dir: &Path, run: &QsmRun, suffix_glob: &str, skip_desc: bool) -> Vec<String> {
    let deriv = bids_dir.join("derivatives");
    let mut tools = Vec::new();
    let entries = match fs_err::read_dir(&deriv) {
        Ok(e) => e,
        Err(_) => return tools,
    };
    let sub = format!("sub-{}", run.key.subject);
    let ses = run.key.session.as_ref().map(|s| format!("ses-{}", s));
    for e in entries.flatten() {
        let td = e.path();
        if !td.is_dir() {
            continue;
        }
        let anat = match &ses {
            Some(s) => td.join(&sub).join(s).join("anat"),
            None => td.join(&sub).join("anat"),
        };
        let pattern = format!("{}/{}", anat.display(), suffix_glob);
        if let Ok(paths) = glob::glob(&pattern) {
            let hit = paths
                .filter_map(|r| r.ok())
                .any(|p| !skip_desc || !p.to_string_lossy().contains("desc-"));
            if hit {
                if let Some(name) = td.file_name().and_then(|n| n.to_str()) {
                    tools.push(name.to_string());
                }
            }
        }
    }
    tools.sort();
    tools.dedup();
    tools
}

fn yes_no(ok: bool, reason_if_no: &str) -> String {
    if ok {
        "yes".to_string()
    } else {
        format!("no  — {}", reason_if_no)
    }
}

fn fmt_list(tools: &[String]) -> String {
    if tools.is_empty() {
        "none".to_string()
    } else {
        tools.join(", ")
    }
}

pub fn execute(args: ValidateArgs) -> qsmxt_io::Result<()> {
    let filter = DiscoveryFilter {
        include: args.filter.include,
        exclude: args.filter.exclude,
        ..Default::default()
    };

    let runs = discovery::discover_runs(&args.bids_dir, &filter)?;

    if runs.is_empty() {
        println!("Expected BIDS structure:");
        println!("  sub-*/[ses-*/]anat/*_part-phase_*.nii[.gz]");
        println!("  with matching JSON sidecars containing EchoTime and MagneticFieldStrength");
        println!();
        println!("Optional, for source separation (chi-separation) and relaxometry:");
        println!("  sub-*/[ses-*/]anat/*_part-mag_*.nii[.gz]   (magnitude — R2*/T2*, SWI, GRE-only separation)");
        println!("  sub-*/[ses-*/]anat/*_echo-*_MESE.nii[.gz]  (multi-echo spin-echo — R2, hence R2' for separation)");
        println!("  derivatives/<tool>/.../anat/*_Chimap|_R2map|_R2primemap|_mask.nii  (bring-your-own inputs)");
        println!();
        return Err(discovery::no_runs(&args.bids_dir, &filter));
    }

    let mut subjects: Vec<&str> = runs.iter().map(|r| r.key.subject.as_str()).collect();
    subjects.sort();
    subjects.dedup();

    println!("BIDS directory: {}", args.bids_dir.display());
    println!("Subjects: {}", subjects.len());
    println!("Total runs: {}", runs.len());
    println!();

    for run in &runs {
        print_run(&args.bids_dir, run);
    }

    Ok(())
}

/// One run's report: its acquisition, what it can make, and the inputs found for it.
fn print_run(bids_dir: &Path, run: &QsmRun) {
    let n_echoes = run.echoes.len();
    let has_mag = run.has_magnitude;
    let mese = run.mese.as_ref();
    // One read of the first echo per run, shared by the grid line and the B0 block below.
    // The volume itself is dropped immediately; only the geometry is kept.
    //
    // Voxel sizes are `pixdim`, via `NiftiData::voxel_size` — deliberately, because that is
    // the field the pipeline carries into `RunMetadata` and builds the dipole kernel from on
    // the acquired grid. Deriving them from the affine instead would read better but would
    // report a number the reconstruction does not use when a header has the two disagreeing.
    // (A run that gets resampled to axial reconstructs on `axial_grid_for`'s spacings, which
    // *are* affine-derived; this line describes the data as acquired.)
    let gre_geometry = qsm_core::io::read_nifti_file(&run.echoes[0].phase_nifti)
        .map(|n| (n.voxel_size, n.affine))
        .ok();

    println!("  {}", run.key);
    println!("    Echoes: {}", n_echoes);
    println!("    Echo times: {:?} s", run.echo_times);
    println!("    {}", volume_line(run.dims, gre_geometry.map(|(vs, _)| vs)));
    println!("    Field strength: {:.1} T", run.magnetic_field_strength);
    match run.b0_dir {
        Some((x, y, z)) => println!("    B0 direction: ({x:.2}, {y:.2}, {z:.2}) (from sidecar)"),
        None => {
            let affine = gre_geometry.map(|(_, a)| a)
                .unwrap_or([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
            let (x, y, z) = qsm_core::geometry::b0_direction_from_affine(&affine);
            let obliquity = qsm_core::geometry::obliquity_from_affine(&affine);
            let tilt = qsm_core::geometry::b0_angle_from_affine(&affine);
            println!("    B0 direction: ({x:.2}, {y:.2}, {z:.2}) (from the affine)");
            println!("    Obliquity:    {obliquity:.1}° (B0 {tilt:.1}° off the slice normal)");
        }
    }
    println!("    Magnitude: {}", if has_mag { "present" } else { "MISSING (some algorithms may not work)" });
    match mese {
        Some(m) => println!("    MESE (spin-echo): present ({} echoes, {:?} s)", m.echo_times.len(), m.echo_times),
        None => println!("    MESE (spin-echo): not found"),
    }

    // Bring-your-own inputs discoverable under derivatives/.
    let custom_masks = deriv_tools_with(bids_dir, run, "*_mask.nii*", false);
    let custom_qsm = deriv_tools_with(bids_dir, run, "*_Chimap.nii*", true);
    let custom_r2 = deriv_tools_with(bids_dir, run, "*_R2map.nii*", false);
    let custom_r2prime = deriv_tools_with(bids_dir, run, "*_R2primemap.nii*", false);

    // Capability derivations: the same rules `qsmxt run` refuses requested outputs by.
    let config = qsmxt_engine::PipelineConfig::default();
    let facts = qsmxt_io::pipeline::requirements::scan_facts(run, &config);
    let arlo = qsmxt_engine::requirements::arlo_problem(&facts);
    let r2star_ok = arlo.is_none();

    println!("    Capabilities:");
    println!("      QSM reconstruction:  yes");
    println!("      R2*/T2* mapping:     {}", yes_no(r2star_ok, arlo.as_deref().unwrap_or("")));
    if let (Some(_), Some(why)) = (mese, qsmxt_engine::requirements::mese_problem(&facts)) {
        println!("      R2 from the MESE:    no  — {why}");
    }
    println!("      SWI:                 {}", yes_no(has_mag, "needs magnitude"));
    let supplied_dseg = deriv_tools_with(bids_dir, run, "*_dseg.nii*", false);
    let seg = segmentation::segmentation(&facts, &config, &supplied_dseg, cfg!(feature = "dl"));
    match (&seg.how, &seg.reason) {
        (Some(how), _) => println!("      Segmentation:        yes ({how})"),
        (None, why) => println!("      Segmentation:        no  — {}", why.as_deref().unwrap_or("")),
    }
    println!("      Susceptibility source separation:");
    println!("        r2star-qsm (GRE):  {}", yes_no(r2star_ok, &format!("R2* {}", arlo.as_deref().unwrap_or(""))));
    println!("        decompose  (GRE):  {}", yes_no(has_mag, "needs multi-echo magnitude"));
    let r2prime_reason = if r2star_ok {
        "no usable MESE acquisition and no custom R2'/R2 map"
    } else {
        "needs R2' (≥3-echo magnitude for R2*, plus MESE or a custom R2'/R2 map)"
    };
    let r2prime_how = if !custom_r2prime.is_empty() {
        format!("yes (custom R2' map: {})", fmt_list(&custom_r2prime))
    } else if mese.is_some() && r2star_ok
        && qsmxt_engine::requirements::mese_problem(&facts).is_none() {
        "yes (R2' computed from MESE)".to_string()
    } else if r2star_ok && !custom_r2.is_empty() {
        format!("yes (R2* + custom R2 map: {})", fmt_list(&custom_r2))
    } else {
        format!("no  — {}", r2prime_reason)
    };
    println!("        R2'-based (chi-sep-ilsqr/medi, wavesep, hc-chisep):");
    println!("          {}", r2prime_how);

    println!("    Bring-your-own inputs (derivatives/):");
    println!("      masks:   {}", fmt_list(&custom_masks));
    println!("      QSM:     {}", fmt_list(&custom_qsm));
    println!("      R2 map:  {}", fmt_list(&custom_r2));
    println!("      R2' map: {}", fmt_list(&custom_r2prime));
    println!("      segmentation: {}", fmt_list(&supplied_dseg));
    println!();
}

/// The grid line for one run: dimensions always, voxel sizes when the first echo could be read.
///
/// Dimensions come from the header at discovery, so they stand even when the volume cannot be
/// read back here — the two are worth reporting independently rather than losing both.
fn volume_line(dims: (usize, usize, usize), voxel_size: Option<(f64, f64, f64)>) -> String {
    let (nx, ny, nz) = dims;
    match voxel_size {
        Some((vx, vy, vz)) => format!("Volume: {nx}x{ny}x{nz}, {vx:.2}x{vy:.2}x{vz:.2}mm"),
        None => format!("Volume: {nx}x{ny}x{nz} (voxel size unavailable: cannot read the first echo)"),
    }
}

#[cfg(test)]
mod tests {
    use super::volume_line;

    /// The same shape the runner logs its `Volume:` line in, so the two can be read against each
    /// other. Anisotropic on purpose: a thick-slice stack is where a wrong spacing would matter.
    #[test]
    fn the_volume_line_reports_dims_and_spacings() {
        assert_eq!(
            volume_line((184, 256, 128), Some((0.8, 0.8, 3.0))),
            "Volume: 184x256x128, 0.80x0.80x3.00mm",
        );
    }

    /// An unreadable first echo loses the spacings but not the dimensions, which came from the
    /// header at discovery.
    #[test]
    fn the_volume_line_keeps_the_dims_when_the_voxel_size_is_unknown() {
        let line = volume_line((64, 64, 20), None);
        assert!(line.starts_with("Volume: 64x64x20 "), "dims should survive: {line}");
        assert!(line.contains("voxel size unavailable"), "and say what is missing: {line}");
    }
}
