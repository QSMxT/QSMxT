/**
 * Saved pipelines on the page: the library (`QSMXT_PIPELINES_DIR`, kept in /data/.qsmxt so it is
 * stored with the files), read from its folder as the TUI and `qsmxt pipelines` read it, and
 * changed through `qsmxt pipelines` itself. A Pipelines section (the Datasets tab) lists them with
 *  Load in TUI, Rename, Duplicate, Export, Delete, and Import / Save the TUI's settings; Run pipeline… runs
 * a dataset, or the subjects and runs chosen, with one of them (`--pipeline`), or a built-in, or
 * the TUI's settings, at once.
 */
import type { Call } from "../backend/api.ts";
import { fromPage } from "../protocol/index.ts";
import { askText } from "../app/ui.ts";
import { popupMenu, type MenuEntry } from "./runhead.ts";
import type { QuietResult, ValidateReport } from "./recognise.ts";
import type { Vfs } from "./vfs.ts";

/** Where the page keeps the library (stored with /data). */
export const LIBRARY = "/data/.qsmxt/pipelines";


const quoteArg = (s: string) => (/^[\w./@=+:,-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);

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
  /** The TUI's settings written to `path`; false when they could not be. */
  saveTuiSettings(path: string): Promise<boolean>;
  download(bytes: Uint8Array, name: string): void;
  /** Lists changed: redraw what shows them. */
  changed(): void;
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

/**
 * Run pipeline…: the pipelines to run `bids` (its runs `includes`, or all) with, in sections:
 * the custom ones (the library's, and the dataset's tagged) and New pipeline…, QSMxT's defaults, and the toolbox
 * pipelines this dataset can run (the others dimmed, with why). One goes at once.
 */
export async function runMenu(host: PipelinesHost, anchor: HTMLElement, bids: string, includes: string[], report?: ValidateReport): Promise<void> {
  // While a run writes into the dataset its check is redone, so it has no report for a while: the
  // last one known for it stands in (which toolbox pipelines it can run does not change with a run).
  if (report?.runs?.length) lastReports.set(bids, report);
  else report = lastReports.get(bids) ?? report;
  const problems: string[] = [];
  // Each lookup gives up after a few seconds (a lost connection queues requests until it is back):
  // the menu shows what is known, and says what is missing.
  const saved = (dataset?: string) => withTimeout(savedPipelines(host.call, dataset, true), LOOKUP_MS).catch((e: unknown) => {
    problems.push(`${dataset ? "this dataset's" : "your"} saved pipelines (${e instanceof Error ? e.message : String(e)})`);
    return [] as SavedPipeline[];
  });
  let items: MenuEntry[];
  try {
    const [library, own] = await Promise.all([saved(), saved(bids)]);
    items = runMenuItems(host, bids, includes, library, own, report, problems);
  } catch (error) {
    console.error("Run pipeline… menu", error);
    problems.push(error instanceof Error ? error.message : String(error));
    items = runMenuItems(host, bids, includes, [], [], undefined, problems);
  }
  popupMenu(anchor, items);
  if (problems.length) {
    console.warn("Run pipeline…: could not list", problems);
    host.note(`Run pipeline…: could not list ${problems.join("; ")}.`, "error");
  }
}

/** How long Run pipeline… waits for a lookup before showing the menu without it. */
const LOOKUP_MS = 4000;
/** The last validate report each dataset's Run pipeline… had (by its page path). */
const lastReports = new Map<string, ValidateReport>();

function withTimeout<T>(p: Promise<T>, ms: number): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`no answer from QSMxT within ${ms / 1000} s`)), ms);
    p.then((v) => { clearTimeout(timer); resolve(v); }, (e) => { clearTimeout(timer); reject(e); });
  });
}

/** Run pipeline…'s entries from what is known (a section that failed is skipped, not fatal). */
function runMenuItems(host: PipelinesHost, bids: string, includes: string[], library: SavedPipeline[], own: SavedPipeline[], report: ValidateReport | undefined, problems: string[]): MenuEntry[] {
  const include = includes.length ? ` --include ${includes.map(quoteArg).join(" ")}` : "";
  const run = (pipeline: string[]) => host.command(`qsmxt run ${quoteArg(bids)} ${pipeline.join(" ")}${include}`.replace(/\s+/g, " ").trim());
  const items: MenuEntry[] = [];
  const custom = [...library.map((p) => ({ p, tag: "" })), ...own.map((p) => ({ p, tag: " · this dataset" }))];
  items.push(["Custom pipelines", null]);
  // A pipeline's results are its variant's (derivatives/qsmxt-variants/<its name>), beside the others.
  for (const { p, tag } of custom) items.push([`Run ${p.name}${tag}`, () => run(["--pipeline", quoteArg(p.slug), "--variant"]), { title: p.description }]);
  // As the Pipelines tab's New pipeline…, planned on this dataset.
  items.push(["New pipeline…", () => host.newPipeline(bids),
    { title: "A new pipeline of your own, designed in a TUI tab of its own (planned on this dataset): Save and exit names it and saves it to your library" }]);
  items.push(["Defaults", null], ["Run QSMxT defaults", () => run([])]);
  try {
    const builtIns = new Map<string, { name: string; ok: boolean; reason?: string }>();
    for (const r of report?.runs ?? []) {
      for (const p of r.pipelines ?? []) {
        if (p.name === "QSMxT defaults") continue;
        const was = builtIns.get(p.id);
        builtIns.set(p.id, { name: p.name, ok: p.ok || !!was?.ok, reason: p.ok ? undefined : was?.reason ?? p.reason });
      }
    }
    if (builtIns.size) {
      items.push(["Toolbox pipelines", null]);
      const short = shortNames([...builtIns.values()].map((b) => b.name));
      for (const [id, b] of builtIns) items.push([`Run ${short.get(b.name) ?? b.name}`, () => run(["--pipeline", quoteArg(id), "--variant"]), { disabled: !b.ok, title: b.ok ? b.name : `${b.name}: ${b.reason}` }]);
    }
  } catch (error) {
    console.error("Run pipeline…: toolbox pipelines", error);
    problems.push(`the toolbox pipelines (${error instanceof Error ? error.message : String(error)})`);
  }
  return items;
}
