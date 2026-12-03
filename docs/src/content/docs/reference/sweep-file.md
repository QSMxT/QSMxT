---
title: Sweep files
description: "The format of a QSMxT sweep file, which qsmxt run --sweep-file runs."
---

A sweep file describes a [sweep](/QSMxT/how-to/sweep/): a base pipeline, the settings to vary,
variants given outright, and combinations to leave out. `qsmxt sweep init` prints a commented one.
It is TOML:

```toml
name = "inv"                     # the sweep's name: variants are inv.<...>, files in sweeps/inv/
base = "My pipeline"             # optional: a saved pipeline, a built-in id, or a file
mode = "product"                 # the only mode: every combination of the axes
skip_invalid = false             # true: drop the variants the data can't run, listed
max_variants = 32                # the most variants the sweep may have

[axes]
"bf-algorithm" = ["vsharp", "pdf"]

# A map axis: each value carries axes of its own, crossed with that value alone.
[axes."qsm-algorithm"]
rts   = {}
ilsqr = {}
tv    = { "tv-lambda" = [1e-3, 2e-3, 5e-3] }

[[variant]]                      # given outright, on the base
label = "medi-paper"
pipeline = "medi-toolbox"

[[exclude]]                      # leave out every combination matching all of these
"bf-algorithm" = "pdf"
"qsm-algorithm" = "ilsqr"
```

Keys of the sweep itself come before the first `[table]` line: in TOML, a key after a table's
line belongs to that table.

This example gives `2 × (1 + 1 + 3) − 1 + 1 = 10` variants, such as
`inv.bf-pdf_qsm-tv_tv-lambda-0.002`.

| Key | Value |
|---|---|
| `name` | Required. The sweep's name: the variants' name prefix and its folder, `derivatives/qsmxt-variants/sweeps/<name>/` |
| `base` | Optional. The pipeline the variants start from: a saved pipeline's name, a built-in pipeline's id, or a pipeline file. If you give it, leave `--config` and `--pipeline` off the command line. Other flags still apply on top. If you leave it out, the base is QSMxT's defaults plus the command line's settings |
| `mode` | `"product"` |
| `[axes]` | Each key names a setting, by its `qsmxt run` option (`qsm-algorithm`) or its [settings path](/QSMxT/reference/configuration/) (`inversion.algorithm`). The key `pipeline` chooses a built-in or saved pipeline. The value is a list of values, or a table of value = { axes crossed with that value alone } |
| `[[variant]]` | `label` (its name), `pipeline` (a pipeline to start from), and any settings, by option or path |
| `[[exclude]]` | Settings and values: a combination matching all of them is left out |
| `skip_invalid` | `true` drops the variants the data can't run, listing them. The default, `false`, refuses the sweep |
| `max_variants` | The most variants allowed (default 32). `--max-variants` on the command line takes precedence |

How each variant is made:

1. Start from the base.
2. Choose its pipeline, if a `pipeline` axis or `[[variant]]` names one, as `--pipeline` does. This
   resets the stages that pipeline covers.
3. Set its other axis values (or its `[[variant]]` settings). Each value goes through the same
   checks as a settings file, so a value a setting doesn't take refuses the sweep, naming the
   variant.

Nothing else is changed. Axes, and the values of a map axis, are taken in alphabetical order of
their keys.

A variant is named `<name>.<option>-<value>_…`. The option is shortened by dropping a final
`-algorithm` (`qsm-tv`, `bf-pdf`, `tv-lambda-0.002`); a pipeline axis contributes the pipeline's
name alone. A `[[variant]]` takes its `label`. Names longer than 64 characters keep a hash of the
whole name.
