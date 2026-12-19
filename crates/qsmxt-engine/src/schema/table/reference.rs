//! The Reference section's settings.

use super::*;

pub(super) fn defs() -> Vec<Def> {
    vec![
        d("qsm.reference", Reference, "QSM reference", "", Enum(vec![
            o("mean", "mean", "Mean", "Subtract the mean susceptibility over the voxels the map is defined on (recommended)"),
            o("none", "none", "None", "No referencing (raw susceptibility values)"),
            o("region", "region", "Region", "Reference χ to the mean of a SynthSeg region (Reference region). Requires Segmentation"),
        ])).basic().flag("--qsm-reference")
        .gui("What the susceptibility map is referenced to: the value that reads as zero")
        .cli("What the susceptibility map's zero is pinned to: `mean` (the mean over the voxels the map is defined on — the brain mask less the rim background-field removal eroded; the default), `none`, or a SynthSeg region — a structure with both sides merged (`thalamus`), one side (`left-thalamus`), the `ventricles` composite, a raw FreeSurfer id (`4`), or a comma-separated list of any of those. A region requires --do-segmentation (turned on automatically, and logged). An unrecognised name lists the valid ones")
        .parse(P::Text).value_name("SPEC"),
        d("qsm.reference_region", Reference, "Reference region", "The SynthSeg region whose mean susceptibility is zero. Requires Segmentation", Regions).basic().optional().flag("--qsm-reference").parent("qsm.reference")
        .when(|x| x.c.qsm.reference == QsmReference::Region),
        d("qsm.reference_statistic", Reference, "Reference statistic", "", Enum(vec![
            o("mean", "mean", "Mean", "Subtract the region's mean susceptibility (default)"),
            o("median", "median", "Median", "Subtract the region's median susceptibility"),
            o("mixture-csf", "mixture-csf", "Mixture-model CSF", "Subtract the Gaussian mean of UK Biobank's three-component mixture model of the region's susceptibility"),
        ])).flag("--qsm-reference-statistic").parent("qsm.reference")
        .when(|x| x.c.qsm.reference == QsmReference::Region)
        .gui("What a region reference subtracts: the region's mean, median, or UK Biobank's mixture-model CSF value")
        .cli("What a region reference (--qsm-reference <region>) subtracts: `mean` (default), `median`, or `mixture-csf`, the Gaussian mean of UK Biobank's three-component mixture model of the region's susceptibility"),
        d("qsm.reference_erosion_mm", Reference, "Reference region erosion (mm)", "Radius of the sphere the reference region is eroded by before its statistic is measured; 0 erodes nothing", Float).min(0.0).units("mm").flag("--qsm-reference-erosion-mm").parent("qsm.reference")
        .when(|x| x.c.qsm.reference == QsmReference::Region).full("Reference region erosion")
        .gui("Radius of the sphere the reference region is eroded by before its statistic; UK Biobank erodes its ventricles by 1 mm")
        .cli("Erode the reference region (--qsm-reference <region>) by a sphere of this radius in mm on the map's grid before its statistic is measured, as FSL's -kernel sphere r -ero. Default 0 (none); UK Biobank erodes its ventricles by 1 mm"),
    ]
}
