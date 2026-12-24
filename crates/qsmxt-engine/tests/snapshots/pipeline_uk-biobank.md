## Command

qsmxt run <bids_dir> --pipeline uk-biobank

## Config hash

f2c1b3e9c0ac2b5e

## Steps (dry run on a 3-echo 3 T scan: step, state, cache key)

load                     will_run   9408af275e0523d4
scale_phase              skipped    -
inhomog                  will_run   b537e5cae9ec9938
magnitude                will_run   950e1336e9224d91
mask                     will_run   2e965a10dfa9bb49
motion                   skipped    -
segmentation             will_run   f2c3e0b888b62e31
unwrap                   will_run   5cc73511c90f7120
bgremove                 will_run   cd3575258ea8b3f5
invert                   will_run   946663b6b3336fa4
reference                will_run   46b2fc68f11b9d4e
output_space             skipped    -

## Methods

# Methods

QSM processing was performed using qsmxt (Stewart, 2026). Processing followed the UK Biobank v1.5 pipeline. Susceptibility values are in ppm (UK Biobank reports ppb, 1000 times larger). Where available, existing brain masks were sourced from the BIDS derivatives; otherwise they were generated as follows. Inhomogeneity correction (Eckstein et al., 2019) was applied to each echo's magnitude. A brain mask was generated using Otsu thresholding (Otsu, 1979) of the ROMEO phase quality map (computed from phase data and the inhomogeneity-corrected RSS-combined magnitude), followed by dilation, hole-filling, and erosion. Phase was mapped to radians from the scanner's 12-bit range. Uncombined receive coils were combined with UK Biobank's coil combination: MCPC-3D-S with the first two echoes' Hermitian inner product unwrapped by PRELUDE in the supplied brain mask. Phase was converted to ppm with the nominal field strength (MagneticFieldStrength). Phase offset removal was performed using MCPC-3D-S (Eckstein et al., 2018). Phase unwrapping was performed separately for each echo using the Laplacian method (Schofield & Zhu, 2003) with an FFT Poisson solve. The B0 field map was estimated as a weighted average of the unwrapped echo phases. Before and after background field removal, the mask was trimmed of voxels with unreliable phase as in the UK Biobank pipeline (Wang et al., 2022): phase-reliability maps of the first and last echoes (the magnitude of the unit phasor averaged over a 2 mm ball) were thresholded at 0.6 and 0.5 before background removal and at 0.7 and 0.6 after it, then in each slice components smaller than 300 (after: 200) voxels were removed and holes smaller than 50 (after: 30) voxels filled, and enclosed holes were filled. Background field removal was performed using V-SHARP (Wu et al., 2012). The V-SHARP background was estimated on an isotropic grid: the field and mask were cropped to the brain mask's bounding box and resampled trilinearly, and the background field estimated there was interpolated back to the acquired grid, so the local field kept the acquired resolution. Dipole inversion was performed using iLSQR (Li et al., 2015) with zero-padding = 64 mm per side and precision = single. Susceptibility values were referenced to the Gaussian mean of a three-component mixture model of the susceptibility, as UK Biobank measures its CSF reference, in the lateral ventricles (SynthSeg label) eroded by a 1 mm sphere, computed within the reconstruction mask (the brain mask less any rim eroded by background field removal). The brain was parcellated from the GRE magnitude using SynthSeg v1 (Billot et al., 2023), yielding 31 FreeSurfer-labelled structures.

## Note

Outputs the run turned on because other settings need them:

- Segmentation turned on: Reference = lateral-ventricles needs it (the reference region is measured on a SynthSeg segmentation of the magnitude, which is saved with the outputs).

## References

- Stewart, A. (2026). QSMxT. https://github.com/QSMxT/QSMxT
- Eckstein, K., Trattnig, S., Robinson, S.D. (2019). "A Simple Homogeneity Correction for Neuroimaging at 7T." *Proc. ISMRM 27th Annual Meeting*.
- Dymerska, B., et al. (2021). "Phase unwrapping with a rapid opensource minimum spanning tree algorithm (ROMEO)." *Magnetic Resonance in Medicine*, 85(4):2294-2308. https://doi.org/10.1002/mrm.28563
- Otsu, N. (1979). "A Threshold Selection Method from Gray-Level Histograms." *IEEE Transactions on Systems, Man, and Cybernetics*, 9(1):62-66. https://doi.org/10.1109/TSMC.1979.4310076
- Eckstein, K., et al. (2018). "Computationally Efficient Combination of Multi-channel Phase Data From Multi-echo Acquisitions (ASPIRE)." *Magnetic Resonance in Medicine*, 79:2996-3006. https://doi.org/10.1002/mrm.26963
- Schofield, M.A., Zhu, Y. (2003). "Fast phase unwrapping algorithm for interferometric applications." *Optics Letters*, 28(14):1194-1196. https://doi.org/10.1364/OL.28.001194
- Wu, B., et al. (2012). "Whole brain susceptibility mapping using compressed sensing." *Magnetic Resonance in Medicine*, 67(1):137-147. https://doi.org/10.1002/mrm.23000
- Wang, C., et al. (2022). "Phenotypic and genetic associations of quantitative magnetic susceptibility in UK Biobank brain imaging." *Nature Neuroscience*, 25(6):818-831. https://doi.org/10.1038/s41593-022-01074-w
- Li, W., et al. (2015). "A method for estimating and removing streaking artifacts in quantitative susceptibility mapping." *NeuroImage*, 108:111-122. https://doi.org/10.1016/j.neuroimage.2014.12.043
- Billot, B., Greve, D.N., Puonti, O., et al. (2023). "SynthSeg: Segmentation of brain MRI scans of any contrast and resolution without retraining." *Medical Image Analysis*, 86:102789. https://doi.org/10.1016/j.media.2023.102789
