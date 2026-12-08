//! Requests and replies (PROTOCOL.md §3): `{"id", "method", "params"}` → `{"id", "ok": true,
//! "method", "result"}` or `{"id", "ok": false, "error"}`.

use serde::{Deserialize, Serialize};

use crate::notice::Entry;
use crate::results::*;
use crate::spawn::{Spawn, TerminalSize};
use crate::status::FolderStatus;
use crate::tui::PageMessage;
use crate::{ApiError, DataPath, ServerKind, SettingDiff};

/// Every method, by name (each is a capability).
pub const METHODS: [&str; 30] = [
    "hello", "compose.offers", "status.get", "results.list", "results.get", "results.remove", "variants.list", "variants.rename", "variants.keep", "variants.check",
    "pipelines.list", "pipelines.show", "pipelines.diff", "dataset.inspect", "convert.plan", "convert.save_mapping",
    "process.spawn", "process.stdin", "process.resize", "process.kill", "process.page", "process.list",
    "files.list", "files.stat", "files.mkdir", "files.rename", "files.remove", "root.list_dirs", "root.set", "root.get",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct HelloParams {
    /// The page's protocol ([`crate::PROTOCOL`] it was built with).
    pub protocol: u32,
    /// Who asks (`qsmxt-page`), for the server's log.
    #[serde(default)]
    pub client: String,
    /// What the `changed` notices carry of each file (natively): nothing unless given.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional = nullable))]
    pub inline: Option<crate::notice::Inline>,
}

/// The server, and what it offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Hello {
    pub protocol: u32,
    pub capabilities: Vec<String>,
    pub server: ServerKind,
    /// QSMxT's version.
    pub version: String,
    pub host: String,
    /// The root as the user knows it: its real path natively, `/data` in the browser.
    pub root_label: String,
    pub cpus: u32,
    pub memory_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    /// The access policy (`qsmxt web --policy`), as the server describes it.
    pub policy: serde_json::Value,
    /// Where the page may move its root (natively), if anywhere.
    pub browse: Option<String>,
}

/// A pipeline as `--pipeline` names it, or a pipeline file (`pipeline_config.toml`) under the
/// root.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum PipelineRef {
    Name { name: String },
    File { path: DataPath },
}

/// A request, tagged by `method`, its params in `params`.
// A message is read or written once, not kept: its size does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "method", content = "params")]
pub enum Request {
    #[serde(rename = "hello")]
    Hello(HelloParams),
    #[serde(rename = "status.get")]
    StatusGet { folder: DataPath },
    #[serde(rename = "results.list")]
    ResultsList { dataset: DataPath },
    #[serde(rename = "results.get")]
    ResultsGet {
        folder: DataPath,
        /// Only these runs (all when absent).
        #[serde(default)]
        runs: Option<Vec<String>>,
    },
    /// Remove runs from a results folder: their outputs, workflow folders and records, and the
    /// step-store folders only they used. Refused (`variant_running`) while a run writes it.
    #[serde(rename = "results.remove")]
    ResultsRemove { folder: DataPath, runs: Vec<String> },
    #[serde(rename = "variants.list")]
    VariantsList { dataset: DataPath },
    #[serde(rename = "variants.rename")]
    VariantsRename {
        dataset: DataPath,
        /// Its slug or name.
        variant: String,
        name: String,
        #[serde(default)]
        dry: bool,
        #[serde(default)]
        force: bool,
    },
    #[serde(rename = "variants.keep")]
    VariantsKeep { dataset: DataPath, name: String },
    #[serde(rename = "variants.check")]
    VariantsCheck { run: crate::spawn::RunArgs },
    #[serde(rename = "pipelines.list")]
    PipelinesList {
        #[serde(default)]
        dataset: Option<DataPath>,
    },
    #[serde(rename = "pipelines.show")]
    PipelinesShow {
        pipeline: PipelineRef,
        #[serde(default)]
        dataset: Option<DataPath>,
        /// Plan on this run of the dataset (else a typical scan).
        #[serde(default)]
        run: Option<String>,
    },
    #[serde(rename = "pipelines.diff")]
    PipelinesDiff {
        a: PipelineRef,
        b: PipelineRef,
        #[serde(default)]
        dataset: Option<DataPath>,
    },
    #[serde(rename = "dataset.inspect")]
    DatasetInspect { dataset: DataPath },
    /// The building-block pipelines that can run on existing results, or on a run's inputs alone:
    /// on `sets` (slugs; empty for the dataset as a whole or a run with no results), for `runs`
    /// (run keys; empty for every run), each with its needs and the sets that can give them.
    #[serde(rename = "compose.offers")]
    ComposeOffers {
        dataset: DataPath,
        #[serde(default)]
        sets: Vec<String>,
        #[serde(default)]
        runs: Vec<String>,
    },
    #[serde(rename = "convert.plan")]
    ConvertPlan {
        from: ConvertFrom,
        inputs: Vec<DataPath>,
        target: DataPath,
        /// NIfTI: a mapping to check instead of proposing one (`--mapping`).
        #[serde(default)]
        mapping: Option<serde_json::Value>,
    },
    #[serde(rename = "convert.save_mapping")]
    ConvertSaveMapping { target: DataPath, mapping: serde_json::Value },
    #[serde(rename = "process.spawn")]
    ProcessSpawn {
        spawn: Spawn,
        /// In a terminal of this size (else on pipes).
        #[serde(default)]
        terminal: Option<TerminalSize>,
        /// A page link (the TUI, mask preview and runs have one anyway).
        #[serde(default)]
        link: bool,
    },
    #[serde(rename = "process.stdin")]
    ProcessStdin { proc: u64, data: String },
    #[serde(rename = "process.resize")]
    ProcessResize { proc: u64, size: TerminalSize },
    #[serde(rename = "process.kill")]
    ProcessKill { proc: u64 },
    #[serde(rename = "process.page")]
    ProcessPage { proc: u64, message: PageMessage },
    #[serde(rename = "process.list")]
    ProcessList,
    #[serde(rename = "files.list")]
    FilesList {
        dir: DataPath,
        /// How deep: 1 for the folder's own entries.
        #[serde(default = "one")]
        depth: u8,
        /// What each entry carries besides its name, size and time (nothing when absent).
        #[serde(default)]
        #[cfg_attr(feature = "ts", ts(optional = nullable))]
        inline: Option<crate::notice::Inline>,
    },
    #[serde(rename = "files.stat")]
    FilesStat { path: DataPath },
    #[serde(rename = "files.mkdir")]
    FilesMkdir { path: DataPath },
    #[serde(rename = "files.rename")]
    FilesRename { from: DataPath, to: DataPath },
    #[serde(rename = "files.remove")]
    FilesRemove { path: DataPath },
    /// The folders under a real folder (the root picker): natively only.
    #[serde(rename = "root.list_dirs")]
    RootListDirs { path: String },
    #[serde(rename = "root.set")]
    RootSet { path: String },
    #[serde(rename = "root.get")]
    RootGet,
}

fn one() -> u8 {
    1
}

impl Request {
    /// Its method's name.
    pub fn method(&self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v.get("method").and_then(|m| m.as_str()).map(str::to_string)).unwrap_or_default()
    }
}

/// A request with its id, as sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RequestEnvelope {
    pub id: u64,
    #[serde(flatten)]
    pub request: Request,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Spawned {
    pub proc: u64,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ProcessList {
    /// The processes still running (a page that reconnects keeps their tabs).
    pub procs: Vec<u64>,
    /// The detached runs followed, with their output and events so far.
    pub jobs: serde_json::Value,
    /// What each of `procs` runs (a page finds its TUI again after a reload).
    #[serde(default)]
    pub info: Vec<ProcInfo>,
}

/// One running process: what it runs (`qsmxt`'s arguments as `process.spawn` was given them,
/// page paths; empty for a shell or a detached run) and whether in a terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ProcInfo {
    pub proc: u64,
    pub args: Vec<String>,
    pub terminal: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Listing {
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Saved {
    pub path: DataPath,
}

/// A successful reply's result, tagged by its request's `method`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "method", content = "result")]
pub enum Reply {
    #[serde(rename = "hello")]
    Hello(Hello),
    #[serde(rename = "status.get")]
    StatusGet(FolderStatus),
    #[serde(rename = "results.list")]
    ResultsList(ResultsList),
    #[serde(rename = "results.get")]
    ResultsGet(ResultsDetail),
    #[serde(rename = "results.remove")]
    ResultsRemove(RunsRemoved),
    #[serde(rename = "variants.list")]
    VariantsList(Vec<VariantInfo>),
    #[serde(rename = "variants.rename")]
    VariantsRename(Renamed),
    #[serde(rename = "variants.keep")]
    VariantsKeep(VariantInfo),
    #[serde(rename = "variants.check")]
    VariantsCheck(VariantCheck),
    #[serde(rename = "pipelines.list")]
    PipelinesList(Vec<PipelineSummary>),
    #[serde(rename = "pipelines.show")]
    PipelinesShow(PipelineDetail),
    #[serde(rename = "pipelines.diff")]
    PipelinesDiff(Vec<SettingDiff>),
    #[serde(rename = "dataset.inspect")]
    DatasetInspect(crate::dataset::DatasetReport),
    #[serde(rename = "compose.offers")]
    ComposeOffers(crate::compose::Offers),
    #[serde(rename = "convert.plan")]
    ConvertPlan(ConvertPlan),
    #[serde(rename = "convert.save_mapping")]
    ConvertSaveMapping(Saved),
    #[serde(rename = "process.spawn")]
    ProcessSpawn(Spawned),
    #[serde(rename = "process.stdin")]
    ProcessStdin,
    #[serde(rename = "process.resize")]
    ProcessResize,
    #[serde(rename = "process.kill")]
    ProcessKill,
    #[serde(rename = "process.page")]
    ProcessPage,
    #[serde(rename = "process.list")]
    ProcessList(ProcessList),
    #[serde(rename = "files.list")]
    FilesList(Listing),
    #[serde(rename = "files.stat")]
    FilesStat(Option<Entry>),
    #[serde(rename = "files.mkdir")]
    FilesMkdir,
    #[serde(rename = "files.rename")]
    FilesRename,
    #[serde(rename = "files.remove")]
    FilesRemove,
    #[serde(rename = "root.list_dirs")]
    RootListDirs(serde_json::Value),
    #[serde(rename = "root.set")]
    RootSet(serde_json::Value),
    #[serde(rename = "root.get")]
    RootGet(serde_json::Value),
}

/// A reply, as sent: the result, or the error.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum Response {
    Ok {
        id: u64,
        #[cfg_attr(feature = "ts", ts(type = "true"))]
        ok: bool,
        #[serde(flatten)]
        reply: Reply,
    },
    Err {
        id: u64,
        #[cfg_attr(feature = "ts", ts(type = "false"))]
        ok: bool,
        error: ApiError,
    },
}

impl Response {
    pub fn of(id: u64, result: Result<Reply, ApiError>) -> Response {
        match result {
            Ok(reply) => Response::Ok { id, ok: true, reply },
            Err(error) => Response::Err { id, ok: false, error },
        }
    }
}
