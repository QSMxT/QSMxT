//! The step graph a sweep's runs are scheduled on, and the scheduler that runs it.
//!
//! For each run, every variant's plan is a chain of steps. Variants that start with the same
//! steps, computed from the same settings, share them: [`build`] merges the chains into a tree
//! per run, keyed by [`step_keys`] (each step's name, algorithm and the settings it reads, chained
//! to the steps before it, as the step store's keys are). A node of the tree is a **segment**: a
//! linear chain of steps, computed once, by one variant's run stopped after its last step
//! ([`crate::pipeline::runner::run_pipeline_until`]). Its children are the variants' own steps,
//! each a segment that depends on it. A leaf is one variant's whole run (its shared steps found in
//! the step store, its own computed).
//!
//! [`schedule`] runs the segments of every run at once as their parents finish, as many as the
//! threads allow and only as many as fit in memory, each held to the largest estimate of the
//! steps it computes ([`qsmxt_engine::memory`]). A plain run is a graph of one leaf per run.
//!
//! The keys only decide what is run once: every variant's leaf runs its whole plan under the step
//! store's own keys, so a step the tree wrongly took as shared is computed again under its own
//! key, never read in place of another's. Two segments that compute the same step at once are
//! kept apart by the store's lock on that step.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex};

use qsmxt_engine::plan::{Plan, Stage};

/// One step of a variant's plan on a run, as the tree sees it: its name, its key (chained to the
/// steps before it) and its memory estimate.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyedStep {
    pub name: String,
    pub key: String,
    pub memory: u64,
}

/// The steps of `plan` (its configuration as planned), each keyed by what it computes from: the
/// key of the step before it, its name, its algorithm and the part of the configuration it reads
/// ([`qsmxt_engine::cache::consumed_config`]); the first by what the load step decides the grid
/// from. Each carries its memory estimate.
pub fn step_keys(plan: &Plan) -> Vec<KeyedStep> {
    let c = &plan.config;
    let p = &c.pipeline;
    let mut key = qsmxt_engine::cache::key_hash(&format!(
        "{}|{}|{}|{}|{}", p.axial_resampling, p.obliquity_threshold, p.ignore_slice_gap,
        serde_json::to_string(&c.motion_correction).unwrap_or_default(), serde_json::to_string(&c.registration).unwrap_or_default()));
    plan.steps.iter().filter(|s| s.stage != Stage::Load).map(|s| {
        key = qsmxt_engine::cache::key_hash(&format!("{key}|{}|{}|{}", s.name, s.algorithm.as_deref().unwrap_or(""),
            qsmxt_engine::cache::consumed_config(s.stage, c)));
        KeyedStep { name: s.name.clone(), key: key.clone(), memory: s.memory_bytes }
    }).collect()
}

/// A chain of steps computed once, for the variants that share it.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// The run (its index).
    pub run: usize,
    /// The variant whose run computes it (the first of `variants`).
    pub variant: usize,
    /// Every variant that shares it.
    pub variants: Vec<usize>,
    /// The step it stops after; `None` for a leaf, a variant's whole run.
    pub until: Option<String>,
    /// The steps it computes, in order (a leaf's: the variant's own).
    pub steps: Vec<String>,
    /// The segment it follows, if any.
    pub parent: Option<usize>,
    /// The most memory any of its steps is estimated to hold.
    pub memory: u64,
}

impl Segment {
    pub fn is_leaf(&self) -> bool {
        self.until.is_none()
    }
}

/// The segments of every run: for run `r`, `runs[r][v]` is variant `v`'s keyed steps on it. Each
/// run's variants are merged into a tree where their steps agree; every variant gets a leaf.
/// Segments come parents first.
pub fn build(runs: &[Vec<Vec<KeyedStep>>]) -> Vec<Segment> {
    let mut out = Vec::new();
    for (r, variants) in runs.iter().enumerate() {
        let all: Vec<usize> = (0..variants.len()).collect();
        split(r, variants, all, 0, None, &mut out);
    }
    out
}

fn memory_of(steps: &[KeyedStep]) -> u64 {
    steps.iter().map(|s| s.memory).max().unwrap_or(0)
}

/// The tree under `parent` for the variants `vars` of run `r`, from step `start` on.
fn split(r: usize, steps: &[Vec<KeyedStep>], vars: Vec<usize>, start: usize, parent: Option<usize>, out: &mut Vec<Segment>) {
    // Variant `v`'s own steps, from step `from` on, after the segment `parent`.
    let leaf = |v: usize, from: usize, parent: Option<usize>, out: &mut Vec<Segment>| {
        let own = &steps[v][from.min(steps[v].len())..];
        out.push(Segment {
            run: r, variant: v, variants: vec![v], until: None,
            steps: own.iter().map(|s| s.name.clone()).collect(), parent, memory: memory_of(own),
        });
    };
    if vars.len() == 1 {
        return leaf(vars[0], start, parent, out);
    }
    // The steps every one of them has, with the same keys.
    let mut end = start;
    while vars.iter().all(|&v| steps[v].get(end).is_some_and(|s| s.key == steps[vars[0]][end].key)) {
        end += 1;
    }
    let mut parent = parent;
    if end > start {
        let shared = &steps[vars[0]][start..end];
        out.push(Segment {
            run: r, variant: vars[0], variants: vars.clone(), until: Some(shared[end - start - 1].name.clone()),
            steps: shared.iter().map(|s| s.name.clone()).collect(), parent, memory: memory_of(shared),
        });
        parent = Some(out.len() - 1);
    }
    // Where they part: grouped by their next step's key, in the order they first appear.
    let mut groups: Vec<(Option<String>, Vec<usize>)> = Vec::new();
    for &v in &vars {
        let next = steps[v].get(end).map(|s| s.key.clone());
        match groups.iter_mut().find(|(k, _)| *k == next && next.is_some()) {
            Some((_, g)) => g.push(v),
            None => groups.push((next, vec![v])),
        }
    }
    for (_, group) in groups {
        if group.len() == 1 {
            leaf(group[0], end, parent, out);
        } else {
            split(r, steps, group, end, parent, out);
        }
    }
}

/// How a segment ended: done, or why not.
pub type Outcome = Result<(), String>;

/// Run `segments`: each once its parent has finished (and not at all, with the parent's error,
/// when the parent failed), at most `max_jobs` at once and, with a `limit`, only while the
/// segments running are estimated to fit in it together (one at a time when one alone does not).
/// `job` runs one segment by its index. Returns each segment's outcome, in order.
pub fn schedule(segments: &[Segment], limit: Option<u64>, max_jobs: usize, job: impl Fn(usize) -> Outcome + Sync) -> Vec<Outcome> {
    #[derive(Clone, PartialEq)]
    enum State { Waiting, Running, Done(Outcome) }
    struct Shared { state: Vec<State>, running: usize, memory: u64 }
    let shared = Mutex::new(Shared { state: vec![State::Waiting; segments.len()], running: 0, memory: 0 });
    let changed = Condvar::new();
    let max_jobs = max_jobs.max(1);
    // The next segment that can start now, marked running; `None` when none can.
    let next = |s: &mut Shared| -> Option<usize> {
        for i in 0..segments.len() {
            if s.state[i] != State::Waiting {
                continue;
            }
            let ready = match segments[i].parent {
                None => true,
                Some(p) => match &s.state[p] {
                    State::Done(Ok(())) => true,
                    State::Done(Err(e)) => {
                        s.state[i] = State::Done(Err(format!("a step it shares failed: {e}")));
                        continue;
                    }
                    _ => false,
                },
            };
            let fits = limit.is_none_or(|l| s.running == 0 || s.memory + segments[i].memory <= l);
            if ready && fits && s.running < max_jobs {
                s.state[i] = State::Running;
                s.running += 1;
                s.memory += segments[i].memory;
                return Some(i);
            }
        }
        None
    };
    std::thread::scope(|scope| {
        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            while let Some(i) = next(&mut guard) {
                let (shared, changed, job) = (&shared, &changed, &job);
                scope.spawn(move || {
                    // A job that panics fails its segment: unwinding past here would leave the
                    // segment running and this loop waiting for ever.
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(i)))
                        .unwrap_or_else(|p| Err(format!("stopped on an internal error: {}", panic_message(&*p))));
                    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                    s.state[i] = State::Done(outcome);
                    s.running -= 1;
                    s.memory -= segments[i].memory;
                    changed.notify_all();
                });
            }
            if guard.state.iter().all(|s| matches!(s, State::Done(_))) {
                break;
            }
            guard = changed.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    });
    shared.into_inner().unwrap_or_else(|e| e.into_inner()).state.into_iter().map(|s| match s {
        State::Done(o) => o,
        _ => Err("not run".to_string()),
    }).collect()
}

/// The message a panic carried.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
    payload.downcast_ref::<&str>().copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message")
}

/// Each variant's leaf outcome per run, from the segments' outcomes: `[variant][run]`.
pub fn leaf_outcomes(segments: &[Segment], outcomes: &[Outcome], n_variants: usize, n_runs: usize) -> Vec<Vec<Outcome>> {
    let mut by: HashMap<(usize, usize), Outcome> = HashMap::new();
    for (s, o) in segments.iter().zip(outcomes) {
        if s.is_leaf() {
            by.insert((s.variant, s.run), o.clone());
        }
    }
    (0..n_variants).map(|v| (0..n_runs).map(|r| by.remove(&(v, r)).unwrap_or_else(|| Err("not run".into()))).collect()).collect()
}

#[cfg(test)]
mod tests;
