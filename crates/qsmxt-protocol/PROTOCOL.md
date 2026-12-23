# The QSMxT page protocol (version 1)

How the QSMxT web page (`web/`) talks to QSMxT. One message set, defined once in Rust
(`crates/qsmxt-protocol`), implemented once in Rust, with its TypeScript generated into
`web/src/protocol/` (committed; CI fails when it is stale). The page renders what QSMxT answers.
It does not parse QSMxT's internal files (`.pipeline_state.json`, `variant.json`,
`resources.json`, `prov/*`) and does not re-implement QSMxT's rules (status, output kinds, step
names, pipeline names, slugs, error texts).

Status: **v1**, implemented except where §10 says otherwise. A change to the protocol changes
this file in the same PR. The Rust types in `crates/qsmxt-protocol/src/` are the authority on
field names; this file explains them.

---

## 1. Transport

Three carriers, one message set.

| | Native (`qsmxt web`) | Browser only (WASI) |
|---|---|---|
| Requests and replies (§3) | the WebSocket `/api/ws`, answered **in-process** by the server (library calls on a blocking pool, no process per request) | one long-lived `qsmxt serve` process, one JSON object per line on its stdin, replies one per line on its stdout |
| Server push (§4) | the same WebSocket | the page's own process channel: a process's run and TUI events arrive through the host import `event`; the page wraps them as the same notices |
| File bytes | HTTP: `GET/PUT /api/file?path=`, `GET /api/slice` (unchanged) | the page's Vfs |

- A **request** is `{"id": <u64>, "method": "<name>", "params": {…}}`. `params` is omitted
  for a method that takes none (`process.list`, `root.get`); optional params may be omitted or
  `null`. `id` is chosen by the page and echoed in the reply.
- A **reply** is `{"id", "ok": true, "method", "result"}` or `{"id", "ok": false, "error"}`
  (§3.1). `method` in a successful reply makes the result's type self-describing
  (`Reply` is a union tagged by `method`).
- A **notice** (server push, no `id`) is `{"notice": "<kind>", …}` (§4).
- Requests are independent: the server may answer them out of order. Quick terminal traffic
  (`process.stdin`, `process.resize`, `process.page`, `process.kill`) is handled in order.
- Anything else on the WebSocket or `qsmxt serve`'s stdin (no `method`) is answered with an
  `invalid_params` error.
- HTTP endpoints take `path=` as a page path (`/data/…`) today; they will also take a `DataPath`
  (`?p=` root-relative) — additive, announced by the capability `http_data_path`.

## 2. Versioning and handshake

The first request on a connection is `hello`:

```json
{"id": 1, "method": "hello", "params": {"protocol": 1, "client": "qsmxt-page"}}
```

Reply (`Hello`): `protocol` (the server's, `qsmxt_protocol::PROTOCOL`), `capabilities` (string
list), `server` (`"native"` | `"wasi"`), `version` (QSMxT's), `host`, `root_label` (the root as
the user knows it: its real path natively, `/data` in the browser), `cpus`, `memory_bytes`,
`available_bytes`, `free_bytes`, `policy`, `browse` (natively: where the root may move, or null).

- `PROTOCOL` is one integer, bumped only on a breaking change. Additions keep the number and add a
  capability. The page checks `protocol` and uses a feature only when its capability is listed
  (the TUI's own pattern). The page and server ship together (embedded page; `/app/` with its
  wasm), so skew is rare: no negotiation beyond this.
- From that `hello` on, the session gets notices (§4); before it, none.
- Capabilities in v1: each method name (`results.list`, …), plus `run_id` (every run event has a
  `run_id`), `status_file` (§6), `typed_spawn`, `data_path_events` (event paths are `DataPath`s).

## 3. Methods

Every path in params and results is a **`DataPath`** (§5) unless named otherwise.

| Method | Params | Result | Replaces in the page |
|---|---|---|---|
| `hello` | `protocol`, `client` | `Hello` | `/api/hello` |
| `status.get` | `folder` | `FolderStatus` | `folderRunning`, `writingNow`, `setRunningProbe` |
| `results.list` | `dataset` | `ResultsList` | `resultsSources`, `variantName`, `PIPELINE_NAMES`, `reconProgress`, `runResults`, `reconsOf`' kind and counts, `whenRan` |
| `results.get` | `folder`, `runs?` | `ResultsDetail` | `resultsFromDisk`, `datasetFromDisk`, `cachedStep`, `describe()`, `readResources`, `workflowDir`, `SHORT` |
| `results.remove` | `folder`, `runs` | `RunsRemoved` | deleting a run's outputs and `workflow_dir` (records, `variants.tsv` and the step store were left behind); refused with `variant_running` while a run writes the folder |
| `variants.list` | `dataset` | `VariantInfo[]` | reading `variant.json`, `variants.tsv` |
| `variants.rename` | `dataset`, `variant`, `name`, `dry`, `force` | `Renamed` | `qsmxt variants rename --json` |
| `variants.keep` | `dataset`, `name` | `VariantInfo` | `qsmxt variants keep` |
| `variants.check` | `dataset`, `run: RunArgs` | `VariantCheck` | the clash regex, `slugOf`, "Keep both" numbering |
| `pipelines.list` | `dataset?` | `PipelineSummary[]` | `qsmxt pipelines list` text, `PIPELINE_NAMES`, `BUILT_IN` |
| `pipelines.show` | `pipeline`, `dataset?`, `run?` | `PipelineDetail` | `qsmxt pipelines show --json`, `quietShow` |
| `pipelines.diff` | `a`, `b`, `dataset?` | `SettingDiff[]` | `differsOf` |
| `dataset.inspect` | `dataset` | `DatasetReport` | `qsmxt validate --json` |
| `convert.plan` | `from`, `inputs`, `target`, `mapping?` | `ConvertPlan` | `nifti-convert`/`dicom-convert --dry-run --json` |
| `convert.save_mapping` | `target`, `mapping` | `{path}` | PUT of `<target>.mapping.json` with `/data` paths (audit B11) |
| `process.spawn` | `command: Spawn`, `terminal?`, `link?` | `{proc, pid?}` | spawning with an argv |
| `process.stdin` / `resize` / `kill` / `page` | `proc`, … | `{}` | |
| `process.list` | | `{procs, jobs, info}` | `info`: `ProcInfo` per process, `{proc, args, terminal}` (its `qsmxt` arguments as spawned, page paths; empty for a shell or a run), so a page finds its own TUIs again after a reload |
| `files.list` / `stat` / `mkdir` / `rename` / `remove` | `DataPath`s; `files.list`: `dir`, `depth`, `inline?` | entries | (bytes only when `inline` asks, §4.5) |
| `root.list_dirs` / `root.set` | native paths (the folder picker) | | |

Natively every method is answered in-process. On WASI, `qsmxt serve` answers the query methods
(`status.get`, `results.*`, `variants.*`, `pipelines.*`, `dataset.inspect`, `convert.*`) and
`hello`; `process.*` and `files.*` are the page's own there (WasiProcess, the Vfs) and `qsmxt
serve` answers them with `unsupported`.

### 3.1 Errors

`error` is an `ApiError`: `{"code": "<snake_case>", "message": "<a sentence to show>", …data}`.
`message` is for people and may change; **the page branches on `code` only**. Codes and their
data:

| `code` | Data | When |
|---|---|---|
| `invalid_params` | `detail` | the params do not parse or a value is out of range |
| `invalid_path` | `path` | not a `DataPath` (absolute, `..`, empty segment, `\`, NUL) |
| `outside_root` | `path` | resolves (through a symbolic link) outside the root |
| `not_found` | `path` | |
| `not_a_dataset` | `path` | no BIDS runs there (`dataset.inspect` still answers with `problems`) |
| `variant_settings_differ` | `slug`, `name`, `differences: SettingDiff[]`, `next_free: {slug, name}` | the variant holds results made with other settings (`--replace` or keep both) |
| `variant_running` | `slug`, `name` | renaming or replacing a variant a run is writing (`force` overrides where allowed) |
| `variant_exists` | `slug`, `name` | the new name is taken |
| `policy_refused` | `what` | the server's access policy refuses it |
| `busy` | | e.g. `root.set` while runs go in the root |
| `unsupported` | `method` | not served by this server (WASI: `process.*`) |
| `no_such_process` | `proc` | |
| `internal` | | anything else (a bug); `message` says what |

A run refused for one of these reasons ends with `run_finished` carrying the same `ApiError` in
`error_code` (§4.2), so a refusal at plan time is handled the same whether it comes from a
method or from a run.

## 4. Server push (notices)

`Notice`, tagged by `notice`:

| `notice` | Fields | |
|---|---|---|
| `output` | `proc`, `fd` (1/2; a pty is 1), `data` (base64) | process output |
| `run_event` | `proc` (null: a detached run not started by this page), `event: RunEventEnvelope` | §4.2 |
| `tui_event` | `proc`, `event: TuiEvent` | §4.3 |
| `exit` | `proc`, `code` | after the process's last output, events and file changes |
| `changed` | `entries: Entry[]` | the watcher; an `Entry` with `gone` is removed |
| `status` | `folder`, `status: FolderStatus` | a results folder's status changed (§6) |
| `memory` | `proc`, `bytes` | RSS, every second |
| `root` | `root_label` | the root moved; re-query everything |
| `resync` | | notices were dropped (a page that fell behind): re-query `process.list` and what is shown |

Output and memory notices may be dropped for a page that falls behind (then `resync` follows);
the others are never dropped.

### 4.1 `run_id` and folders

Every run event carries `run_id`: the job id `qsmxt web` gives a detached run, the id the page
gives a WASI run (`--run-id`), else one QSMxT makes (`<epoch seconds>-<pid>`). One `qsmxt run`
invocation (a plain run, a sweep, a Slurm worker) is one `run_id`. Every event also carries
`folder`, the invocation's results folder (a sweep's: the variants' container) once it is known,
and every per-run event its own `output_dir` (a sweep's variant folder). The page keys live runs
by `run_id`, and a run's rows by `(output_dir, run)`.

### 4.2 `RunEvent`

`RunEventEnvelope` = `{run_id, time, folder?}` + one `RunEvent` (tagged by `event`). `time` is
seconds since the invocation started. Paths are `DataPath`s on the wire to a v1 page (the server
converts; the `--events` file on disk keeps absolute paths for scripts).

| `event` | Fields |
|---|---|
| `run_plan` | `bids_dir`, `output_dir?`, `derivatives_dir`, `runs: {key, memory_bytes}[]`, `memory_limit_bytes?`, `config_toml`, `num_echoes?`, `force`, `debug`, `clean_intermediates`, `source_dicom?`, `dicom_outputs?`, `accepts`, `variant?` (a dry run with `--events`) |
| `run_started` | `bids_dir`, `output_dir`, `runs` (keys), `subjects`, `memory_bytes` (by run), `plans` (by run: `PlannedStep[]`), `variant?: {slug, name}`, `sweep?: {name, variants: {slug, name, output_dir, plans}[]}` |
| `step_started` | `run`, `step`, `label`, `short`, `algorithm?`, `what`, `output_dir` |
| `step_cached` | `run`, `step`, `label`, `short`, `output_dir`, `outputs: OutputInfo[]`, `seconds_when_computed?` |
| `step_finished` | `run`, `step`, `label`, `short`, `seconds?`, `output_dir` |
| `output` | `OutputInfo` + `run`, `output_dir` |
| `warning`, `error` | `message`, `target` (the envelope's `folder` says which invocation) |
| `run_done` | `run`, `ok`, `seconds`, `error?`, `output_dir` |
| `run_finished` | `ok`, `seconds?`, `runs`, `output_dir`, `methods?` (path of `methods.md`), `error?`, `error_code?: ApiError`, `variant?`, `sweep?` |

`PlannedStep` = `{step, label, short: StepShort, only_when?}`; `StepShort` = `{name, abbrev}`
("Inversion", "Inv"): the page's `SHORT` table moves to `qsmxt_engine::plan::Stage::short`.

`OutputInfo` = `{path, step?, kind: OutputKind, label, units?, published, echo?, coil?}` (`coil`: an
uncombined receive coil's file), `OutputKind` =
`chi | field | magnitude | phase | relaxometry | mask | segmentation | swi | table | report |
other`. The same type in `output` events, `step_cached` and `results.get`, all from
`qsmxt_engine::items` (a file on disk is matched to its item by its BIDS name).

### 4.3 `TuiEvent` and `PageMessage`

The TUI protocol keeps its shape (`qsmxt-tui/src/browser.rs` documents it; the `Change` enum
stays the TUI's internal form). The protocol crate types the wire:

- `TuiEvent` (tagged by `event`): `tui_state`, `tui_run_started`, `tui_cursor`, `tui_mask`,
  `tui_pipelines`, `tui_preview`, with the fields browser.rs documents.
- `PageMessage`: an object of optional keys (`set`, `input_mode`, `load_config`, `save_config`,
  `load_pipeline`, `include`, `flags`, `set_mask`, `tab`, `section`, `run`, `new_pipeline`,
  `save_draft`, `discard_draft`, `convert`, `theme`, `page_runs`, `viewer`, `mask_stats`,
  `mask_error`, `previews`). Paths in it are `DataPath`s for a v1 page; the server resolves them.
- `tui_state.capabilities` stays the list of `PageMessage` keys the TUI takes. A TUI started
  for a task takes fewer: a Design task (`qsmxt pipelines new|edit --tui`) none of `input_mode`,
  `convert`, `include`, `page_runs`, `new_pipeline`, `save_draft`, `discard_draft`; a
  Convert task (`qsmxt dicom-convert --tui`, `qsmxt nifti-convert --tui`) only `theme`, `tab`,
  `run` and `previews`. Every task lists `run` (its F5).
- `tui_state.task` (additive): which TUI it is, `run` (`qsmxt tui`), `design`,
  `convert-dicom` or `convert-nifti`; `tui_state.tabs` (additive): its tabs in order, as `tab`
  names them (`source`, `series`, `images`, `subjects & output` for the Convert tasks). Absent
  from an older TUI: `run`, every tab. A `tab` the task lacks is refused.
- `run` is F5, the task's finish (Run, Save and exit, Convert and exit).
- A task's process exits with status 0 once it has done its job (saved, converted), 3 when it
  was left without (discarded, quit), and 1 on an error.
- A Rust test checks that every `PageMessage` the type can express is parsed by the TUI without
  unknown keys, and that every event the TUI sends parses as a `TuiEvent`.

### 4.5 Inline bytes (`Inline`)

An `Entry` (`files.list`, `changed`) is `{path, kind, size, mtime, gone}`, plus, only when asked:
`data` (base64, the whole file) and `head` (base64). `Inline` = `{max_bytes, nifti_head, sniff}`:
text-like files (`.json`, `.jsonl`, `.tsv`, `.toml`, `.md`, `.txt`, `.mmd`, `.csv`, `.bval`,
`.bvec`) up to `max_bytes` (at most 256 KiB) get `data`; with `nifti_head`, `.nii`/`.nii.gz`
files get their 352-byte header (unpacked) as `head`; with `sniff`, files without a known
extension get their first 136 bytes (DICOM's preamble) as `head`. `files.list` takes `inline`
as a param; `changed` notices carry what `hello`'s `inline` asked for. Absent: nothing inlined.

### 4.4 `Notice` over WASI

The page builds the same `Notice`s from its WASI processes (`run_event` / `tui_event` from the
host import, `exit` from the worker). A WASI process gets `QSMXT_DATA_ROOT=/data` in its
environment, so the events it sends the page carry `DataPath`s, as natively.

## 5. `DataPath`

A path inside the served root: `/`-separated, **relative**, no `.` or `..` segments, no empty
segment, no `\` or NUL. `""` is the root itself. Examples: `multi`,
`multi/derivatives/qsmxt-variants/rts/workflow/sub-1/anat/x.nii.gz`.

- It is the only path type in v1 params, results and notices (the folder picker's `root.*`
  methods aside, which name real folders).
- Validated in one place: `DataPath::new` (Rust) refuses anything else with `invalid_path`.
  Natively `Guard::resolve(&DataPath)` joins it to the root and refuses `outside_root` (the
  longest existing ancestor canonicalised: symbolic links followed). On WASI it is `/data/` + it.
- The page shows it as `/data/<path>` (its display convention, both builds). `DataPath`
  helpers in `web/src/protocol/datapath.ts` (hand-written, small): `toPage`, `fromPage`,
  `join`, `parent`, `name`.
- Natively the page's `/tmp` is the data path `.qsmxt/tmp` (`SCRATCH`, `fromServedPage`): the
  page creates and removes its scratch files by it. Changes there are not announced; the page
  reads a file a process wrote there back with `api/file?path=/tmp/…`.

## 6. Status of a results folder

QSMxT owns "is this running?". Each `qsmxt run` invocation writes
`<results folder>/.qsmxt/runs/<run_id>.json` (`RunStatusFile`), atomically:

- at `run_started` (every run `queued`), on each `step_started` (that run `running`, its step),
  `run_done` (`done` / `failed` with `error`), and `run_finished` (`state` final);
- a **heartbeat** every 10 s while it runs (`heartbeat`, Unix seconds), from a thread of its own.

`RunStatusFile` = `{protocol, run_id, pid, host, process_start?, started, heartbeat, finished?,
state: "running" | "done" | "failed", runs: {<key>: RunState}}`, `RunState` = `{state: "queued"
| "running" | "done" | "failed", step?, label?, seconds?, error?, ended?}` (`ended`: when it
finished, Unix seconds).

`status.get`, `results.list` and the `status` notice resolve these files into a `FolderStatus`
(`qsmxt_io::status::folder_status`, one rule):

- an invocation says `running` and is alive → its runs are `running`/`queued` as it says.
  Alive = same host and its pid is that process (pid and start time); on another host (a Slurm
  node), a heartbeat under 60 s old.
- an invocation says `running` but is not alive → its unfinished runs are `interrupted`.
- a finished run without `ended` (a file from before it) ended when its invocation did (its
  `finished`, else its last heartbeat).
- per run key, the newest invocation that mentions it wins; runs only in `.pipeline_state.json`
  (results made before status files) are `done` when complete, else `interrupted`.
- natively, the server's job registry also counts as alive.

`FolderStatus` = `{folder, state: "running" | "done" | "failed" | "interrupted" | "empty", runs:
{key, kind: "run" | "group", group?, state, step?, label?, seconds?, error?, ended?}[], counts: {done,
failed, running, queued, interrupted, groups}, run_ids: string[] (invocations alive), heartbeat?}`.

**Multi-orientation groups.** A COSMOS or STI map over several runs (`--orientation-group`) has a
`.pipeline_state.json` of its own, under the group's key (the members' shared entities, e.g.
`sub-1_ses-1_MEGRE`). It is listed among `runs` with `kind: "group"` and `group: {method: "cosmos"
| "sti", members: string[]}` (the member runs' keys, the reference orientation first, from the
group's sidecar `Sources`); a run has `kind: "run"` and `group: null`. A group is done once its one
step (`cosmos` / `sti`) is recorded. `counts` counts runs alone (`done`, `failed`, …); `groups` is
how many groups the folder has. A group is never an input: a front end shows it as a group (its
own tile, row and steps), never counts it as a run, and never offers to run, re-run or select it
as one.

Natively the watcher pushes a `status` notice when a status file changes, so the page never
polls and never guesses from file times.

## 7. Query results

`ResultsList` = `{dataset, reconstructions: Reconstruction[]}` (the plain results first, then
variants by slug).

`Reconstruction` = `{folder, slug? (null for the plain results), name (display name: the
variant's, its pipeline's display name when named after one; for plain, "QSMxT defaults" when
its pipeline_config.toml holds QSMxT's defaults, "QSMxT (custom settings)" when a setting differs,
"QSMxT results" before it has one), kind: "unnamed" | "built_in" | "toolbox" | "saved" | "sweep", base_pipeline?,
from_pipeline?, sweep?, axes: {key, value}[], status: FolderStatus, seconds (computing time,
cached steps not counted), started?, finished? (Unix seconds, from provenance), config?
(pipeline_config.toml), methods?: {path, provisional}, created?}`.

`ResultsDetail` = `{reconstruction: Reconstruction, runs: RunDetail[]}`;
`RunDetail` = `{key, kind: "run" | "group", group?: {method, members}, entities: {subject,
session?, acquisition?, reconstruction?, inversion?, run?, suffix}, state, error?, workflow_dir?,
steps: StepDetail[], outputs: OutputInfo[], resources?: Resources, peak_bytes?}` (a group's
`steps` are its own: one `cosmos` or `sti` step, its outputs the group's map, sidecar and, with
analysis, statistics; see §6); `StepDetail` = `{step, label, short, state: "done" |
"cached" | "skipped" | "failed" | "running" | "pending", seconds?, seconds_when_computed?}`;
`Resources` = `resources.json` resolved (a run that shared its process gets its window of the
process's samples): `{interval_s, samples: {t, rss_bytes?, cpu_cores?}[], steps: {name, start,
end}[]}`.

`VariantInfo` = `{slug, name, folder, base_pipeline?, from_pipeline?, sweep?, axes, created,
status: FolderStatus}`. `Renamed` = `{old_slug, old_name, slug, name, moved, dry, updated:
DataPath[], stale_comparisons: DataPath[]}`. `VariantCheck` = `{slug, name, state: "new" | "same"
| "differs", differences: SettingDiff[], next_free: {slug, name}}`.

`PipelineSummary` = `{id, name, kind: "built_in" | "toolbox" | "saved", place?: "library" |
"dataset", description, path?}`. `PipelineDetail` = `qsmxt pipelines show --json`'s document,
typed. `SettingDiff` = `{path, label, from, to}`.

`DatasetReport` = `qsmxt validate --json`'s document, typed (`qsmxt_protocol::dataset`), paths as
`DataPath`s. Each `RunReport` has what a runs table shows, so the page reads no sidecar or
header for it: `echoes`, `echo_times_s`, `field_strength_t`, `b0_direction` (+ `b0_direction_from`,
`obliquity_deg`, `b0_tilt_deg`), `dims`, `voxel_size_mm`, `protocol` (ProtocolName, else
SeriesDescription), `scanner` (Manufacturer + model), `images` (`phase`/`magnitude` per echo; for
uncombined coils the first coil's, and `coils: {coil, phase, magnitude}[]` every coil's),
`mese`, `capabilities`, `bring_your_own`, `pipelines`, `problems`.
`ConvertPlan` = the dry run's document for `from: "nifti" | "dicom"` (paths as `DataPath`).

## 8. Typed `Spawn`

`Spawn`, tagged by `command`:

| `command` | Fields | Runs |
|---|---|---|
| `tui` | `dataset?` | `qsmxt tui [dataset]`, with a page link |
| `run` | `RunArgs` | `qsmxt run …` detached (a job), `--run-id` = its job id |
| `mask_preview` | | `qsmxt mask preview`, pipes, page link |
| `cli` | `argv` (page paths) | the terminal's qsmxt-only shell; only under `--policy open` |
| `shell` | | a login shell; only with `--shell full` |

`RunArgs` = `{dataset, output_dir?, variant?, replace, keep_both, pipeline?, config?, include,
exclude, flags, dry}`. `flags` are `qsmxt run`'s settings flags (no paths: a flag value with `/`
is refused, and so are `--events`, `--output-dir`, `--config`, `--run-id`, `--variant`,
`--include`, `--exclude`: they are fields); every path is a typed field. `keep_both` makes the
server pick the next free name ("Name (2)", `variants.check`'s `next_free`) when the variant
holds other settings; it is not a command-line flag. `terminal?` = `{cols, rows}` runs it in a
pty; `link` asks for a page link. `process.spawn` takes `{spawn: Spawn, terminal, link}`. The
page sends no environment: the server gives every process `QSMXT_PIPELINES_DIR=<root>/.qsmxt/pipelines`
(the root when it starts) and, on pipes, `NO_COLOR=1`. A process with a page link also gets
`QSMXT_DATA_ROOT=<root>`: its run events carry data paths (§4.4), and a TUI task shows its paths under the
root as the page does (`/data/…`), and reads `/data/…` typed into it as the path there.

## 9. Code map

- `crates/qsmxt-protocol`: the types (serde; `ts-rs` behind feature `ts`), `DataPath`, `PROTOCOL`,
  `CAPABILITIES`. No tokio, no file I/O; builds on WASI.
- `qsmxt_io::events`: emits `RunEventEnvelope`s (typed), never `json!`.
- `qsmxt_io::status`: the status files and `folder_status`.
- `qsmxt_io::results`: reconstructions, runs, steps, outputs (classified by BIDS name from
  `Item::meta`), resources.
- `src/commands/api.rs` (the binary): `query(&Ctx, Request) -> Result<Reply, ApiError>`, the
  query methods, shared by `qsmxt web` (in-process, `spawn_blocking`;
  `src/commands/web/v1.rs` routes the rest) and `qsmxt serve` (WASI).
- `web/src/protocol/generated/`: generated by `QSMXT_UPDATE_PROTOCOL=1 cargo test -p
  qsmxt-protocol --features ts` (CI fails when stale); never edited by hand.
  `web/src/protocol/index.ts` (re-exports, `Method`, `ParamsOf<M>`, `ResultOf<M>`, `PROTOCOL`)
  and `datapath.ts` are hand-written.

## 10. Not yet, and what B2 should know

- **Untyped documents.** `convert.plan`'s `plan`, `pipelines.show`'s `graph` and
  `process.list`'s `jobs` are `JsonValue` in v1 (the CLI's documents, with their
  paths made data paths). Typing them is additive (same protocol number).
- **HTTP with data paths** (`?p=`, capability `http_data_path`): not yet; `/api/file` and
  `/api/slice` still take `path=/data/…` (`toPage()`).
- **`files.list`**: `depth: 1` lists a folder, more lists everything under it.
  Prefer `dataset.inspect` for a runs table's facts; use `inline` (§4.5) for what else the page
  reads synchronously (README, `dataset_description.json`).
- **Terminal output** (`output` notices) keeps the server's `/data/…` rewriting.
- **WASI page**: start each `qsmxt` process with `QSMXT_DATA_ROOT=/data` (its events then carry
  data paths) and, for a run, `--run-id <page's id>`; run one `qsmxt serve` and send it v1 lines
  (each reply is one line).
- **Status**: a v1 page gets `status` notices natively; on WASI ask `status.get` / `results.list`
  after a run's events (a status file is written at each step start and run end).
