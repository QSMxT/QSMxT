---
title: TUI layout and keys
description: "The interactive terminal interface's tabs, keys and mouse."
---

`qsmxt tui` starts the interactive terminal interface. The [Quick start](/QSMxT/start/quick-start/)
and the [guides](/QSMxT/how-to/run-qsm/) say how to use it for each task; this page is its layout
and keys.

## Tips

When the TUI opens it shows a *Did you know?* tip. Press `Enter` on **OK** to close it,
or `n` to see the next tip. To stop the tips, press `→` to select **Don't show tips** and
then `Enter`. Press `?` at any time to see a tip. When tips are off, its **Show tips at
startup** button turns them back on. The setting is saved in `~/.qsmxt/tips.json`. Setting
the `QSMXT_NO_TIPS` environment variable also turns tips off, for example on a shared
install.

## Your last session

The TUI keeps your settings and the Input tab's paths (BIDS, output and configuration file) in
`~/.qsmxt/last-session.toml` a second after each change and when you close it, so closing the
TUI never loses them. The next time it opens with settings that differ from QSMxT's defaults, or
with those paths set, it asks: *Restore the settings from your last session (2 Dec 17:40, 4
settings differ from the defaults)?* **Restore** puts them back in the form; **Start fresh**
(or `Esc`) leaves the form as QSMxT starts it. Nothing is restored unless you choose it, and the
file is not replaced until you have answered. Set `QSMXT_SESSION_FILE` to keep it elsewhere.

## Your own pipelines

The Pipeline tab lists three groups: **DEFAULTS** (QSMxT's defaults), **CUSTOM PIPELINES** (yours)
and **TOOLBOX PIPELINES**. QSMxT's defaults and the toolbox pipelines are read-only starting
points; the header names the pipeline that is open (`Pipeline: MEDI toolbox`, `Pipeline: RTS,
PDF, 7T`).

- **New pipeline…** (`Enter`) asks what to start from (QSMxT's defaults or any other pipeline)
  and a name, then shows the changes loading it makes; **Apply** opens it. From then on it is
  saved as you change its settings, a second after you stop, to `~/.qsmxt/pipelines/` (see
  [Save and reuse pipelines](/QSMxT/how-to/save-pipelines/)).
- **Changing a setting while a built-in pipeline is open** makes the one *Untitled pipeline*, at
  the top of your pipelines, and the header says so. It is not saved anywhere until you press
  `s` on it and give it a name; `x` discards it (asked first), going back to the settings you
  started from. It is kept with your [last session](#your-last-session). Changing a built-in
  pipeline while the untitled pipeline holds other changes asks *Save the untitled pipeline
  first?*: **Save as…** names it (then your new changes are the untitled pipeline), **Discard**
  drops it, and **Cancel** takes your new change back.
- **Opening** one of your pipelines (`Enter`) shows the changes it makes first, as for a toolbox
  pipeline; nothing changes before **Apply**. The settings that belong to your data (orientation
  groups, the tools whose derivatives are used) stay as they are.
- On one of your pipelines: `n` renames it in place, `c` duplicates it (a copy to try something
  on), `x` deletes it (asked first), `e` writes it to a file, `D` copies it into the dataset
  (`code/qsmxt/pipelines/`, shown with a *dataset* tag), and `u` undoes every change since you
  opened it. `i` imports a pipeline file.
- Running with one of your pipelines open keeps its results as a named variant
  (`--variant <name>`, see [Compare pipelines side by side](/QSMxT/how-to/compare-pipelines/)).
  When you have changed the pipeline since its results were made, `F5` asks first, naming up to
  three settings that differ (*My pipeline's results were made with different settings (QSM
  inversion: RTS → TV).*): **Replace results** runs it over them (`--replace`), **Keep both** runs
  it as a new variant, *My pipeline (2)* (the next free number), and **Cancel** runs nothing.

To design or change one pipeline without the rest of the TUI, use
`qsmxt pipelines new --tui` or `qsmxt pipelines edit <name> --tui`: the same Pipeline,
Reconstruction and Methods tabs, finished by Save and exit (F5) rather than Run (see
[Save and reuse pipelines](/QSMxT/how-to/save-pipelines/#design-a-pipeline-in-the-tui)).
Likewise `qsmxt dicom-convert --tui` and `qsmxt nifti-convert --tui` open only a conversion's
tabs (Source, Series or Images, and Subjects & output), finished by Convert and exit (see
[Convert DICOM to BIDS](/QSMxT/how-to/convert-dicom/#check-and-change-it-in-the-tui)). Each of
these exits with status 0 once it has done its job and 3 when you quit without it.

## Sweeps and variants

The Variants tab runs the Reconstruction settings with some of them varied, each combination
kept as a [named variant](/QSMxT/how-to/compare-pipelines/), as
[`qsmxt run --sweep`](/QSMxT/how-to/sweep/) does. The Reconstruction settings are the base: a
variant changes only its axes' settings.

- **Add an axis** with `v` on any Reconstruction setting, or `a` on the Variants tab: tick the
  values of a choice or a switch, or type a number's values separated by commas. The setting's row
  then shows `⟲ 3 values`. `Enter` on an axis edits its values, `x` removes it.
- **Also run** lists every pipeline in three groups (QSMxT's defaults, your custom pipelines
  and the dataset's copies, and the toolbox pipelines): tick one with `Space`, `Enter` or a click
  to run it as a variant of its own. A pipeline the data cannot run is dimmed, with the reason.
  The sweep file, the variant's name and the command line name each pipeline by its id
  (`sti-suite-star`), as `qsmxt pipelines list` shows it.
- **The variants** are listed as they are expanded, on the first selected run's scan (a typical
  scan until one is chosen): each one's name, what it changes from the base (the pipeline it
  runs, or its axis values, first), its estimated peak
  memory and its results (planned, done, or made with other settings). A variant that is left out,
  computes the same as another, or that the scan cannot run is dimmed, with the reason. `Space`
  leaves a variant out or brings it back. `⚑` marks a variant whose settings depart from a rule:
  `!` shows that variant's advice, and *Apply* gives that variant settings of its own (the base is
  not changed). `Enter` shows its methods text and graph on the Methods tab.
- **Save** the sweep with `s` (or `S` to give it another name) to `~/.qsmxt/sweeps/<name>.toml`,
  a [sweep file](/QSMxT/reference/sweep-file/) that `qsmxt run --sweep-file` takes with the same
  base settings.
- **`F5`** shows what the sweep runs first: the number of variants, the peak memory, and how many
  steps the variants share. Its first button runs it, and says when it also skips the variants the
  data cannot run or replaces results made with other settings. Axes alone run as `--sweep`
  flags; a sweep with pipelines also run, variants left out or settings of a variant's own runs
  from its saved file. The command at the bottom shows which.

With no axes, the tab has one field, *Run as variant*: a name keeps the run's results as that
variant. Left empty, a saved pipeline open on the Pipeline tab names it, and otherwise the
results go to `derivatives/qsmxt/`.

## Basic and Advanced settings

The Reconstruction tab starts in **Basic** mode: each section shows the choices most people make
(whether a step runs, its method and variant, inputs you supply, outputs) and hides the
parameters that tune a method, such as iterations, tolerances and weights. The last row of a
section says how many are hidden (`+ 15 advanced settings · A`). Press `A`, or `Enter` on that
row, for **Advanced** mode, which shows every setting; `A` again goes back. QSMxT remembers your
choice.

Basic mode never hides a setting that matters to your run. A setting shows whenever it differs
from QSMxT's default (or, when you chose a pipeline on the Pipeline tab, from that pipeline's
value), has a value that is not allowed, or has a recommendation still open. The mask recipe
shows as one line until you edit it. The command preview and the methods text always cover
every setting.

## Layout

The top row holds the tabs; press a digit (`1`–`6`) or `Tab`/`Shift-Tab` to switch. You can
also press `↑` at the top of a tab to put focus on the tab bar (the current tab turns yellow).
`←`/`→` then move between tabs, and `↓` or `Enter` go into the tab.

The Reconstruction tab holds every setting of the run, in sections listed in a sidebar on its
left and grouped as the run goes: *Preprocessing* (Geometry, Masking, Motion), *QSM* (Compute
QSM, Field map, Background, Inversion, COSMOS/STI, Reference, and the outputs made from χ:
χ-separation and SMWI), *Other outputs* (Magnitude, SWI, Relaxometry, Segmentation) and *Export* (DICOM). It opens on Masking, with focus in the sidebar
(the current section turns yellow): `↑`/`↓` choose a section, and `→` or `Enter` go into its
settings; `←` from any setting (or `↑` from the first) goes back to the sidebar on the same
section, and `↑` from the first section to the tab bar. `[` and `]` switch sections from anywhere on the tab. A mouse click on a section
opens it, and on a group's heading opens the group's first section.

The sidebar lists every section whatever the settings, and marks how each stands: `off` (dimmed)
when its output is not made, such as χ-separation until it is ticked (the QSM heading reads `off`
when QSM is); `–` (dimmed) when the settings skip its stage, such as background removal for an
inversion that takes the total field, which the section then explains; `⚑` when a setting in it
has advice offered as a change, and `ⓘ` for information only (see [Recommendations](/QSMxT/background/recommendations/#in-the-tui)). On a short
terminal the sidebar drops its blank lines, then turns its headings into rules, then scrolls
around the current section (`▲`/`▼`). Narrower than 78 columns, the sections become a strip of
sub-tabs along the top of the panel instead, chosen with `←`/`→`, with `↓` going into them and
`←` from a setting coming back to them. The
Methods tab's two pages, Methods text and Graph, are a sidebar too (a strip when narrow), and the
Pipeline tab's list of pipelines is drawn the same way.

The help for the highlighted setting sits under the settings. From 138 columns wide, it moves to
a column on the right instead, so the settings use the panel's full height; the settings keep
76 columns and the help takes up to 64. Notes in a section wrap to the width they are given.

| Tab | Pages | What is there |
|---|---|---|
| 1 Input | — | Input mode, dataset/output/config paths, include/exclude patterns and the run tree, number of echoes, and the orientation groups: a pattern, or groups given to runs with ←/→ in the run tree (one of them the reference), each run marked with its group |
| 2 Pipeline | — | The pipeline to start from: QSMxT's defaults or an original toolbox's, and what choosing it changes: `Enter` previews the changes and **Apply** makes them (see [Toolbox pipelines](/QSMxT/toolbox-pipelines/#starting-one)). *About*, at the top of the list, says what the toolbox pipelines are |
| 3 Reconstruction | Preprocessing: Geometry · Masking · Motion | Axial resampling and output space, slice-gap check, crop to mask, FFT padding, coil combination (multi-coil data); the mask recipe, custom masks, the magnitude's inhomogeneity correction and the two-pass reliable mask; motion correction and its rigid registration |
| | QSM: Compute QSM · Field map · Background · Inversion · COSMOS/STI · Reference · χ-separation · SMWI | Whether QSM is reconstructed (SMWI turns it back on and χ-separation needs it, unless a QSM is supplied); unwrapping and B0 estimation; background-field removal (inversions of a local field only); the dipole inversion; how an orientation group is reconstructed (without one, where to choose it); the χ reference; the χ-separation method and its parameters; SMWI |
| | Other outputs: Magnitude · SWI · Relaxometry · Segmentation | whether the combined magnitude is published; SWI; T2\*, R2\*, R2 and R2′ maps, the R2′ source and supplied maps; segmentation (SynthSeg or a dseg from derivatives) and per-structure statistics |
| | Export: DICOM | DICOM export: the source DICOM to inherit the study from, and a tick for each map the settings make (all ticked to begin with; a map turned on later is ticked too; `a` ticks them all) |
| 4 Variants | — | A sweep of the Reconstruction settings: axes (a setting and its values), pipelines also run, and the variants they make, each with what it changes, its estimated peak memory and its results. With no axes, the name to keep the run's results under (see [Sweeps and variants](#sweeps-and-variants)) |
| 5 Execution | — | Local or SLURM, each with its own settings; debug logging, force re-run, clean-up; and a button that does what `F5` does |
| 6 Methods | Methods text · Graph | The methods text for the current settings (with a sweep set, `[`/`]` choose the base, the sweep or one variant), under a *Copy methods text* button that copies it to the clipboard (`c`, or `Enter` inside the page). Graph: the pipeline the current settings run, step by step: each step's algorithm and settings, and the steps it reads from and what it reads. Above it, the peak memory the run is estimated to need and the deep-learning models it uses, with their download sizes. It is planned on the first selected run's scan (a typical scan until one is chosen). The *Open graph* button above it (`s`, or `Enter` inside the page) saves it as an SVG drawing and opens it |

Settings appear only where and when they apply: a sub-setting sits indented under the
checkbox or choice it belongs to, and a map another output needs reads as ticked (and says why
when you try to untick it). `↑`/`↓` move, `Space` ticks a checkbox, `Enter` edits a value, `r`
resets the focused setting, `R` the whole section, and `F5` runs. No setting changes with
`←`/`→`: every choice (a method, ROMEO or Laplacian unwrapping, a mask's algorithm, how its
sections combine) shows as a button, `[ medi ▾ ]`, and `Enter` opens its list, with the current
value highlighted; `Enter` chooses, `Esc` closes it with nothing changed. A mask's numbers (BET's
fractional intensity, a refinement step's value) are typed like any other value (`Enter`), and
`+`/`-` nudge them by a step. The help line and the key hints at the bottom say what `Enter` does
("Enter: choose method"). The button at the bottom of the Execution tab runs too, and its label says what will
happen: *Run*, *Dry run*, *Write SLURM scripts* or *Submit SLURM jobs*.

| Key | Where | Does |
|---|---|---|
| `1`–`6`, `Tab`, `Shift-Tab` | anywhere | switch tab |
| `←` `→` | tab bar | previous / next tab |
| `↓`, `Enter` | tab bar | go into the tab |
| `↑` `↓`, `Home` `End` | sidebar (Reconstruction, Methods) | previous / next section, first / last (Reconstruction); `↑` from the first goes up to the tab bar |
| `→`, `Enter` | sidebar | go into the section or page |
| `←` `→` | sub-tab strip (when narrow) | previous / next page |
| `←` | a section's settings, a Methods page | back to the sidebar (or the strip), on the same section |
| `↓`, `Enter` | sub-tab strip | go into the page |
| `↑` | sub-tab strip | go up to the tab bar |
| `[` `]` | any tab with sections or sub-tabs | previous / next one; on the Methods tab with a sweep set, the base, the sweep or a variant |
| `↑` `↓` | settings | move; `↑` from the first setting returns to the sidebar or strip, or to the tab bar on a tab without either |
| `←` `→` | editing a value | move the cursor |
| `Space` | settings | tick a checkbox |
| `Enter` | settings | open a button's list (`[ … ▾ ]`) or edit a value; on the Execution tab's button, run |
| `+` `-` | Reconstruction › Masking | nudge a mask number (fractional intensity, a step's value) |
| `Ctrl+↑` `Ctrl+↓` | Reconstruction › Masking | move a mask step one place up or down; on a mask's input or method (with more than one mask), move the whole mask |
| `i` | Reconstruction › Masking, a mask step | choose a step to insert after it (*+ Add step…* adds one at the end) |
| `d` | Reconstruction › Masking | remove a mask step, or a mask when there is another |
| `r` / `R` | settings | reset the setting / the whole section |
| `a` | Reconstruction › DICOM | tick every map to export |
| `A` | Reconstruction | show every setting (Advanced) or the basic ones (Basic) |
| `P` | settings | go to the Pipeline tab |
| `v` | Reconstruction settings | sweep this setting (an axis on the Variants tab) |
| `a`, `x` | Variants | add an axis; remove the focused axis or untick the focused pipeline |
| `Space` | Variants › Also run | tick or untick a pipeline to run as a variant too |
| `Space`, `!` | Variants › a variant | leave it out or bring it back; its advice |
| `s`, `S` | Variants | save the sweep; save it under another name |
| `↑` `↓`, `Enter` | Pipeline | choose a pipeline; preview its changes, then Apply or Cancel |
| `s` (`Enter` inside the page) | Methods › Graph | save the pipeline as an SVG drawing and open it (the *Open graph* button) |
| `c`, `y` (`Enter` inside the page) | Methods › Methods text | copy the methods text to the clipboard (the *Copy methods text* button) |
| `F5` | anywhere | run |
| `?` | anywhere | show a tip (and turn startup tips on or off) |
| `n` | tab bar | read the announcements |
| `u` | tab bar | update QSMxT, or install another release |
| `q`, `Esc` | anywhere | quit |

Copying goes through the terminal (the OSC 52 escape sequence), so it reaches the clipboard of
the machine you are typing on even when QSMxT runs on a remote server over SSH. Most current
terminals support it (iTerm2, kitty, WezTerm, Alacritty, foot, Windows Terminal; xterm with
`allowWindowOps`). Inside tmux, set `set -g set-clipboard on`. If the clipboard stays empty,
select the text in the Methods tab with the mouse instead, holding Shift (Option in iTerm2) while
you drag, since the TUI uses the mouse itself (see [Mouse](#mouse)).

## Mouse

Everything can also be done with the mouse:

- **Click a tab, a section in the sidebar, or a sub-tab** to switch to it. A group's heading
  in the sidebar opens its first section.
- **Click a setting** to use it: a checkbox ticks, a button (`[ … ▾ ]`) opens its list, and a
  value opens for editing. Any other row, such as *Add section* or the Execution tab's run
  button, is focused by the first click and pressed by the second.
- **Drag a mask step** on the Masking section to move it: press on the step, move to another
  step of the same list (a line shows where it will go) and release. Drag a mask by its
  *Mask N* heading onto another mask's rows to reorder the masks. Pressing and releasing on
  the same step is an ordinary click.
- **In a list** (a method's list, the Pipeline tab's pipelines), the first click highlights an
  entry and the second chooses it.
- **Click the Methods tab's button** (*Copy methods text*, *Open graph*) to press it. A click
  anywhere on a Methods page goes into it.
- **On the Variants tab**, a click ticks a pipeline under *Also run* or a tick box, opens a
  name or an axis for editing, and focuses any other row (adding an axis, a variant), which the
  second click presses. In an axis's pop-up, a click ticks a value.
- **Click a pop-up's button** to press it. A click outside an open pop-up closes it, as `Esc`
  does, and does nothing else.
- **The wheel** scrolls what is under the mouse. Over the methods text or the graph it scrolls
  them wherever focus is, even in the sidebar. Over a section's settings while focus is in the
  sidebar (or the sub-tabs), it scrolls the settings and focus stays where it is. Elsewhere it does
  what `↑`/`↓` do: it moves through the settings and lists, and scrolls the pop-ups that scroll.
  It stays on the page rather than moving up to the sidebar, the sub-tabs or the tabs.

With the mouse in use, most terminals select text only while you hold Shift (Option in iTerm2).
To leave the mouse to the terminal entirely, set `QSMXT_NO_MOUSE=1`.

The Methods › Graph drawing is written to the system's temporary folder. Over SSH, or with no
display, QSMxT does not try to open it and shows where it was written instead, so you can copy
it to your own computer. A run writes the same drawing next to its results (`pipeline.svg`).

The TUI shows the `qsmxt run` command for the current settings as you change them, and every
run saves the settings its pipeline uses to `derivatives/qsmxt/pipeline_config.toml`, which
`--config` (or the Input tab's *Config file*) loads back.
