//! A run's resource timeline: the process's memory and CPU sampled every second while runs
//! execute, and each run's steps as bands on the same clock, written beside the run as
//! `workflow/<run>/resources.json`:
//!
//! ```json
//! {"interval_s": 1, "samples": [{"t": 0.0, "rss_bytes": 0, "cpu_cores": 0.0}],
//!  "steps": [{"name": "Field map", "start": 12.3, "end": 19.9}]}
//! ```
//!
//! `t` and a step's `start`/`end` are seconds since the run started; a step's `name` is its stage's
//! label ([`qsmxt_engine::plan::Stage::label`]).
//!
//! The samples are the process's (resident memory; CPU cores in use, from the CPU time it used
//! since the last sample), so they cannot be split between runs the process runs at once. A run
//! that had the process to itself (a Slurm job, the browser page's one process per run, a local
//! run of one run at a time) gets the samples of its window in its own file. A run that shared the
//! process gets none there, and `process_file` and `process_t0` say where they are: every sample of
//! the process is also written to `workflow/resources-<pid>.json` (`<pid>`: [`crate::process_tag`]) (with no steps), on a clock that
//! starts when the process's first run started, and the run started `process_t0` seconds into it.
//!
//! Sampling never touches the run: a background thread, every error ignored, nothing written until
//! a run ends. Memory is read on Linux (`/proc/self/status`) and CPU time on Linux
//! (`/proc/self/stat`); elsewhere they are `null`.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;

/// Seconds between samples.
const INTERVAL_S: u64 = 1;

/// The kernel's clock ticks per second in `/proc` (USER_HZ, 100 on every Linux architecture).
const TICKS_PER_S: f64 = 100.0;

#[derive(Debug, Clone, Copy, Serialize)]
struct Sample {
    t: f64,
    rss_bytes: Option<u64>,
    cpu_cores: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
struct Band {
    name: String,
    start: f64,
    end: f64,
}

/// The process's sampler: its clock, the samples, and the runs' windows on that clock.
struct Sampler {
    started: Instant,
    samples: Mutex<Vec<Sample>>,
    /// Each run's window: (id, start, end once it has ended).
    windows: Mutex<Vec<(u64, f64, Option<f64>)>>,
    /// CPU seconds and clock time at the last sample, for the next one's CPU cores.
    last_cpu: Mutex<Option<(f64, f64)>>,
}

/// The process's CPU time so far (user + system), in seconds.
fn cpu_seconds() -> Option<f64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let stat = fs_err::read_to_string("/proc/self/stat").ok()?;
    // The command name is in brackets and can hold spaces: the fields after it start with the
    // state (field 3), so utime and stime (fields 14 and 15) are the 12th and 13th after it.
    let rest = &stat[stat.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let ticks = fields.get(11)?.parse::<f64>().ok()? + fields.get(12)?.parse::<f64>().ok()?;
    Some(ticks / TICKS_PER_S)
}

impl Sampler {
    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    fn sample(&self) {
        let t = self.now();
        let rss = Some(super::memory::process_rss_bytes()).filter(|&b| b > 0);
        let cpu = cpu_seconds();
        let mut last = self.last_cpu.lock().unwrap_or_else(|e| e.into_inner());
        let cores = match (cpu, *last) {
            (Some(c), Some((c0, t0))) if t > t0 => Some(((c - c0) / (t - t0)).max(0.0)),
            _ => None,
        };
        *last = cpu.map(|c| (c, t));
        drop(last);
        self.samples.lock().unwrap_or_else(|e| e.into_inner()).push(Sample { t, rss_bytes: rss, cpu_cores: cores });
    }
}

/// The process's sampler, its thread started with the first run. Where threads cannot be started
/// (WebAssembly), the samples are only those taken as runs start and end.
fn sampler() -> &'static Arc<Sampler> {
    static SAMPLER: OnceLock<Arc<Sampler>> = OnceLock::new();
    SAMPLER.get_or_init(|| {
        let s = Arc::new(Sampler {
            started: Instant::now(), samples: Mutex::new(Vec::new()), windows: Mutex::new(Vec::new()),
            last_cpu: Mutex::new(None),
        });
        let bg = Arc::clone(&s);
        let _ = std::thread::Builder::new().name("qsmxt-resources".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_secs(INTERVAL_S));
            bg.sample();
        });
        s
    })
}

/// One run's timeline: its window on the process's clock and its steps' bands.
pub struct RunTimeline {
    id: u64,
    start: f64,
    steps: Vec<Band>,
    step_started: Option<f64>,
}

impl RunTimeline {
    /// A run starting now.
    pub fn begin() -> RunTimeline {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let s = sampler();
        s.sample();
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let start = s.now();
        s.windows.lock().unwrap_or_else(|e| e.into_inner()).push((id, start, None));
        RunTimeline { id, start, steps: Vec::new(), step_started: None }
    }

    /// Seconds since the run started.
    fn now(&self) -> f64 {
        sampler().now() - self.start
    }

    /// A step started computing.
    pub fn step_started(&mut self) {
        self.step_started = Some(self.now());
    }

    /// The step that started last finished: its band, under its stage's label.
    pub fn step_finished(&mut self, label: &str) {
        if let Some(start) = self.step_started.take() {
            self.steps.push(Band { name: label.to_string(), start, end: self.now() });
        }
    }

    /// The run ended: write its timeline to `run_dir/resources.json`, and every sample of the
    /// process so far to `workflow_dir/resources-<pid>.json`. Errors are ignored: the timeline
    /// is a report, never a reason for a run to fail.
    pub fn finish(&mut self, run_dir: &Path, workflow_dir: &Path) {
        let s = sampler();
        s.sample();
        let end = s.now();
        let shared = {
            let mut windows = s.windows.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(w) = windows.iter_mut().find(|w| w.0 == self.id) {
                w.2 = Some(end);
            }
            windows.iter().any(|&(id, a, b)| id != self.id && a < end && b.is_none_or(|b| b > self.start))
        };
        let samples = s.samples.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let process_file = format!("resources-{}.json", crate::process_tag());
        let mut json = serde_json::json!({ "interval_s": INTERVAL_S, "samples": [], "steps": std::mem::take(&mut self.steps) });
        if shared {
            json["process_file"] = process_file.clone().into();
            json["process_t0"] = self.start.into();
        } else {
            let own: Vec<Sample> = samples.iter().filter(|x| x.t >= self.start && x.t <= end)
                .map(|x| Sample { t: x.t - self.start, ..*x }).collect();
            json["samples"] = serde_json::json!(own);
        }
        let process = serde_json::json!({ "interval_s": INTERVAL_S, "samples": samples, "steps": [] });
        let _ = fs_err::create_dir_all(run_dir).and_then(|_| fs_err::write(run_dir.join("resources.json"), json.to_string()));
        let _ = fs_err::create_dir_all(workflow_dir).and_then(|_| fs_err::write(workflow_dir.join(process_file), process.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run's file has its steps as bands, under their labels, on the run's clock, and samples
    /// starting at 0; the process file has the samples.
    #[test]
    fn a_runs_file_has_its_step_bands_and_samples() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = RunTimeline::begin();
        t.step_started();
        t.step_finished("Field map");
        t.step_finished("Not started");
        t.finish(&dir.path().join("workflow/sub-1"), &dir.path().join("workflow"));
        let json: serde_json::Value = serde_json::from_str(
            &fs_err::read_to_string(dir.path().join("workflow/sub-1/resources.json")).unwrap()).unwrap();
        assert_eq!(json["interval_s"], 1);
        let steps = json["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0]["name"], "Field map");
        assert!(steps[0]["start"].as_f64().unwrap() <= steps[0]["end"].as_f64().unwrap());
        // Another test's run may share the process: then the samples are in the process file.
        match json["samples"].as_array().unwrap().first() {
            Some(first) => assert!(first["t"].as_f64().unwrap() >= 0.0),
            None => assert!(json["process_file"].is_string()),
        }
        let process = dir.path().join(format!("workflow/resources-{}.json", crate::process_tag()));
        assert!(fs_err::read_to_string(process).unwrap().contains("\"samples\""));
    }

    #[test]
    fn cpu_time_is_read_where_proc_is() {
        assert_eq!(cpu_seconds().is_some(), cfg!(target_os = "linux"));
    }
}
