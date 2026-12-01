//! Every form the TUI reaches from a fresh one, changing one choice at a time: what the golden
//! form files (`form_snapshots`), the config round trips (`form_from_config`), the checks
//! against the engine's settings view (`schema_parity`) and the binary's printed-command check go
//! through.
//!
//! The search changes every option of every select and every checkbox, with and without an
//! orientation grouping and an echo limit, for as long as a change shows a row not seen before.
//!
//! The search builds tens of thousands of forms to find a few hundred, so the forms it finds are
//! a golden file, `tests/snapshots/explored_forms.txt`, that the tests read ([`explored`]). One
//! test searches again and checks the file is what the search finds now: a change that adds,
//! drops or reorders a form fails it until the file is regenerated with
//! `QSMXT_UPDATE_SNAPSHOTS=1 cargo test -p qsmxt-tui explored_forms -- --ignored`.

#[cfg(test)]
use std::collections::BTreeSet;

use super::app::*;

/// Rows that edit no config setting of their own.
#[cfg(test)] // The search runs in this crate's test alone; the binary's tests read the file.
pub const NOT_CONFIG: &[&str] = &[
    // Expands into the mask recipe (masking.sections and friends), which the recipe rows edit.
    "mask_preset",
    // Run options of `qsmxt run`, not settings of the config.
    "source_dicom", "execution_mode", "dry_run", "n_procs", "mem_limit_gb", "slurm_account",
    "slurm_partition", "slurm_time", "slurm_mem", "slurm_cpus", "slurm_submit", "debug", "force", "clean_intermediates",
];

/// One change to a form.
#[derive(Clone, Debug)]
pub enum Act {
    Toggle(&'static str),
    Select(&'static str, usize),
    /// An orientation grouping on the Input tab.
    Group,
    /// Limit the run to this many echoes.
    Echoes(usize),
}

pub fn build(acts: &[Act]) -> App {
    let mut app = App::new();
    for a in acts {
        match a {
            Act::Toggle(f) => app.toggle_field(f),
            Act::Select(f, i) => app.set_field_select(f, *i),
            Act::Group => app.filter_state.orientation_group = "acq".into(),
            Act::Echoes(n) => app.filter_state.num_echoes = n.to_string(),
        }
    }
    app.sync_pipeline_mode();
    app
}

/// Every form reached from a fresh one by changing one thing at a time, as long as each change
/// shows a row not seen before: the changes that make each (shortest first), as the golden file
/// lists them. `the_explored_forms_are_the_golden_files` checks the file is what the search
/// finds.
pub fn explored() -> &'static [Vec<Act>] {
    static FORMS: std::sync::OnceLock<Vec<Vec<Act>>> = std::sync::OnceLock::new();
    FORMS.get_or_init(|| parse(GOLDEN).unwrap_or_else(|e| panic!("{GOLDEN_PATH}: {e}")))
}

/// Where the golden file is, from the crate's directory, and what it says.
const GOLDEN_PATH: &str = "tests/snapshots/explored_forms.txt";
const GOLDEN: &str = include_str!("../tests/snapshots/explored_forms.txt");
#[cfg(test)]
const HEADER: &str = "# Every form the TUI reaches (explore.rs), one per line, as the changes that make it.\n";

/// One form's changes, as a line of the golden file.
#[cfg(test)]
fn line(acts: &[Act]) -> String {
    if acts.is_empty() {
        return "fresh".to_string();
    }
    acts.iter().map(|a| match a {
        Act::Toggle(f) => format!("toggle {f}"),
        Act::Select(f, i) => format!("select {f} {i}"),
        Act::Group => "group".to_string(),
        Act::Echoes(n) => format!("echoes {n}"),
    }).collect::<Vec<_>>().join(", ")
}

/// The golden file's text for these forms.
#[cfg(test)]
fn render(forms: &[Vec<Act>]) -> String {
    let mut out = HEADER.to_string();
    for acts in forms {
        out.push_str(&line(acts));
        out.push('\n');
    }
    out
}

/// The forms a golden file lists.
fn parse(text: &'static str) -> Result<Vec<Vec<Act>>, String> {
    let act = |a: &'static str| -> Result<Act, String> {
        let words: Vec<&'static str> = a.split(' ').collect();
        let n = |w: &str| w.parse::<usize>().map_err(|e| format!("{a:?}: {e}"));
        Ok(match words[..] {
            ["toggle", f] => Act::Toggle(f),
            ["select", f, i] => Act::Select(f, n(i)?),
            ["group"] => Act::Group,
            ["echoes", k] => Act::Echoes(n(k)?),
            _ => return Err(format!("not a change: {a:?}")),
        })
    };
    text.lines().filter(|l| !l.starts_with('#')).map(|l| match l {
        "fresh" => Ok(vec![]),
        _ => l.split(", ").map(act).collect(),
    }).collect()
}

/// A form's rows, as the search tells them apart, and the changes it would try next from it.
#[cfg(test)]
fn look(acts: &[Act]) -> (Vec<String>, Vec<Act>) {
    let app = build(acts);
    let pages = app.all_pages();
    let mut keys = Vec::new();
    let mut next = Vec::new();
    for (_, page, rows) in &pages {
        for r in rows {
            keys.push(match r {
                PipelineRow::AlgoSelect { field, .. } | PipelineRow::Param { field, .. }
                | PipelineRow::Toggle { field, .. } => format!("{page:?}|{field}"),
                other => format!("{page:?}|{other:?}"),
            });
        }
    }
    for (_, _, rows) in &pages {
        for r in rows {
            match *r {
                PipelineRow::AlgoSelect { field, options, .. } if !NOT_CONFIG.contains(&field) || field == "mask_preset" =>
                    next.extend((0..options.len()).map(|i| Act::Select(field, i))),
                PipelineRow::Toggle { field, .. } if !NOT_CONFIG.contains(&field) => next.push(Act::Toggle(field)),
                _ => {}
            }
        }
    }
    (keys, next)
}

/// [`look`] at each of `batch`, on every core, in `batch`'s order.
#[cfg(test)]
fn look_all(batch: &[Vec<Act>]) -> Vec<(Vec<String>, Vec<Act>)> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let chunk = batch.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = batch.chunks(chunk)
            .map(|part| s.spawn(move || part.iter().map(|a| look(a)).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("a form's rows")).collect()
    })
}

/// The search behind the golden file, from scratch.
///
/// Breadth first: a form is looked at in the order it was queued, and its changes are queued if
/// it shows a row not seen before. Looking at a form depends on its changes alone, so the forms
/// at the front of the queue are looked at together, on every core, and then taken in queue
/// order; what is found, and in what order, is what looking at them one by one finds.
#[cfg(test)]
fn explore_forms() -> Vec<Vec<Act>> {
    const BATCH: usize = 512;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut tried: BTreeSet<String> = BTreeSet::new();
    let mut queue: std::collections::VecDeque<Vec<Act>> =
        [vec![], vec![Act::Group], vec![Act::Echoes(1)], vec![Act::Group, Act::Echoes(1)]].into();
    let mut out = Vec::new();
    while !queue.is_empty() {
        let batch: Vec<Vec<Act>> = queue.drain(..queue.len().min(BATCH)).collect();
        let looks = look_all(&batch);
        for (acts, (keys, next)) in batch.into_iter().zip(looks) {
            let mut new = acts.is_empty();
            for key in keys {
                new |= seen.insert(key);
            }
            if !new {
                continue;
            }
            for a in next {
                let mut n = acts.clone();
                n.push(a);
                if tried.insert(format!("{n:?}")) {
                    queue.push_back(n);
                }
            }
            out.push(acts);
        }
    }
    out
}

/// The forms the search finds now are the golden file's, in its order. The tests that go through
/// every form read the file, so this is what makes them go through every form the TUI reaches.
///
/// The golden files of what each form builds (`form_snapshots`) list the forms in the order the
/// search finds them, so the search must find the same forms in the same order every time:
/// nothing in it may follow a hash map's order, the clock or which thread finishes first. A
/// search that did would not match the file, which another process (with other hash seeds and
/// other timings) wrote.
#[test]
#[ignore = "slow: builds every form the search tries, tens of thousands (about 2 min in a debug build on 8 cores)"]
fn the_explored_forms_are_the_golden_files() {
    let found = explore_forms();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots");
    crate::snapshot::check(dir, "explored_forms.txt", &render(&found));
    // The file says what the search found, and nothing else.
    assert_eq!(format!("{:?}", parse(GOLDEN).unwrap()), format!("{found:?}"), "{GOLDEN_PATH} is out of date: \
               regenerate it, then build again (the tests read it at compile time)");
}

/// A form's line of the golden file reads back as the form.
#[test]
fn a_golden_file_line_reads_back_as_its_form() {
    let forms = vec![
        vec![],
        vec![Act::Group, Act::Echoes(1), Act::Toggle("masking.two_pass"), Act::Select("inversion.algorithm", 7)],
    ];
    let text: &'static str = Box::leak(render(&forms).into_boxed_str());
    assert_eq!(format!("{:?}", parse(text).unwrap()), format!("{forms:?}"));
    assert!(parse("toggle").is_err() && parse("select a b").is_err());
}
