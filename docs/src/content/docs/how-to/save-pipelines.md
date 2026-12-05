---
title: Save and reuse pipelines
description: "Give a set of QSMxT settings a name, keep it in your library or with a dataset, and run it by name."
---

**Goal:** keep settings you have chosen under a name, and run them again on other data.

A saved pipeline is a name and a settings file. QSMxT keeps your saved pipelines in
`~/.qsmxt/pipelines/` (set `QSMXT_PIPELINES_DIR` to keep them elsewhere), one
`<name>.toml` file each, named after the pipeline: "RTS, PDF, 7T" is `rts-pdf-7t.toml`.

## Steps

1. Save the settings under a name. Give `qsmxt run`'s flags, a settings file, or both:

   ```sh
   qsmxt pipelines save "RTS, PDF, 7T" --bf-algorithm pdf --qsm-algorithm rts \
       --description "PDF for the 7T cohort"
   qsmxt pipelines save "Cohort A final" --config study/bids/derivatives/qsmxt/pipeline_config.toml
   ```

   `--pipeline medi-toolbox` (or another toolbox pipeline) starts from that toolbox's settings,
   as it does for `qsmxt run`. `--replace` saves over a pipeline of the same name.

2. See what you have, and what each one changes:

   ```sh
   qsmxt pipelines list
   qsmxt pipelines show "RTS, PDF, 7T"
   qsmxt pipelines show "RTS, PDF, 7T" --diff medi-toolbox
   ```

3. Run it by name, on any dataset:

   ```sh
   qsmxt run study/bids --pipeline "RTS, PDF, 7T"
   ```

   The name or the file name both work (`--pipeline rts-pdf-7t`), and so does a file
   (`--pipeline ./my.toml`). Flags given after it change its settings, as they do after
   `--config`. A saved pipeline holds every setting its pipeline uses (as a run's
   `pipeline_config.toml` does), so it takes the place of `--config`: give one or the other. Results go to `derivatives/qsmxt/`, as for any run.

## Design a pipeline in the TUI

To choose the settings on the TUI's forms rather than with flags:

```sh
qsmxt pipelines new --tui
qsmxt pipelines new --tui --from medi-toolbox --bids study/bids
qsmxt pipelines edit "RTS, PDF, 7T" --tui
```

The TUI opens with three tabs: Pipeline (start from QSMxT's defaults or a toolbox pipeline),
Reconstruction (every setting) and Methods (the methods text and pipeline graph). `--from`
starts from a pipeline, built in or saved. `--bids` is optional: the Methods tab then plans the
pipeline on that dataset's runs, and `edit` and `--from` look in its pipelines first.

**F5 is Save and exit.** A new pipeline asks for its name and is saved to your library, as
`qsmxt pipelines save` saves it. An edited pipeline is written back to its own file: your
library's, the dataset's copy, or the file you named. The box above the keys says where. Nothing
is written before then. `q` discards your changes, asking first if you made any.

The command exits with status 0 once the pipeline is saved, and 3 when it was discarded (1 is an
error, such as a pipeline that cannot be opened).

## What a saved pipeline holds

Every reconstruction and output setting, written out in full, so a saved pipeline does not
change when a later QSMxT changes a default. A setting the file does not name takes the
current default when it is read.

Some settings belong to a dataset rather than a pipeline, and are left out when you save:
the orientation groups (`--orientation-group`, `--orientation-reference`) and the tools whose
derivatives are used (`--use-custom-masks`, `--use-custom-qsm`, `--use-custom-r2`,
`--use-custom-r2prime`, `--use-custom-dseg`). `qsmxt pipelines save` says which it left out.
Give them as flags when you run.

The file is a `pipeline_config.toml` with a `[saved_pipeline]` table holding the name, the
description and when it was saved. `--config` reads such a file too, and passes over that table.

## See a pipeline's methods text and graph

Any pipeline, built in or saved, shows the methods text and pipeline graph a run of it would
write, without a dataset:

```sh
qsmxt pipelines show medi-toolbox --methods
qsmxt pipelines show "RTS, PDF, 7T" --graph svg > rts.svg
qsmxt pipelines show "RTS, PDF, 7T" --json
```

They are planned on a typical multi-echo scan, as the TUI's Methods tab shows them before a run
is chosen: a step that depends on the data, such as phase scaling ("only when the phase is not
in radians"), is drawn as conditional. To plan on one of your runs instead, name the dataset and
the run: `--bids study/bids --run sub-1_ses-1`. Its headers and phase are read, so the graph
shows the steps as that run takes them.

`--graph` writes `svg`, `mermaid`, `json` or `text`. `--json` gives one object for other
programs: the pipeline's `name`, `id`, `kind` (`builtin`, `toolbox`, `saved` or `dataset`),
`description`, `settings_differing_from_defaults`, `methods`, `graph_svg` and `graph`.

## Share a pipeline

- **With a dataset:** `qsmxt pipelines save-to-dataset "RTS, PDF, 7T" study/bids` copies it
  into `study/bids/code/qsmxt/pipelines/`, BIDS's place for the code and settings that made the
  derivatives. Anyone with the dataset can then run `--pipeline "RTS, PDF, 7T"`, on a cluster
  too. A dataset's pipelines are found before your library's; when both have a pipeline of the
  same name with different settings, QSMxT stops and names both files.
- **As a file:** `qsmxt pipelines export "RTS, PDF, 7T" rts.toml`, then
  `qsmxt pipelines import rts.toml` on the other machine. A run's `pipeline_config.toml` imports
  too, under a name you give with `--name`.

## Manage your library

```sh
qsmxt pipelines rename "RTS, PDF, 7T" "RTS, PDF"
qsmxt pipelines copy medi-toolbox "MEDI, my mask"
qsmxt pipelines rm "RTS, PDF"
```

Renaming or removing a pipeline changes nothing in results you have already made: each run
keeps its own `pipeline_config.toml`. The built-in pipelines (`qsmxt-defaults` and the
[toolbox pipelines](/QSMxT/toolbox-pipelines/)) keep their names, so a saved pipeline cannot
take one.

Every command is in the [command-line reference](/QSMxT/reference/cli/#qsmxt-pipelines).
