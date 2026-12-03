//! `qsmxt compare`: a dataset's variants side by side ([`qsmxt_io::compare`]).

use std::path::Path;

use log::{info, warn};
use qsmxt_io::compare::{self, Selection};

use crate::cli::CompareArgs;

pub fn execute(args: CompareArgs) -> qsmxt_io::Result<()> {
    let CompareArgs { dir, variants, sweep } = args;
    let selection = match (sweep, variants.is_empty()) {
        (Some(name), _) => Selection::Sweep(name),
        (None, false) => Selection::Variants(variants),
        (None, true) => Selection::All,
    };
    let c = compare::compare(&std::path::absolute(&dir).unwrap_or(dir), &selection)?;
    println!("Compared {} variant(s): {}", c.variants.len(), c.variants.join(", "));
    for f in &c.files {
        println!("  {}", f.display());
    }
    Ok(())
}

/// After a sweep's run (unless it was a worker's, which leaves the dataset-level steps to
/// `qsmxt aggregate`): its variants compared into its folder. Best-effort: a comparison that
/// cannot be made is a warning, never a failed sweep.
pub(crate) fn after_sweep(base: &Path, name: &str, worker: bool) {
    if worker {
        return;
    }
    match compare::compare(base, &Selection::Sweep(name.to_string())) {
        Ok(c) => info!("Sweep '{name}' compared: {}", c.dir.join("report.html").display()),
        Err(e) => warn!("Sweep '{name}' could not be compared: {e}"),
    }
}
