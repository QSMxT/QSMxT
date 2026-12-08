//! Results sets that build on other results sets (QSMxT#697): what a front end can run on existing
//! results (`compose.offers`) and what a set builds on (`Reconstruction::sources`).

use serde::{Deserialize, Serialize};

use crate::DataPath;

/// A results set a need can come from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SourceCandidate {
    pub slug: String,
    pub name: String,
    /// Of the chain the pipeline builds on (the χ chosen, the sets it was built from or built on
    /// it): a set of another chain is chosen only explicitly, and the sheet says so.
    pub same_chain: bool,
}

/// One need of an offered pipeline, with the sets that can give it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct NeedChoice {
    /// Its name in `--from` (`chi`, `segmentation`, `mask`, `r2star`).
    pub need: String,
    /// What a chooser calls it ("χ", "Segmentation").
    pub label: String,
    /// It must come from a set: the pipeline cannot make it.
    pub required: bool,
    /// The pipeline can make it itself: "Compute in this set" (`chosen` = `["compute"]`).
    pub computable: bool,
    /// Several sets can be chosen (analysis over several χ maps).
    pub many: bool,
    pub candidates: Vec<SourceCandidate>,
    /// What computing it in the new set makes, as a phrase ("χ with the default QSM settings"),
    /// when it can: what the sheet says the run will also compute.
    pub computes: Option<String>,
    /// The sets chosen to start with (the selected sets that give it, else the only candidate set),
    /// or `["compute"]` (several or no sets have it, and the pipeline can make it).
    pub chosen: Vec<String>,
}

/// A method of an offered pipeline (χ-separation's), and whether it can run here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct MethodChoice {
    /// The value of the pipeline's method flag (`--chisep r2star-qsm`).
    pub id: String,
    pub label: String,
    pub available: bool,
    pub reason: Option<String>,
    /// The pipeline's needs with this method (each method reads its own maps): what the sheet
    /// shows once it is chosen, in place of [`Offer::needs`].
    pub needs: Vec<NeedChoice>,
}

/// A building-block pipeline a front end can run on existing results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Offer {
    /// Its `--pipeline` id (`segmentation`, `r2star`, `swi`, `smwi`, `chi-separation`, `analysis`).
    pub pipeline: String,
    /// "Segmentation", "χ-separation".
    pub label: String,
    pub available: bool,
    /// Why not, in a sentence, when it is not.
    pub reason: Option<String>,
    pub needs: Vec<NeedChoice>,
    /// The flag that chooses its method (`--chisep`), with its methods; none for a pipeline with one.
    pub method_flag: Option<String>,
    pub methods: Vec<MethodChoice>,
    /// A name to suggest ("Analysis on MEDI toolbox").
    pub suggested_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Offers {
    pub dataset: DataPath,
    pub offers: Vec<Offer>,
}

/// Where a set's source stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    Current,
    /// The source set was re-run with other results after this set was made.
    Stale,
    /// The source set is gone.
    Orphaned,
}

/// A results set another builds on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SourceInfo {
    pub need: String,
    pub slug: String,
    /// Its name, while it is there.
    pub name: Option<String>,
    pub state: SourceState,
    pub detail: Option<String>,
}
