---
title: Compare pipelines side by side
description: "Keep the results of several QSMxT pipelines for the same dataset, each under its own name."
---

**Goal:** run several pipelines on the same data and keep each one's results, rather than
overwriting them.

Without a name, every run writes to `derivatives/qsmxt/`, so a run with other settings replaces
the maps of the one before. A **named variant** keeps its own folder,
`derivatives/qsmxt-variants/<name>/`, beside the others.

## Steps

1. Run each pipeline under a name with `--variant`:

   ```sh
   qsmxt run study/bids --variant rts --qsm-algorithm rts
   qsmxt run study/bids --variant tv --qsm-algorithm tv
   qsmxt run study/bids --pipeline medi-toolbox --variant
   qsmxt run study/bids --pipeline "RTS, PDF, 7T" --variant
   ```

   A bare `--variant` takes the name of the pipeline given with `--pipeline`: a toolbox pipeline's
   id, or a [saved pipeline](/QSMxT/how-to/save-pipelines/)'s name. On a cluster,
   `qsmxt slurm … --variant <name>` writes every job's results into the variant.

2. See what you have:

   ```sh
   qsmxt variants list study/bids
   ```

3. Open the maps of each variant in `derivatives/qsmxt-variants/<name>/sub-*/anat/`. Each
   variant is a complete derivatives dataset with its own `methods.md`, `pipeline_config.toml`
   and statistics.

## Shared steps

Variants share what they compute alike: the second of two variants that differ only in the
inversion reuses the first one's mask, field map and background removal from
`derivatives/qsmxt-variants/steps/`, and computes only the inversion and what follows it. See
[Output files](/QSMxT/reference/outputs/#named-variants-derivativesqsmxt-variants).

## A name keeps its settings

Running a name again with the same settings reuses its finished steps, as a plain re-run does.
Running it with other settings is refused before anything is computed, with what differs:

```text
Variant 'rts' holds results made with other settings (QSM inversion: RTS → TV). Choose another
name, or pass --replace to replace them
```

`--replace` removes that variant's results and runs the new settings under the name.

## Keep results you already have

To make an earlier run's `derivatives/qsmxt/` the first variant before adding others:

```sh
qsmxt variants keep study/bids first
```

The results move into `derivatives/qsmxt-variants/first/`, where they are kept as they are. A later
run of `first` computes its steps again, into the shared step store, so that other variants can
reuse them.

## Rename a variant

```sh
qsmxt variants rename study/bids tv "TV, PDF" --dry   # what would change
qsmxt variants rename study/bids tv "TV, PDF"
```

The variant is given by its name or slug. Its folder moves to the new name's
(`derivatives/qsmxt-variants/tv-pdf/`), and its `variant.json`, `dataset_description.json`, the
paths its state files record, `variants.tsv` and the records of the sweep that made it name it
anew. The shared steps stay where they are. A new name that is taken or reserved is refused.

A variant being run is refused. So is one whose `variant.json` still says `running`, as its runs
may be going on elsewhere (Slurm jobs, another computer); `--force` renames it when none is,
for instance after a run was stopped. `--json` prints what was renamed and updated.

Comparisons are not rewritten: the command lists those that still name the old slug, so run
`qsmxt compare` again. Slurm job scripts written for the variant still name the old one, so
write them again with `qsmxt slurm`.

## Remove a variant

```sh
qsmxt variants rm study/bids tv --dry   # what would go
qsmxt variants rm study/bids tv
qsmxt variants gc study/bids            # shared steps no variant uses any more
```

Removing a variant keeps the shared steps the others still use.

Every file is described in [Output files](/QSMxT/reference/outputs/#named-variants-derivativesqsmxt-variants).

## Compare the variants

`qsmxt compare` puts the variants' results side by side:

```sh
qsmxt compare study/bids                        # every variant, into qsmxt-variants/compare/
qsmxt compare study/bids --variants rts,tv      # these
qsmxt compare study/bids --sweep inv            # a sweep's, into its folder (a sweep does this itself)
```

| File | What it holds |
|---|---|
| `desc-variants_stats.tsv` | Every variant's `desc-segmentation_stats.tsv`, stacked, with a leading `variant` column and an `axis-<setting>` column for each value a sweep varied. It is in long format, so it pivots in one line of pandas or R |
| `desc-variants_reference.tsv` | Every variant's `desc-reference_summary.tsv`, stacked the same way |
| `desc-variants_summary.tsv` | One row per variant: its name, settings hash, sweep, status, runs done and failed, the seconds its steps took, and its axis values |
| `report.html` | One self-contained page: the variants with links to their methods text, a dot plot of each structure's mean χ per variant (one dot per subject), and every variant's χ map through the middle slice at ±0.1 ppm |

The comparison shows results; it does not rank or score the variants. Without a reference there is
no ground truth to measure them against.
