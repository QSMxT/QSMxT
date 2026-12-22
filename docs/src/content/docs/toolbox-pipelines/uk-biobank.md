---
title: "UK Biobank"
description: "UK Biobank v1.5's pipeline in QSMxT: qsmxt run --pipeline uk-biobank."
sidebar:
  order: 10
---

<!-- generated:pipeline-page (from QSM.rs's toolbox pipelines and rules: do not edit; regenerate with QSMXT_UPDATE_DOCS=1 cargo test -p qsmxt-engine reference_docs) -->

```sh
qsmxt run study/bids --pipeline uk-biobank
```

In the TUI: the Pipeline tab, **UK Biobank**.

**Based on:** UK Biobank's QSM pipeline v1.5 (UKBiobank_QSM.m) · Wang et al. 2022.

**Parity:** [![parity](https://img.shields.io/endpoint?url=https%3A%2F%2Fqsmxt.github.io%2FQSM-CI%2Fparity%2Fbadges%2Ftoolbox-pipeline-ukb.json)](https://qsmxt.github.io/QSM-CI/parity.html#pair-toolbox-pipeline-ukb) QSM-CI's parity check against the original toolbox, for the latest QSMxT release ([how parity is checked](/QSMxT/toolbox-pipelines/#parity)).

## Use it when

You want results comparable with UK Biobank's released susceptibility maps, from its per-channel SWI data and its T1 brain mask on the SWI grid.

## Steps and settings

Choosing it resets every reconstruction stage to QSMxT's defaults, then sets these. Every other setting keeps [its default](/QSMxT/reference/configuration/).

| Stage | Setting | This pipeline | QSMxT default | Why |
| --- | --- | --- | --- | --- |
| Geometry | Coil combination (`--coil-combination`) | UK Biobank | MCPC-3D-S | UK Biobank combines its receive channels with its own MCPC-3D-S, unwrapping the echoes' inner product with PRELUDE in its brain mask. |
|  | Phase scaling (`--phase-scaling`) | Fixed 12-bit | Observed range | UK Biobank maps the scanner's 12-bit phase range to [-π, π], whatever range a scan's phase reaches. |
|  | Field strength (`--field-strength-source`) | Nominal | Centre frequency | UK Biobank converts to ppm with the nominal field strength the DICOM header gives. |
| Masking | Custom mask (`--use-custom-masks`) | \* | auto | UK Biobank masks with its T1 brain mask brought onto the SWI, which it releases with the scan, not with a mask made from the SWI. |
|  | Supplied mask threshold (`--supplied-mask-threshold`) | At least 0.6 | Above 0.5 | UK Biobank keeps the voxels of its fractional T1 brain mask of at least 0.6. |
| Field map | Phase unwrapping (`--unwrapping-algorithm`) | Laplacian | ROMEO | UK Biobank unwraps each echo with STI Suite's Laplacian unwrapping. |
|  | Laplacian solver (`--laplacian-solver`) | FFT | DCT | UK Biobank's Laplacian unwrapping is FFT-based, with 64 voxels of padding. |
|  | Laplacian field kept outside the mask (`--laplacian-keep-outside`) | on | off | UK Biobank gives V-SHARP the unwrapped field over the whole volume, with MRPhaseUnwrap's own constant, and V-SHARP reads it outside the mask and, at the volume's end slices, does not remove a constant. |
|  | Phase offset removal (`--phase-offset-removal`) | off, for scans with two or more echoes | on | UK Biobank removes phase offsets when it combines the coils, and unwraps the combined echoes with no further offset removal. |
|  | Echo weighting (`--b0-weight-type`) | Assumed decay, for scans with two or more echoes | Phase SNR | UK Biobank weights the echoes by TE·exp(−TE/T2\*) with T2\* = 40 ms. |
| Background | UK Biobank mask trim (`--bf-ukb-mask-trim`) | on | off | UK Biobank trims its mask to voxels with reliable phase, before and after background removal. |
| Inversion | Padding (`--ilsqr-pad-mm`) | 64 mm | 12 mm | UK Biobank pads iLSQR's grid by 64 mm per side. |
|  | Precision (`--ilsqr-precision`) | Single | Double | STI Suite's iLSQR runs its least-squares solves in single precision. |
| Reference | QSM reference (`--qsm-reference`) | Region | Mean | UK Biobank's released susceptibility map is referenced to the CSF in the ventricles. |
|  | Reference region (`--qsm-reference`) | Lateral-ventricles | auto | UK Biobank measures its CSF value in the lateral ventricles. |
|  | Reference statistic (`--qsm-reference-statistic`) | Mixture-model CSF | Mean | UK Biobank's CSF value is the Gaussian mean of a three-component mixture model of the ventricles' susceptibility. |
|  | Reference region erosion (`--qsm-reference-erosion-mm`) | 1 mm | 0 mm | UK Biobank erodes its ventricle mask by a 1 mm sphere before it measures the CSF value. |

## Intentional differences from the original

- **V-SHARP's eroded mask is computed exactly, so it keeps a few isolated voxels inside the brain that STI Suite leaves out.** STI Suite leaves them out through rounding in its single-precision FFTs, which no other FFT matches and which does not depend on the data; on QSM-CI's in-vivo scan it was 4 of about 1.3 million voxels.
- **The CSF reference value is measured in the lateral ventricles of the host's segmentation, on the susceptibility map's own grid.** UK Biobank measures it in a ventricle mask that its T2 FLAIR lesion step makes in T1 space and does not release, so a scan without a usable FLAIR scan would get no reference value; on UK Biobank data the value here came out 3.4 ppb below UK Biobank's on average (0.7-5.0 ppb, lower in every scan checked), so referenced values sit that much higher than UK Biobank's released ones.

## Known gaps

On UK Biobank's own scans (3 mm slices, oblique), V-SHARP's local field differs slightly from STI Suite's, which iLSQR amplifies to about 0.3-0.4 % of the susceptibility map ([QSM.rs#491](https://github.com/astewartau/QSM.rs/issues/491)).

## Citations

- Wang, C., et al. (2022). "Phenotypic and genetic associations of quantitative magnetic susceptibility in UK Biobank brain imaging." *Nature Neuroscience*, 25(6):818-831. https://doi.org/10.1038/s41593-022-01074-w
- Li, W., et al. (2015). "A method for estimating and removing streaking artifacts in quantitative susceptibility mapping." *NeuroImage*, 108:111-122. https://doi.org/10.1016/j.neuroimage.2014.12.043
- Eckstein, K., et al. (2018). "Computationally Efficient Combination of Multi-channel Phase Data From Multi-echo Acquisitions (ASPIRE)." *Magnetic Resonance in Medicine*, 79:2996-3006. https://doi.org/10.1002/mrm.26963
- Stewart, A. (2026). QSMxT. https://github.com/QSMxT/QSMxT
