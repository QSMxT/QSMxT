use super::*;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// A variant's chain: each step named, keyed by the names so far, and `mem` bytes.
fn chain(names: &[&str], mem: u64) -> Vec<KeyedStep> {
    let mut key = String::new();
    names.iter().map(|n| {
        key.push_str(n);
        KeyedStep { name: n.split(':').next().unwrap().to_string(), key: key.clone(), memory: mem }
    }).collect()
}

/// Three variants on one run, sharing the mask and field map, two of them the background removal
/// too: the shared steps appear once, each in one segment, and every variant gets a leaf that
/// follows the steps it shares.
#[test]
fn the_graph_merges_the_steps_variants_share() {
    let rts = chain(&["mask", "unwrap", "bgremove:vsharp", "invert:rts"], 10);
    let tv = chain(&["mask", "unwrap", "bgremove:vsharp", "invert:tv"], 20);
    let pdf = chain(&["mask", "unwrap", "bgremove:pdf", "invert:rts"], 30);
    let segs = build(&[vec![rts, tv, pdf]]);
    type Shown<'a> = (Vec<usize>, Option<&'a str>, Vec<&'a str>, Option<usize>);
    let shown: Vec<Shown> = segs.iter()
        .map(|s| (s.variants.clone(), s.until.as_deref(), s.steps.iter().map(String::as_str).collect(), s.parent)).collect();
    assert_eq!(shown, vec![
        (vec![0, 1, 2], Some("unwrap"), vec!["mask", "unwrap"], None),
        (vec![0, 1], Some("bgremove"), vec!["bgremove"], Some(0)),
        (vec![0], None, vec!["invert"], Some(1)),
        (vec![1], None, vec!["invert"], Some(1)),
        (vec![2], None, vec!["bgremove", "invert"], Some(0)),
    ]);
    assert_eq!(segs[4].memory, 30);
    // Every step of every variant is computed in exactly one segment on its path.
    let computed: usize = segs.iter().map(|s| s.steps.len()).sum();
    assert_eq!(computed, 2 + 1 + 1 + 1 + 2);
    // A plain run, or variants that share nothing, are one leaf each.
    let plain = build(&[vec![chain(&["mask", "unwrap"], 1)], vec![chain(&["mask", "unwrap"], 1)]]);
    assert!(plain.iter().all(|s| s.is_leaf() && s.parent.is_none()) && plain.len() == 2);
    assert_eq!(plain[1].run, 1);
}

/// The scheduler runs a segment only after its parent, never lets the segments running exceed
/// the memory cap (one at a time when one alone does not fit), and skips the children of a
/// segment that failed.
#[test]
fn the_scheduler_respects_the_memory_cap_and_the_order() {
    let seg = |memory: u64, parent: Option<usize>| Segment {
        run: 0, variant: 0, variants: vec![0], until: None, steps: vec![], parent, memory,
    };
    // Two roots of 6 under a cap of 10 (one at a time), their children of 3 (several at once), and
    // one of 25, alone over the cap.
    let segments = vec![seg(6, None), seg(6, None), seg(3, Some(0)), seg(3, Some(0)), seg(3, Some(1)), seg(25, None)];
    let (now, most, running) = (AtomicU64::new(0), AtomicU64::new(0), AtomicUsize::new(0));
    let order = Mutex::new(Vec::new());
    let out = schedule(&segments, Some(10), 4, |i| {
        let m = now.fetch_add(segments[i].memory, Ordering::SeqCst) + segments[i].memory;
        if running.fetch_add(1, Ordering::SeqCst) > 0 {
            most.fetch_max(m, Ordering::SeqCst);
        }
        order.lock().unwrap().push(i);
        std::thread::sleep(std::time::Duration::from_millis(15));
        running.fetch_sub(1, Ordering::SeqCst);
        now.fetch_sub(segments[i].memory, Ordering::SeqCst);
        if i == 1 { Err("boom".into()) } else { Ok(()) }
    });
    assert!(most.load(Ordering::SeqCst) <= 10, "segments running together held {}", most.load(Ordering::SeqCst));
    let order = order.into_inner().unwrap();
    let at = |i: usize| order.iter().position(|&j| j == i);
    assert!(at(2).unwrap() > at(0).unwrap() && at(3).unwrap() > at(0).unwrap(), "{order:?}");
    assert_eq!(at(4), None, "the child of a failed segment does not run");
    assert!(out[4].as_ref().unwrap_err().contains("boom"));
    assert!(out[5].is_ok(), "a segment over the cap still runs, alone");
    let leaves = leaf_outcomes(&segments[..1], &out[..1], 1, 1);
    assert!(leaves[0][0].is_ok());
}

/// A segment whose job panics fails, with the panic's message; the others still run.
#[test]
fn a_job_that_panics_fails_its_segment() {
    let seg = |parent: Option<usize>| Segment {
        run: 0, variant: 0, variants: vec![0], until: None, steps: vec![], parent, memory: 0,
    };
    let segments = vec![seg(None), seg(Some(0)), seg(None)];
    let out = schedule(&segments, None, 2, |i| if i == 0 { panic!("index out of range") } else { Ok(()) });
    assert!(out[0].as_ref().unwrap_err().contains("index out of range"), "{:?}", out[0]);
    assert!(out[1].is_err(), "its child does not run");
    assert!(out[2].is_ok());
}
