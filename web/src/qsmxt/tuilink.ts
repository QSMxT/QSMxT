/**
 * The page's link to a running QSMxT TUI: the page changes the open TUI's settings without
 * restarting it, and the TUI says what it has chosen. QSMxT's side is `crates/qsmxt-tui/src/browser.rs`
 * (branch browser-tui-bridge), whose module header is the full protocol.
 *
 * Page → TUI: `shell.sendToTui(message)` (true when a TUI took it) queues a JSON object on the
 * running process; the TUI takes queued messages each pass of its event loop (`qsmxt.page_command`,
 * at most ~100 ms later) and applies them as if the user had edited the form, then redraws. Keys of
 * one message are applied in this order:
 *
 *   { "set": { "bids_dir": "/data/x", "output_dir": "/data/x-out", "config_file": "/data/c.toml" } }
 *       (null clears a field; setting bids_dir switches the input to BIDS)
 *   { "input_mode": "bids" | "nifti" | "dicom" | "example" }
 *   { "load_config": "/data/pipeline_config.toml" }          the file's settings onto the rows
 *   { "save_config": "/tmp/settings.toml" }                   the rows' settings into the file
 *   { "flags": ["--qsm-algorithm", "rts", "--do-r2starmap"] } qsmxt run's flags onto the rows
 *   { "set_mask": "phase-quality,threshold:otsu,erode:1" }    or [sections], or
 *   { "set_mask": { "sections": [...], "combine": "or" | "and", "refine": ["erode:1"] } }
 *   { "tab": "input" | "pipeline" | "reconstruction" | "variants" | "execution" | "methods" }
 *   { "section": "masking" }                                  a Reconstruction section, focus on its rows
 *   { "run": true }                                           as the TUI's own Run (F5)
 *
 * The TUI's footer says what the page changed; unknown keys are ignored with a note there.
 *
 * The mask viewer (mask/preview.ts) has three more, not echoed in the footer: `viewer` (first:
 * true says the page has a viewer, which puts a Preview mask button on the TUI's Masking section;
 * { live, busy }), and, last, `mask_stats` (what a preview found, shown next to the mask settings)
 * and `mask_error` (shown in the TUI's footer).
 *
 * TUI → page: events through `qsmxt.event`, next to `qsmxt run`'s: `tui_state` (below) whenever
 * it changes and once at the start, `tui_run_started` ({ bids_dir, output_dir, command }) when
 * the TUI hands over to its run, and, once the page has said it has a viewer, `tui_mask` (below)
 * whenever the mask's settings, the Masking section's focus or the viewer's state change.
 */

export interface TuiMessage {
  set?: { bids_dir?: string | null; output_dir?: string | null; config_file?: string | null };
  input_mode?: "bids" | "nifti" | "dicom" | "example";
  load_config?: string;
  save_config?: string;
  flags?: string[];
  /** The Input tab's run filter: exactly these runs (`--include`), or (null) every run. */
  include?: string[] | null;
  set_mask?: string | string[] | { sections?: string[]; combine?: "or" | "and"; refine?: string[] };
  tab?: "input" | "pipeline" | "reconstruction" | "variants" | "execution" | "methods";
  section?: string;
  run?: boolean;
  viewer?: boolean | { live?: boolean; busy?: boolean; preview?: boolean };
  /** The page runs what the TUI starts: the TUI sends tui_run_started with its args, and leaves. */
  page_runs?: boolean;
  /** The page's colour tokens (termstyle.ts), each #rrggbb: the TUI is drawn in them. */
  theme?: import("./termstyle.ts").Tokens;
  mask_stats?: TuiMaskStats;
  mask_error?: string;
  /** A pipeline's settings on the form, as --pipeline names it. */
  load_pipeline?: string;
  /** The page shows the TUI's NIfTI conversion images (tui_preview). */
  previews?: boolean;
  /** Creates a BIDS dataset: the TUI's NIfTI or DICOM mode with these inputs and output. */
  convert?: { from: "nifti" | "dicom"; inputs: string[]; output?: string };
}

/** What a preview found, as the TUI shows it next to the mask settings. */
export interface TuiMaskStats {
  voxels: number;
  volume_ml: number;
  /** Absent for a mask edited by hand. */
  pieces?: number;
  holes?: number;
  /** The threshold the first section's method used (Otsu's computed value). */
  threshold?: number | null;
  /** The `key` of the `tui_mask` previewed. */
  key: string;
  edited?: boolean;
  /** The run the numbers are of. */
  run?: string;
}

/** The TUI's mask settings and the viewer's state (`tui_mask`). */
export interface TuiMask {
  event: "tui_mask";
  /** The Masking section is open. */
  focus: boolean;
  /** Live preview: preview every change. */
  live: boolean;
  /** Bumped by the TUI's Preview mask button: preview now. */
  request: number;
  bids_dir: string;
  config_file: string;
  /** The runs the TUI's selection includes, as `--include`/`--exclude` patterns (null: every run). */
  include?: string[] | null;
  exclude?: string[] | null;
  /** The recipe in `--mask`, `--mask-combine` and `--mask-refine`'s grammar. */
  mask?: string[];
  combine?: "or" | "and";
  refine?: string[];
  /** A fingerprint of the mask's settings and dataset. */
  key?: string;
  /** The whole configuration, which `qsmxt mask preview` takes as `settings`. */
  config?: { masking?: { custom_mask_tool?: string | null; sections?: { generator?: { op?: string; method?: string } }[] } } & Record<string, unknown>;
  /** Why the form builds no configuration. */
  error?: string;
}

export interface TuiState {
  event: "tui_state";
  /** The messages this TUI takes (absent from TUIs before it was added). */
  capabilities?: string[];
  tab: string;
  input_mode: string;
  bids_dir: string;
  output_dir: string;
  config_file: string;
  /** The pipeline the form has open (TUIs with the Pipeline tab's own pipelines). */
  pipeline_open?: { kind: "builtin"; id: string } | { kind: "draft" } | { kind: "saved"; slug: string; name: string; place: "library" | "dataset" } | null;
  /** The untitled draft: what it started from. */
  draft?: { from: string; from_name: string } | null;
}

/** The messages that put a BIDS directory in the TUI and show it there. */
export function chooseIn(dir: string): TuiMessage {
  return { set: { bids_dir: dir }, tab: "input" };
}
