---
title: Run QSMxT on your data
description: "Make susceptibility maps from a BIDS dataset, in the TUI or on the command line."
---

**Goal:** a susceptibility map for every scan in your BIDS dataset. The defaults are meant to
work as they are; you don't need to choose any methods.

## In the TUI

1. Start it:

   ```sh
   qsmxt tui
   ```

2. On the **Input** tab, leave *Input mode* on **BIDS** and fill in the BIDS directory. The run
   tree lists the scans QSMxT found.
3. Press `F5` to run (or use the button on the **Execution** tab).

The TUI shows the matching `qsmxt run` command as you change settings, so you can copy it into
a script later.

## On the command line

1. Check what will run, without running anything:

   ```sh
   qsmxt run study/bids --dry
   ```

2. Run:

   ```sh
   qsmxt run study/bids
   ```

Results go to `study/bids/derivatives/qsmxt/`. To write them somewhere else, add the output
directory: `qsmxt run study/bids /path/to/output`.

## Check it worked

Each scan has a `*_Chimap.nii` under `derivatives/qsmxt/sub-*/anat/`, and the log
(`derivatives/qsmxt/qsmxt.log`) has no errors. [Look at your results](/QSMxT/how-to/results/) says what to
check.

## Optional

- **Only some scans:** `qsmxt run study/bids --include "sub-01*"` (or `--exclude`). In the TUI,
  use *Include* and *Exclude* on the Input tab.
- **Re-running** skips the steps that already finished, so changing a late setting is quick.
  `--force` starts again from scratch.
- **Memory:** QSMxT runs several scans at once, as many as the memory allows (inside a Slurm
  job or a container, its limit), sharing all the threads (`--n-procs`). `--mem-limit-gb` sets
  the limit yourself.
- **Save the settings:** every run writes them to `derivatives/qsmxt/pipeline_config.toml`.
  Run them again with `qsmxt run other/bids --config pipeline_config.toml`; flags given
  beside `--config` win. The file lists only the settings the pipeline uses (see
  [what QSMxT writes](/QSMxT/reference/configuration/#what-qsmxt-writes)).
  To keep them under a name and run them with `--pipeline <name>`, see
  [Save and reuse pipelines](/QSMxT/how-to/save-pipelines/).
- **Follow a run from a script:** `qsmxt run study/bids --events run.jsonl` writes what the
  run does as it happens, one JSON object per line: `run_started`, `step_started` and
  `step_finished` (with `seconds`), `step_cached`, `output` (each file written, with its `path`,
  `kind` such as `mask`, `field` or `chi`, and whether it is `published`), `warning`, `error`,
  `run_done` (each run's end: `run`, `ok`, `error`) and `run_finished` (`ok`, `runs`,
  `output_dir`, `methods`). Every event has `time`, in seconds since
  the start. `qsmxt validate study/bids --json` describes a dataset the same way: its runs,
  echoes, field strength, what each run can make and the pipelines that run on it.
- **Start from a published toolbox's pipeline** (MEDI, STI Suite, QSMART, …): see
  [Toolbox pipelines](/QSMxT/toolbox-pipelines/).

## If your data is different

QSMxT checks every scan before it starts and stops with a message if something it needs is
missing. The [Your data](/QSMxT/data/) pages say what it does automatically for single-echo,
oblique, 2D, 7 T, rodent and other data, and what you may want to change. Every setting is in
[Settings](/QSMxT/reference/configuration/).
