//! QSMxT's run engine.
//!
//! Pipeline configuration, command generation and methods text for QSMxT, with no file I/O, so it
//! also builds for the browser. Used by both qsmxt (CLI/TUI) and qsmbly (browser WASM). It holds
//! what a scan's headers and sidecar say ([`scan`]), what a run can produce ([`requirements`]),
//! memory estimates, step cache keys and which steps read which ([`graph`]), field mapping's input
//! checks, referencing, what each QSM stage computes ([`stages`]), what a run reports as it goes
//! ([`observe`]), and running one: [`plan::plan`] decides its steps, [`run::run`] runs them against
//! a [`store::StageStore`]. `qsmxt-io` reads and writes the files; it does not re-export this
//! crate, so each name has one owner.
//!
//! The configuration types ([`config`], [`enums`], [`masking`]) are also exported at the root:
//! they are what every front end builds.

/// The qsm-core this crate is built against. Downstream consumers (qsmbly's WASM crate) use
/// algorithms through this re-export rather than depending on qsm-core themselves, so the
/// pipeline configuration and the algorithms always come from a single qsm-core version.
/// qsm-core's `simd`, `onnx` and `parallel` features are forwarded as features of this crate.
pub use qsm_core;

pub mod error;
pub mod bids;
pub mod dicom;
pub mod enums;
pub mod masking;
pub mod regions;
pub mod config;
pub mod migrate;
pub mod normalise;
pub mod command;
pub mod methods;
pub mod bridge;
pub mod motion;
pub mod scan;
pub mod magnitude_grid;
pub mod inputs;
pub mod requirements;
pub mod recommendations;
pub mod advice;
pub mod pipelines;
pub mod compose;
pub mod saved_pipeline;
pub mod sweep;
pub mod memory;
pub mod cache;
pub mod graph;
pub mod plan;
pub mod store;
pub mod items;
pub mod pipeline_graph;
pub mod record;
pub mod dataset;
pub mod run;
pub mod fieldmap;
pub mod referencing;
pub mod observe;
pub mod stages;
pub mod schema;
pub mod profile;
pub mod reference_docs;
pub mod supplied;

pub use config::*;
pub use enums::*;
pub use masking::*;
pub use motion::{MotionCorrectionConfig, MotionReference, RegistrationConfig};
pub use error::{ConfigError, EngineError, Result};
pub use command::generate_command;
pub use normalise::Adjustment;
pub use methods::{generate_methods, methods_structured, Methods};
pub use bridge::{to_pipeline_stages, to_scan_metadata, to_mask_sections, to_mask_ops};
