//! The per-step memory estimate against what was measured (`fixtures/memory_measured.json`), on
//! the example data (184×256×128, 5 echoes). Nothing is computed here: each record is planned
//! and its steps' estimates compared with the figures recorded when the steps ran.
//!
//! - `browser`: qsmbly's run worker posts the WASM heap's size as each step finishes. The heap
//!   only grows, so a step whose figure is above the one before set it, and its estimate must be
//!   within the margin; any other step's estimate must not exceed the heap by more than the margin.
//!   A record `isolated` at a step ran it in a fresh worker, its earlier steps cached. The
//!   estimate is taken without its safety margin ([`MARGIN`]), as for a `native` record.
//! - `harness`: QSM.rs's WASM harness, one network single-threaded, the heap after it (or out
//!   of memory: the estimate must then exceed the heap), without the margin as above.
//! - `native`: allocations counted per step natively, the volumes held outside the count: the
//!   step's own need, which the native estimate is (before its margin for the allocator).
//! - `rss`: `qsmxt run`'s resident memory, sampled every 10 ms and taken per step (its peak
//!   between one step's end and the next's). This is what a run takes, so the native estimate
//!   itself, its margin included, must cover it: at least the measurement for each step of at
//!   least [`RSS_FLOOR`], and for the run's peak also at most [`RSS_OVER`] above it. (A step that
//!   does not set the peak may hold well under its estimate: iLSQR's work, for one, follows the
//!   mask.) A record may give its
//!   own `dims` (a scan resampled from the example), and its `voxel_size`.
//! - `wasi`: the browser's `qsmxt run` (a WASI build on the page's files), the heap at the run's
//!   end: the browser estimate's peak, its margin included, must cover it, by at most
//!   [`RSS_OVER`], as for an `rss` record's peak.
//!
//! The margin: an estimate may be at most [`UNDER`] below a measurement and at most [`OVER`]
//! above it. Under-estimating lets a run fail; over-estimating only warns too early.

use qsmxt_engine::memory::{Host, MemoryProfile, StoreKind, WASM32_HEAP_BYTES};
use qsmxt_engine::plan::{plan_for, Plan};
use qsmxt_engine::scan::ScanFacts;
use qsmxt_engine::PipelineConfig;
use serde_json::Value;

/// Steps whose recorded figures no longer describe the step, left out until they are measured
/// again:
/// - `magnitude`: measured when that step also corrected the combined magnitude for
///   inhomogeneity; the correction is now a step of its own (`inhomog`, each echo in turn), and
///   neither step's figure has been measured since.
const STALE_STEPS: [&str; 1] = ["magnitude"];

/// Steps whose browser figures are stale, their native ones measured again:
/// - `qsmart`: the browser heap was measured when QSMART kept five intermediates; it keeps
///   sixteen since QSMxT#628. The native records were measured again with all sixteen.
const STALE_BROWSER_STEPS: [&str; 1] = ["qsmart"];

/// Whether a `native` or `browser` record's figure for `step` no longer describes it: the field
/// map on more than one thread, measured when ROMEO unwrapped the echoes in parallel, each with
/// its own working memory. Since QSM.rs#429 its working memory does not grow with the threads;
/// the `rss` and `wasi` records measure it on 1 to 8 threads.
fn stale_unwrap(r: &Value, step: &str) -> bool {
    step == "unwrap" && r["threads"].as_u64().unwrap() > 1
}

/// The safety margin both hosts' estimates carry (`memory::estimate`). The `native`, `browser`
/// and `harness` records are compared with the estimate without it; the `rss` and `wasi` records,
/// a run's whole memory, with it.
const MARGIN: f64 = 1.3;

const UNDER: f64 = 0.10;
const OVER: f64 = 0.30;

/// How far above a resident-memory or `wasi` heap measurement the estimate may be: its margin, and
/// a little for steps that hold less than they are allowed.
const RSS_OVER: f64 = 0.45;
/// Resident steps below this are the process itself and what earlier steps left with the
/// allocator, not the step's own need: too small to set a run's peak.
const RSS_FLOOR: f64 = 0.5e9;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/memory_measured.json")).unwrap()
}

fn facts(fx: &Value, echoes: usize) -> ScanFacts {
    facts_on(fx, echoes, &fx["scan"]["dims"])
}

/// [`facts`] on `dims`' grid.
fn facts_on(fx: &Value, echoes: usize, dims: &Value) -> ScanFacts {
    let s = &fx["scan"];
    let dims: Vec<usize> = serde_json::from_value(dims.clone()).unwrap();
    let tes: Vec<f64> = serde_json::from_value(s["echo_times"].clone()).unwrap();
    ScanFacts {
        dims: (dims[0], dims[1], dims[2]),
        voxel_size: None,
        affine: None,
        n_echoes: echoes,
        echo_times: tes[..echoes].to_vec(),
        echo_numbers: Vec::new(),
        has_magnitude: true,
        magnitude_unused: None,
        n_coils: 1,
        real_imaginary: false,
        field_strength: s["field_strength"].as_f64().unwrap(),
        nominal_field_strength: None,
        imaging_frequency: None,
        b0_dir: None,
        mese_echo_times: None,
        custom_mask: false, custom_dseg: false, custom_qsm: false, custom_r2: false, custom_r2prime: false, sourced: Vec::new(), manufacturer: None, readout_polarity: None,
        phase_in_radians: None,
    }
}

/// The record's configuration: the browser's for a browser or harness record (QSMxT's defaults
/// with the browser profile, as qsmbly starts), QSMxT's own for a native one unless it recorded
/// the profile, then the fixture's `earlier_defaults` (defaults the records were measured under
/// that have changed since), with the record's settings on top.
fn config(fx: &Value, r: &Value, browser: bool) -> PipelineConfig {
    let mut c = PipelineConfig::default();
    if browser {
        let _ = c.apply_browser_profile();
    }
    for s in fx["earlier_defaults"].as_array().unwrap().iter().chain(r["settings"].as_array().unwrap()) {
        let (path, value) = (s[0].as_str().unwrap(), s[1].clone());
        qsmxt_engine::schema::set(&mut c, path, value).unwrap_or_else(|e| panic!("{}: {path}: {e}", r["name"]));
    }
    c
}

/// A `rss` or `wasi` record's configuration: QSMxT's defaults today (no `earlier_defaults`) with
/// the record's settings on top (which name the magnitude output, on when they were measured).
fn current_config(r: &Value) -> PipelineConfig {
    let mut c = PipelineConfig::default();
    for s in r["settings"].as_array().unwrap() {
        let (path, value) = (s[0].as_str().unwrap(), s[1].clone());
        qsmxt_engine::schema::set(&mut c, path, value).unwrap_or_else(|e| panic!("{}: {path}: {e}", r["name"]));
    }
    c
}

fn estimate(p: &Plan, step: &str) -> u64 {
    p.steps.iter().find(|s| s.name == step).unwrap_or_else(|| panic!("no step {step}")).memory_bytes
}

fn gb(b: f64) -> String {
    format!("{:.2} GB", b / 1e9)
}

/// `est` against `measured`: `None` when within the margin, else the line to report. Every
/// comparison is printed as a table row (`cargo test --test memory_calibration -- --nocapture`).
fn off(what: String, est: f64, measured: f64) -> Option<String> {
    let ratio = est / measured;
    println!("| {what} | {} | {} | {:+.0}% |", gb(measured), gb(est), (ratio - 1.0) * 100.0);
    (!(1.0 - UNDER..=1.0 + OVER).contains(&ratio))
        .then(|| format!("{what}: estimated {}, measured {} ({:+.0}%)", gb(est), gb(measured), (ratio - 1.0) * 100.0))
}

/// [`off`] for a resident-memory measurement: never below it, and, for a run's `peak`, at most
/// [`RSS_OVER`] above.
fn off_rss(what: String, est: f64, measured: f64, peak: bool) -> Option<String> {
    let ratio = est / measured;
    println!("| {what} (resident) | {} | {} | {:+.0}% |", gb(measured), gb(est), (ratio - 1.0) * 100.0);
    let over = if peak { 1.0 + RSS_OVER } else { f64::INFINITY };
    (!(1.0..=over).contains(&ratio))
        .then(|| format!("{what}: estimated {}, resident {} ({:+.0}%)", gb(est), gb(measured), (ratio - 1.0) * 100.0))
}

#[test]
fn the_estimate_is_within_the_margin_of_every_measurement() {
    let fx = fixture();
    let mut misses = Vec::new();
    let mut checked = 0;
    println!("| record and step | measured | estimated | difference |\n|---|---|---|---|");
    for r in fx["records"].as_array().unwrap() {
        let name = format!("{} {}", r["kind"].as_str().unwrap(), r["name"].as_str().unwrap());
        let threads = r["threads"].as_u64().unwrap() as usize;
        match r["kind"].as_str().unwrap() {
            "browser" => {
                // The run worker runs a plan with models on the deep-learning bundle's 4 threads.
                let c = config(&fx, r, true);
                let probe = plan_for(&c, &facts(&fx, 5), &MemoryProfile::browser(threads));
                let threads = if probe.models.is_empty() { threads } else { 4 };
                let p = plan_for(&c, &facts(&fx, 5), &MemoryProfile::browser(threads));
                let mut high = 0.0f64;
                for (i, s) in r["heap"].as_array().unwrap().iter().enumerate() {
                    let (step, heap) = (s[0].as_str().unwrap(), s[1].as_f64().unwrap());
                    if STALE_STEPS.contains(&step) || STALE_BROWSER_STEPS.contains(&step) || stale_unwrap(r, step) {
                        high = high.max(heap);
                        continue;
                    }
                    // The estimate's 1.3× margin out, as for a native record.
                    let est = estimate(&p, step) as f64 / MARGIN;
                    // The step that grew the heap set it; the first of an isolated run did too.
                    let set_it = heap > high * 1.001 && (i > 0 || !r["isolated"].is_null() || step != "load");
                    if step == "load" {
                        // Loading reads the scan and the weights into a fresh heap: nothing to model.
                    } else if set_it {
                        misses.extend(off(format!("{name} {step}"), est, heap));
                        checked += 1;
                    } else if est > heap * (1.0 + OVER) {
                        misses.push(format!("{name} {step}: estimated {}, more than the heap ever reached ({})", gb(est), gb(heap)));
                    }
                    high = high.max(heap);
                }
            }
            "harness" => {
                let p = plan_for(&config(&fx, r, true), &facts(&fx, 5), &MemoryProfile::browser(threads));
                let est = estimate(&p, r["step"].as_str().unwrap()) as f64 / MARGIN;
                if r["out_of_memory"].as_bool() == Some(true) {
                    if est <= WASM32_HEAP_BYTES as f64 {
                        misses.push(format!("{name}: ran out of the {} heap, but estimated {}", gb(WASM32_HEAP_BYTES as f64), gb(est)));
                    }
                } else {
                    misses.extend(off(name, est, r["heap"].as_f64().unwrap()));
                }
                checked += 1;
            }
            "native" => {
                let browser_profile = r["browser_profile"].as_bool().unwrap();
                let echoes = r["echoes"].as_u64().unwrap() as usize;
                let profile = MemoryProfile { host: Host::Native, store: StoreKind::Disk, threads };
                let p = plan_for(&config(&fx, r, browser_profile), &facts(&fx, echoes), &profile);
                for s in r["need"].as_array().unwrap() {
                    let (step, need) = (s[0].as_str().unwrap(), s[1].as_f64().unwrap());
                    if STALE_STEPS.contains(&step) || stale_unwrap(r, step) {
                        continue;
                    }
                    // Too small to matter (a header, a lookup) and allocator noise.
                    if need < 50e6 {
                        continue;
                    }
                    // The estimate carries a 1.3× margin for the allocator and file I/O.
                    let est = estimate(&p, step) as f64 / MARGIN;
                    misses.extend(off(format!("{name} {step}"), est, need));
                    checked += 1;
                }
            }
            "wasi" => {
                let c = current_config(r);
                let mut f = facts(&fx, 5);
                f.voxel_size = Some((1.0, 1.0, 1.0));
                let p = plan_for(&c, &f, &MemoryProfile::browser(threads));
                misses.extend(off_rss(format!("{name} peak"), p.peak_memory_bytes as f64, r["peak"].as_f64().unwrap(), true));
                checked += 1;
            }
            "rss" => {
                let echoes = r["echoes"].as_u64().unwrap() as usize;
                let dims = if r["dims"].is_null() { &fx["scan"]["dims"] } else { &r["dims"] };
                let c = current_config(r);
                let mut f = facts_on(&fx, echoes, dims);
                f.voxel_size = serde_json::from_value::<Option<[f64; 3]>>(r["voxel_size"].clone()).unwrap().map(|v| (v[0], v[1], v[2]));
                let p = plan_for(&c, &f, &MemoryProfile::native(threads));
                let rss = r["rss"].as_array().unwrap();
                let mut peak = 0.0f64;
                for s in rss {
                    let (step, bytes) = (s[0].as_str().unwrap(), s[1].as_f64().unwrap());
                    peak = peak.max(bytes);
                    if bytes >= RSS_FLOOR {
                        misses.extend(off_rss(format!("{name} {step}"), estimate(&p, step) as f64, bytes, false));
                        checked += 1;
                    }
                }
                misses.extend(off_rss(format!("{name} peak"), p.peak_memory_bytes as f64, peak, true));
                checked += 1;
            }
            other => panic!("unknown kind {other}"),
        }
    }
    assert!(checked > 100, "only {checked} figures checked");
    assert!(misses.is_empty(), "{} of {checked} outside -{}%/+{}%:\n{}", misses.len(), UNDER * 100.0, OVER * 100.0,
            misses.join("\n"));
}
