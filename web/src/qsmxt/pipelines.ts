/**
 * Saved pipelines on the page: the library (`QSMXT_PIPELINES_DIR`, kept in /data/.qsmxt so it is
 * stored with the files), read from its folder as the TUI and `qsmxt pipelines` read it, and
 * changed through `qsmxt pipelines` itself. A Pipelines section (the Datasets tab) lists them with
 *  Load in TUI, Rename, Duplicate, Export, Delete, and Import / Save the TUI's settings. The Run
 * modal (runmodal.ts) runs a dataset, or the subjects and runs chosen, with one of them.
 */
import type { Call } from "../backend/api.ts";
import { fromPage } from "../protocol/index.ts";
import { askText } from "../app/ui.ts";
import type { QuietResult } from "./recognise.ts";
import type { RunTarget } from "./runmodal.ts";
import type { Vfs } from "./vfs.ts";

/** Where the page keeps the library (stored with /data). */
export const LIBRARY = "/data/.qsmxt/pipelines";


export interface SavedPipeline {
  slug: string;
  name: string;
  description: string;
}

/**
 * The saved pipelines (`pipelines.list`): the library's, or (`bids`) a dataset's own (its
 * code/qsmxt/pipelines/), as QSMxT reads them.
 */
export async function savedPipelines(call: Call, bids?: string, throwing = false): Promise<SavedPipeline[]> {
  const asked = call("pipelines.list", { dataset: bids ? fromPage(bids) : null });
  const all = throwing ? await asked : await asked.catch(() => []);
  return all
    .filter((p) => p.kind === "saved" && (p.place ?? "library") === (bids ? "dataset" : "library"))
    .map((p) => ({ slug: p.id, name: p.name, description: p.description }))
    .sort((x, y) => x.name.localeCompare(y.name));
}

export interface PipelinesHost {
  vfs: Vfs;
  /** `qsmxt <args>` out of sight. */
  quiet(args: string[]): Promise<QuietResult>;
  /** A protocol v1 request (`pipelines.list`). */
  call: Call;
  /** Runs a command line in a job tab of its own. */
  command(line: string): void;
  note(text: string, kind?: "info" | "error"): void;
  /** Hands the TUI a message (starting it if needed). */
  tui(message: Record<string, unknown>): void;
  /** New pipeline…: `qsmxt pipelines new --tui` in a tab of its own (`bids`: planned on that dataset). */
  newPipeline(bids?: string): void;
  /** A saved pipeline's Edit: `qsmxt pipelines edit <arg> --tui` in a tab of its own. */
  editPipeline(arg: string, name: string, bids?: string): void;
  /** The TUI's settings written to `path`, read back; undefined when they could not be. */
  saveTuiSettings(path: string): Promise<Uint8Array | undefined>;
  /** A file a `qsmxt` process has just written, read back (`readBack`); undefined when there is none. */
  readBack(path: string): Promise<Uint8Array | undefined>;
  download(bytes: Uint8Array, name: string): void;
  /** Lists changed: redraw what shows them. */
  changed(): void;
  /** The Run modal (runmodal.ts) on these runs or results sets. */
  run(target: RunTarget): void;
}

/** `qsmxt pipelines <args>`, saying what went wrong; whether it worked. */
async function pipelines(host: PipelinesHost, args: string[], done: string): Promise<boolean> {
  const r = await host.quiet(["pipelines", ...args]);
  if (r.code !== 0) {
    host.note((r.stderr || r.stdout).trim().split("\n").pop() || `qsmxt pipelines ${args[0]} failed`, "error");
    return false;
  }
  host.note(done, "info");
  host.changed();
  return true;
}

/** Adds a pipeline file to the library, asking for a name when the file has none. */
export async function importPipeline(host: PipelinesHost, file: File): Promise<void> {
  const path = `/tmp/qsmxt-import/${file.name.replace(/[^\w.-]/g, "_")}`;
  host.vfs.mkdirp("/tmp/qsmxt-import");
  host.vfs.writeFile(path, new Uint8Array(await file.arrayBuffer()));
  const named = /^\[saved_pipeline\][\s\S]*?^name\s*=/m.test(new TextDecoder().decode(host.vfs.readFile(path)));
  const name = named ? undefined : await askText("This settings file has no pipeline name. Save it as:", file.name.replace(/\.toml$/, "").replace(/[_-]+/g, " "));
  if (!named && !name) return;
  await pipelines(host, ["import", path, ...(name ? ["--name", name] : [])], `Added ${name ?? file.name} to your pipelines.`);
}

/** The TUI's settings saved in the library under a name asked for. */
export async function saveTuiAsPipeline(host: PipelinesHost): Promise<void> {
  const name = await askText("Save the TUI's settings as a pipeline named:", "");
  if (!name) return;
  const path = `/tmp/qsmxt-import/tui-${Date.now().toString(36)}.toml`;
  host.vfs.mkdirp("/tmp/qsmxt-import");
  if (!(await host.saveTuiSettings(path))) return host.note("The TUI did not write its settings.", "error");
  await pipelines(host, ["import", path, "--name", name], `Saved “${name}” to your pipelines.`);
}


/**
 * Short names for pipelines listed together: where several share the part before " · " (the
 * toolbox), that part is shortened ("χ-separation toolbox · iLSQR" → "χ-separation · iLSQR") so
 * what tells them apart stays visible. The full name goes in the tooltip.
 */
export function shortNames(names: string[]): Map<string, string> {
  const head = (n: string) => (n.includes(" · ") ? n.slice(0, n.indexOf(" · ")) : undefined);
  const counts = new Map<string, number>();
  for (const n of names) {
    const h = head(n);
    if (h) counts.set(h, (counts.get(h) ?? 0) + 1);
  }
  return new Map(names.map((n) => {
    const h = head(n);
    if (!h || (counts.get(h) ?? 0) < 2) return [n, n];
    return [n, `${h.replace(/\s+toolbox$/i, "")}${n.slice(h.length)}`];
  }));
}
