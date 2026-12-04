//! `qsmxt nifti-convert`: loose NIfTI images → a BIDS dataset, through a mapping that can be
//! printed (`--dry-run [--json]`), edited and given back (`--mapping`).

use std::path::Path;

use crate::cli::NiftiConvertArgs;
use qsmxt_io::error::QsmxtError;
use qsmxt_io::nifti::mapping::{check, read_mapping, write_bids, Confidence, Issue, Mapping, Role, Source};
use qsmxt_io::nifti::propose::propose;

/// Issues that a value fills, as opposed to contradictions to resolve.
const MISSING: [&str; 3] = ["echo", "echo_time", "field_strength"];

pub fn execute(args: NiftiConvertArgs) -> qsmxt_io::Result<()> {
    if args.tui {
        // One path: the input, written next to it; more: the inputs, then the BIDS directory.
        let (inputs, output) = match args.paths.as_slice() {
            [one] => (vec![one.clone()], None),
            [inputs @ .., out] => (inputs.to_vec(), Some(out.clone())),
            [] => unreachable!("clap requires one path"),
        };
        return super::tui::convert_task(qsmxt_tui::TaskSpec::ConvertNifti { inputs, output });
    }
    let (bids_dir, inputs) = args.paths.split_last().expect("clap requires one path");
    let (mut mapping, ambiguous) = match (&args.mapping, inputs.is_empty()) {
        (Some(_), false) => return Err(QsmxtError::Config("Give either the input images or --mapping, not both.".into())),
        (None, true) => return Err(QsmxtError::Config("Give the NIfTI images (or folders of them) to convert, then the BIDS directory to write.".into())),
        (Some(path), true) => (read_mapping(path)?, Vec::new()),
        (None, false) => {
            let p = propose(inputs)?;
            (p.mapping, p.ambiguous)
        }
    };
    apply_flags(&mut mapping, &args)?;
    mapping.refresh();
    let issues = check(&mapping);
    if args.json {
        println!("{}", serde_json::to_string_pretty(&dry_run_json(&mapping, bids_dir, &issues, &ambiguous)).unwrap_or_default());
        return Ok(());
    }
    for line in report_lines(&mapping, &issues, &ambiguous) {
        println!("{line}");
    }
    if args.dry_run {
        println!("\n(dry run: nothing written)");
        return Ok(());
    }
    let written = write_bids(&mapping, bids_dir)?;
    println!("\nWrote {} images and their sidecars. BIDS written to {}", written.len(), bids_dir.display());
    Ok(())
}

/// `nifti-convert --dry-run --json`'s plan, in-process: proposed from `inputs`, or `mapping`
/// checked; `bids_dir` the dataset it would write.
pub(crate) fn plan_json(inputs: &[std::path::PathBuf], bids_dir: &Path, mapping: Option<Mapping>) -> qsmxt_io::Result<serde_json::Value> {
    let (mut mapping, ambiguous) = match mapping {
        Some(m) => (m, Vec::new()),
        None => {
            let p = propose(inputs)?;
            (p.mapping, p.ambiguous)
        }
    };
    mapping.refresh();
    let issues = check(&mapping);
    Ok(dry_run_json(&mapping, bids_dir, &issues, &ambiguous))
}

/// `--echo-times`, `--field-strength` and `--b0-direction` over what the files or the mapping say.
fn apply_flags(m: &mut Mapping, args: &NiftiConvertArgs) -> qsmxt_io::Result<()> {
    let user = || Source::new("user", Confidence::High);
    if !args.echo_times.is_empty() {
        for f in m.files.iter_mut().filter(|f| f.role != Role::Other) {
            if let Some(te) = f.echo.and_then(|e| args.echo_times.get(e as usize - 1)) {
                f.echo_time_ms = Some(te * 1000.0);
                f.sources.insert("echo_time_ms".into(), user());
            }
        }
    }
    if let Some(b) = args.field_strength {
        m.field_strength_t = Some(b);
        m.sources.insert("field_strength_t".into(), user());
        for f in &mut m.files {
            f.field_strength_t = None;
        }
    }
    if let Some(b0) = &args.b0_direction {
        m.b0_dir = Some(b0.clone().try_into().map_err(|_| QsmxtError::Config("--b0-direction takes three numbers.".into()))?);
        m.sources.insert("b0_dir".into(), user());
        for f in &mut m.files {
            f.b0_dir = None;
        }
    }
    Ok(())
}

fn dry_run_json(m: &Mapping, bids_dir: &Path, issues: &[Issue], ambiguous: &[Issue]) -> serde_json::Value {
    let mut json = serde_json::to_value(m).unwrap_or_default();
    let (missing, problems): (Vec<&Issue>, Vec<&Issue>) = issues.iter().partition(|i| MISSING.contains(&i.what.as_str()));
    let obj = json.as_object_mut().expect("a mapping is an object");
    obj.insert("bids_dir".into(), serde_json::json!(bids_dir));
    obj.insert("ready".into(), serde_json::json!(issues.is_empty()));
    obj.insert("missing".into(), serde_json::json!(missing));
    obj.insert("problems".into(), serde_json::json!(problems));
    obj.insert("ambiguous".into(), serde_json::json!(ambiguous));
    json
}

fn from(sources: &std::collections::BTreeMap<String, Source>, key: &str) -> String {
    sources.get(key).map(|s| format!(" ({})", s.from)).unwrap_or_default()
}

/// One line per image, then the shared values and what is missing, contradictory or uncertain.
pub fn report_lines(m: &Mapping, issues: &[Issue], ambiguous: &[Issue]) -> Vec<String> {
    let mut out = vec![format!("{} NIfTI image{}:", m.files.len(), if m.files.len() == 1 { "" } else { "s" })];
    for f in &m.files {
        let mut name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(v) = f.volume {
            name.push_str(&format!(" [{}]", v + 1));
        }
        if f.role == Role::Other {
            out.push(format!("  {name:<36} left out{}", from(&f.sources, "role")));
            continue;
        }
        let role = format!("{}{}", f.part.as_deref().unwrap_or(""), from(&f.sources, "role"));
        let te = f.echo_time_ms.map(|t| format!("TE {} ms{}", qsmxt_io::nifti::mapping::fmt_ms(t), from(&f.sources, "echo_time_ms"))).unwrap_or_else(|| "TE ?".into());
        let echo = f.echo.map(|e| e.to_string()).unwrap_or_else(|| "?".into());
        out.push(format!("  {name:<36} {role:<18} echo {echo:<3} {te:<24} -> {}", f.target.as_deref().unwrap_or("?")));
    }
    out.push(String::new());
    out.push(match m.field_strength_t {
        Some(b) => format!("Field strength: {b} T{}", from(&m.sources, "field_strength_t")),
        None if m.files.iter().any(|f| f.field_strength_t.is_some()) => "Field strength: from each file's sidecar".into(),
        None => "Field strength: not known".into(),
    });
    out.push(match m.b0_dir {
        Some([x, y, z]) => format!("B0 direction: {x}, {y}, {z}{}", from(&m.sources, "b0_dir")),
        None => "B0 direction: from each image's orientation".into(),
    });
    for (title, list) in [("Missing or to fix", issues), ("Check", ambiguous)] {
        if !list.is_empty() {
            out.push(format!("\n{title}:"));
            out.extend(list.iter().map(|i| format!("  - {}", i.message)));
        }
    }
    if !issues.is_empty() {
        out.push("\nGive what is missing with --echo-times and --field-strength, or edit the mapping (--dry-run --json) and pass it with --mapping.".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use qsmxt_io::testutils::{write_magnitude, write_phase};
    use std::path::PathBuf;

    fn args(paths: &[PathBuf]) -> NiftiConvertArgs {
        NiftiConvertArgs { paths: paths.to_vec(), tui: false, dry_run: false, json: false, mapping: None, echo_times: vec![], field_strength: None, b0_direction: None }
    }

    fn loose(dir: &Path) -> PathBuf {
        let input = dir.join("loose");
        std::fs::create_dir_all(&input).unwrap();
        for e in 1..=2 {
            write_magnitude(&input.join(format!("mag_e{e}.nii.gz")));
            write_phase(&input.join(format!("phase_e{e}.nii.gz")));
        }
        input
    }

    #[test]
    fn the_command_line_parses_inputs_then_the_bids_directory() {
        let cli = crate::cli::Cli::parse_from(["qsmxt", "nifti-convert", "a", "b.nii", "out", "--echo-times", "0.004,0.008", "--b0-direction", "0", "0", "1"]);
        let crate::cli::Command::NiftiConvert(a) = cli.command else { panic!("not nifti-convert") };
        assert_eq!(a.paths, [PathBuf::from("a"), "b.nii".into(), "out".into()]);
        assert_eq!(a.echo_times, [0.004, 0.008]);
        assert_eq!(a.b0_direction, Some(vec![0.0, 0.0, 1.0]));
    }

    #[test]
    fn without_echo_times_nothing_is_written_and_with_them_the_dataset_is() {
        let dir = tempfile::tempdir().unwrap();
        let input = loose(dir.path());
        let out = dir.path().join("bids");
        assert!(execute(args(&[input.clone(), out.clone()])).is_err());
        assert!(!out.exists());
        let mut a = args(&[input, out.clone()]);
        a.echo_times = vec![0.004, 0.008];
        a.field_strength = Some(3.0);
        execute(a).unwrap();
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(out.join("sub-01/anat/sub-01_acq-nifti_echo-2_part-phase_MEGRE.json")).unwrap()).unwrap();
        assert_eq!(json["EchoTime"], 0.008);
        assert!(out.join("dataset_description.json").exists());
    }

    #[test]
    fn the_dry_run_json_lists_what_is_missing_and_reads_back_as_a_mapping() {
        let dir = tempfile::tempdir().unwrap();
        let input = loose(dir.path());
        let out = dir.path().join("bids");
        let p = propose(std::slice::from_ref(&input)).unwrap();
        let mut m = p.mapping;
        m.refresh();
        let json = dry_run_json(&m, &out, &check(&m), &p.ambiguous);
        assert_eq!(json["ready"], false);
        let missing: Vec<&str> = json["missing"].as_array().unwrap().iter().map(|i| i["what"].as_str().unwrap()).collect();
        assert_eq!(missing, ["echo_time", "field_strength"]);
        assert_eq!(json["files"][0]["part"], "mag");
        // A front end fills in the echo times and field strength and hands the mapping back.
        let mut edited = json.clone();
        edited["field_strength_t"] = 7.0.into();
        for f in edited["files"].as_array_mut().unwrap() {
            let echo = f["echo"].as_f64().unwrap();
            f["echo_time_ms"] = (echo * 5.0).into();
        }
        let path = dir.path().join("mapping.json");
        std::fs::write(&path, edited.to_string()).unwrap();
        let mut a = args(std::slice::from_ref(&out));
        a.mapping = Some(path);
        execute(a).unwrap();
        let sidecar: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(out.join("sub-01/anat/sub-01_acq-nifti_echo-2_part-mag_MEGRE.json")).unwrap()).unwrap();
        assert_eq!((sidecar["EchoTime"].as_f64(), sidecar["MagneticFieldStrength"].as_f64()), (Some(0.01), Some(7.0)));
    }

    #[test]
    fn inputs_and_a_mapping_together_are_refused() {
        let mut a = args(&["x".into(), "out".into()]);
        a.mapping = Some("m.json".into());
        assert!(execute(a).unwrap_err().to_string().contains("not both"));
    }
}
