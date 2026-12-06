pub mod common;
pub mod aggregate;
pub mod bgremove;
pub mod combine;
pub mod dicom;
pub mod example;
pub mod fieldmap;
pub mod homogeneity;
pub mod init;
pub mod invert;
pub mod mask;
pub mod mask_preview;
pub mod news;
pub mod nifti_convert;
pub mod pipelines;
pub mod qsmart;
pub mod recommend;
pub mod serve;
pub mod quality_map;
pub mod r2star;
pub mod r2;
pub mod r2prime;
pub mod separate;
pub mod resample;
pub mod run;
pub mod slurm;
pub mod segment;
pub mod swi;
pub mod t2star;
pub mod tui;
pub mod unwrap;
pub mod update;
pub mod validate;
pub mod compare;
pub mod sweep;
pub mod variants;
pub mod api;
#[cfg(unix)]
pub mod web;
/// `qsmxt web` on Windows: not yet (it needs Unix sockets for its page links, process groups for
/// its runs and Unix signals); the command is there and says so.
#[cfg(windows)]
pub mod web {
    pub fn execute(_args: crate::cli::WebArgs) -> qsmxt_io::Result<()> {
        Err(qsmxt_io::error::QsmxtError::Config(
            "qsmxt web is not available on Windows yet: run it on Linux or macOS (a workstation, a server or              a cluster node) and open its page from here through an SSH tunnel, or use the browser QSMxT"
                .into(),
        ))
    }
}

#[cfg(test)]
mod integration_tests;
/// Tests for the multi-orientation commands (`invert cosmos`, `invert sti`).
///
/// That COSMOS and STI recover a phantom is QSM.rs's to test (`cosmos::tests::
/// recovers_chi_from_simulated_orientations`, `sti::tests::recovers_tensor_from_simulated_orientations`).
/// These check what the commands hand qsm-core: every orientation's field with its own B0
/// direction, in order, and the mask. A command that dropped an orientation, or paired a field
/// with another's direction, would not match qsm-core given the same inputs.
#[cfg(test)]
mod multiorient_tests;
