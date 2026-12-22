---
title: Rodent and other non-human data
description: "Preclinical, animal and ex vivo data."
---

QSMxT runs on any gradient-echo data, but several defaults are sized for the human brain in
millimetres.

## What QSMxT does automatically

- The default mask (a threshold of the phase quality) does not assume a human brain.
- The dipole inversion uses your voxel size and field direction, whatever the species.
- `qsmxt dicom-convert` reads Bruker DICOM exports, including ParaVision's Enhanced DICOM: it
  marks the multi-echo gradient echo it can reconstruct QSM from, takes reconstructions that keep
  each coil's image apart into [uncombined coils](/QSMxT/data/uncombined-coils/), and puts
  spin-echo, diffusion and localiser scans, field maps and fitted parameter maps in
  `extra_data/`. A scan reconstructed twice (plainly and with denoising, say) is converted once,
  the first reconstruction; the other is listed with the header that differs and can be
  [chosen instead or as well](/QSMxT/how-to/convert-dicom/#several-reconstructions-of-one-scan).

## What it doesn't do / limits

- **Brain extraction** with BET, HD-BET and MindGrab expects a human brain.
- **Background removal** with V-SHARP (the default) uses kernels sized for human brains, so on
  a small brain it may leave background field behind.
- **Segmentation** (SynthSeg), and so per-structure statistics and a region reference, is
  trained on human brains only.
- **Deep-learning inversions** were trained on human data.
- QSMxT does not scale any of these for you.

## What you can do

- Mask with RS2-Net, made for rodent brains: `--mask-preset rs2-net` (needs a deep-learning
  build). Or with BET, presenting the image at human scale: `--mask-preset bet
  --bet-voxel-scale 10` (10 is usual for mouse).
- Check the background removal: look at the local field (`derivatives/qsmxt/workflow/sub-*/bgremove/*_localfield.nii`) or
  the χ map for smooth shading across the brain. If background remains, try PDF
  (`--bf-algorithm pdf`).
- Use a classical inversion (the default, iLSQR, is one).
- Reference χ to the mean (the default) or supply your own parcellation
  ([Non-BIDS or partial data](/QSMxT/data/non-bids/)).

Mask options are in [Mask recipes](/QSMxT/reference/masking/); background-removal settings
in [Settings](/QSMxT/reference/configuration/).
