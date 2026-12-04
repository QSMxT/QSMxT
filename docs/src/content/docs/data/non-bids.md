---
title: Non-BIDS or partial data
description: "NIfTI files, missing sidecars, and masks or maps from other tools."
---

QSMxT runs on BIDS datasets. If you have NIfTI files rather than DICOMs, or want to use a mask
or map made by another tool, this page is for you.

## What QSMxT does automatically

- It finds a scan from its phase images, `sub-*/[ses-*/]anat/*_part-phase_*.nii[.gz]`, with
  magnitude beside them as `part-mag` and multiple echoes as `echo-<N>`.
- It reads `EchoTime` and `MagneticFieldStrength` from each image's JSON sidecar, and uses
  `ImagingFrequency`, `Manufacturer` and `SliceThickness` when they are there.
- It uses masks and maps from `derivatives/<TOOL>/` when you ask it to.

## What it doesn't do / limits

- A scan without `EchoTime` or `MagneticFieldStrength` can't be processed.
- A supplied map has to be on the scan's grid. One that isn't is refused (χ, R2, R2′) or
  replaced by one QSMxT makes, with a warning (a mask).

## What you can do

**NIfTI files:** `qsmxt nifti-convert` turns a folder of magnitude and phase images, with or
without sidecars, into a dataset. Look at what it would do first:

```
qsmxt nifti-convert study/nifti study/bids --dry-run
```

It works out each image's part (magnitude or phase), echo, subject and session from its
sidecar, a BIDS-like name, `sub-`/`ses-` folders, words in its name (`mag`, `ph`, `_e2`,
`echo-2`), its header, and, failing those, its values (phase has negative values). Each guess
says where it came from, and guesses that rest on file order alone are listed to check. Phase
stored as scanner integers is fine: QSMxT scales phase to radians when it runs.

Without sidecars it needs the echo times and field strength:

```
qsmxt nifti-convert study/nifti study/bids --echo-times 0.004,0.008,0.012 --field-strength 3
```

To change a guess, save the mapping with `--dry-run --json > mapping.json`, edit it (each
file's `role`, `sub`, `ses`, `acq`, `run`, `echo` and `echo_time_ms`; the `field_strength_t` and
`b0_dir`), and write it with `qsmxt nifti-convert study/bids --mapping mapping.json`. A TSV with
those columns works too. Nothing is written while anything is missing or contradictory (a
duplicate name, echo times that don't rise with the echo number). Then run
`qsmxt validate study/bids`.

To check and change the guesses on a table instead, open them in the TUI:

```
qsmxt nifti-convert --tui study/nifti
qsmxt nifti-convert --tui study/nifti study/bids
```

Its Source tab says what QSMxT found, Images is the table of every image (role, subject,
session, run, echo) with the echo times, field strength and B0 direction, and Subjects & output
has the subject labels and the output directory (if not given: `bids_output` next to the
images). F5 writes the dataset once nothing is missing, then offers to open it in the QSMxT TUI;
`q` quits without writing (exit status 3).

The result is laid out as:

```
study/bids/sub-01/anat/sub-01_acq-nifti_echo-1_part-mag_MEGRE.nii.gz
study/bids/sub-01/anat/sub-01_acq-nifti_echo-1_part-mag_MEGRE.json     ← {"EchoTime": 0.004, "MagneticFieldStrength": 3}
study/bids/sub-01/anat/sub-01_acq-nifti_echo-1_part-phase_MEGRE.nii.gz
…
```

The TUI's **Input mode → NIfTI -> BIDS** does the same from lists of magnitude and phase files.

**Your own mask or maps:** put them in `study/bids/derivatives/<TOOL>/sub-01/anat/` and name
the tool:

| Option | Supplies | File name ends |
|---|---|---|
| `--use-custom-masks <TOOL>` | brain mask | `_mask.nii` |
| `--use-custom-qsm <TOOL>` | χ map, for source separation | `_Chimap.nii` |
| `--use-custom-r2 <TOOL>` | R2 map | `_R2map.nii` |
| `--use-custom-r2prime <TOOL>` | R2′ map | `_R2primemap.nii` |
| `--use-custom-dseg <TOOL>` | parcellation | `_dseg.nii` |

**Single files, no dataset:** each pipeline step is also a command that works on NIfTI files
directly (`qsmxt invert`, `qsmxt bgremove`, …): see [Command line](/QSMxT/reference/cli/).

More: [Input data layout](/QSMxT/reference/inputs/).
