//! The choices around QSM.rs's stages that a host makes (coil combination, phase scaling, field
//! strength, the supplied mask's threshold, a region reference's statistic), mirrored from
//! qsm-core's config.

use serde::{Deserialize, Serialize};
use std::fmt;

mirror_enum! {
    /// The statistic of the reference region a `region` reference subtracts (qsm-core
    /// `RegionStatistic`).
    #[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
    pub enum ReferenceStatistic: qsm_core::pipeline::RegionStatistic, id {
        #[default]
        Mean => "mean" = Mean,
        Median => "median" = Median,
        MixtureCsf => "mixture-csf" = MixtureCsf,
    }
}

mirror_enum! {
    /// How uncombined receive coils are combined (qsm-core `CoilCombination`).
    #[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
    pub enum CoilCombination: qsm_core::pipeline::CoilCombination, id {
        #[default]
        Mcpc3ds => "mcpc3ds" = Mcpc3ds,
        Ukb => "ukb" = Ukb,
    }
}

mirror_enum! {
    /// How stored phase is brought into radians (qsm-core `PhaseScaling`).
    #[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
    pub enum PhaseScaling: qsm_core::pipeline::PhaseScaling, id {
        #[default]
        Observed => "observed" = Observed,
        Fixed12Bit => "fixed-12-bit" = Fixed12Bit,
    }
}

mirror_enum! {
    /// Where the field strength phase is converted to ppm with comes from (qsm-core
    /// `FieldStrengthSource`).
    #[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
    pub enum FieldStrengthSource: qsm_core::pipeline::FieldStrengthSource, id {
        #[default]
        CentreFrequency => "centre-frequency" = CentreFrequency,
        Nominal => "nominal" = Nominal,
    }
}

mirror_enum! {
    /// How a supplied brain mask is made binary (qsm-core `SuppliedMaskThreshold`).
    #[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
    pub enum SuppliedMaskThreshold: qsm_core::pipeline::SuppliedMaskThreshold, id {
        #[default]
        Above0_5 => "above-0.5" = Above0_5,
        AtLeast0_6 => "at-least-0.6" = AtLeast0_6,
    }
}
