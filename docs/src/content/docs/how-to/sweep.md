---
title: Sweep settings
description: "Run one pipeline with some settings varied, each combination kept as a named variant."
---

**Goal:** run the same data through several versions of one pipeline (fix unwrapping and
background removal, try three dipole inversions, say) and keep every result side by side.

A sweep expands one base pipeline into [named variants](/QSMxT/how-to/compare-pipelines/), one
for each combination of the values you give. Each variant is a complete derivatives dataset in
`derivatives/qsmxt-variants/<variant>/`. Steps the variants share (loading, masking, unwrapping,
background removal, ...) are computed once and reused through the variants' shared step store.

## Steps

1. Check what the sweep would run, without running anything:

   ```sh
   qsmxt run study/bids --sweep qsm-algorithm=rts,tv,ilsqr --sweep-name inv --dry
   ```

   The dry run lists each variant, what it changes from the base, its estimated peak memory, and
   whether it already holds results, followed by the sweep's methods text.

2. Run it:

   ```sh
   qsmxt run study/bids --sweep qsm-algorithm=rts,tv,ilsqr --sweep-name inv
   ```

   This makes the variants `inv.qsm-rts`, `inv.qsm-tv` and `inv.qsm-ilsqr`. Several `--sweep` flags
   form a product: `--sweep qsm-algorithm=rts,tv --sweep bf-algorithm=vsharp,pdf` gives four
   variants. Every other setting comes from the base: `--config`, `--pipeline` and the other flags.

3. To compare saved or toolbox pipelines directly, run each as a variant of its own name:

   ```sh
   qsmxt run study/bids --variants "My pipeline",medi-toolbox,sti-suite-ilsqr
   ```

4. For anything more (one algorithm's parameters swept without crossing them with the other
   algorithms, variants given outright, combinations left out), write a
   [sweep file](/QSMxT/reference/sweep-file/). `qsmxt sweep init` prints one to start from:

   ```sh
   qsmxt sweep init -o inv.toml
   qsmxt run study/bids --sweep-file inv.toml --dry
   ```

In the TUI, the Variants tab builds the same sweep: `v` on a Reconstruction setting sweeps it,
the tab lists the variants as you go, and `F5` runs them (see
[The terminal UI](/QSMxT/background/tui/#sweeps-and-variants)).

## Before anything runs

- Each variant is checked against every run as a single run is. If a variant can't run on this
  data, the whole sweep is refused and that variant and setting are named. With `--skip-invalid`
  (or `skip_invalid = true`) those variants are dropped and listed instead.
- If two variants would compute the same thing (an RTS parameter swept under TV, say), only the
  first is run. The dry run lists which variants were merged.
- Over 16 variants you get a warning. Over 32 the sweep is refused unless you raise the limit with
  `--max-variants`.
- A variant name that already holds results made with other settings is refused unless you pass
  `--replace-variants`.

Nothing is changed in a variant except the values you sweep: no setting is corrected or completed
for it. Recommendations are applied only with `--accept-recommendations` or
`--accept-reference-settings`, and then to each variant on its own.

## What you get

| Path | What it is |
|---|---|
| `derivatives/qsmxt-variants/<variant>/` | Each variant's results, laid out as `derivatives/qsmxt/` is. Its `variant.json` names the sweep and the values the variant took |
| `derivatives/qsmxt-variants/sweeps/<name>/sweep.toml` | The sweep as given (`--sweep` flags are written out as a sweep file) |
| `derivatives/qsmxt-variants/sweeps/<name>/variants.tsv` | Every variant the sweep expanded to, with what became of it: run, excluded, refused, or merged as a duplicate |
| `derivatives/qsmxt-variants/sweeps/<name>/methods.md` | The base pipeline's methods text, then what was varied |
| `derivatives/qsmxt-variants/sweeps/<name>/qsmxt.log` | The sweep's log |

The variants of each run are merged into one step graph: the steps they share (the same step,
computed from the same settings) are computed once, by the first of them, and each variant's own
steps follow. The graph's parts run at once, across variants and across runs, as many as
`--n-procs` allows and only as many as fit in the memory available, each held to the largest
estimate of the steps it computes. The log names each line's run and variant (`sub-1 [inv.qsm-tv]:`).

`qsmxt slurm` takes the same flags and writes the graph as jobs: one per part (the steps some
variants share, or one variant's own), each after the one it follows, and each variant's
aggregation job after its own, then a job comparing the variants ([`qsmxt compare`](/QSMxT/how-to/compare-pipelines/#compare-the-variants))
once every aggregation has ended. The jobs go in each variant's `slurm/` folder, and the sweep's
folder has a `submit.sh` that submits them all.
