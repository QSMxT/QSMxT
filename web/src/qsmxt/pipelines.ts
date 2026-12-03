/**
 * Saved pipelines on the page: the library (`QSMXT_PIPELINES_DIR`, kept in /data/.qsmxt so it is
 * stored with the files), read from its folder as the TUI and `qsmxt pipelines` read it, and
 * changed through `qsmxt pipelines` itself. A Pipelines section (the Datasets tab) lists them with
 *  Load in TUI, Rename, Duplicate, Export, Delete, and Import / Save the TUI's settings; Run pipeline… runs
 * a dataset, or the subjects and runs chosen, with one of them (`--pipeline`), or a built-in, or
 * the TUI's settings, at once.
 */
import { ask, askText } from "../app/ui.ts";
import { popupMenu, type MenuEntry } from "./runhead.ts";
import type { QuietResult, ValidateReport } from "./recognise.ts";
import type { Vfs } from "./vfs.ts";

/** Where the page keeps the library (stored with /data). */
export const LIBRARY = "/data/.qsmxt/pipelines";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

const quoteArg = (s: string) => (/^[\w./@=+:,-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);

export interface SavedPipeline {
  slug: string;
  name: string;
  description: string;
  modified: string;
}

/** The library's pipelines, from their files' `[saved_pipeline]` tables. */
export function readLibrary(vfs: Vfs): SavedPipeline[] {
  return readFolder(vfs, LIBRARY);
}

/** The pipelines in folder `dir`. */
function readFolder(vfs: Vfs, dir: string): SavedPipeline[] {
  let entries: [string, unknown][] = [];
  try {
    entries = vfs.list(dir);
  } catch {
    return [];
  }
  const out: SavedPipeline[] = [];
  for (const [file] of entries) {
    if (!file.endsWith(".toml")) continue;
    let text = "";
    try {
      text = new TextDecoder().decode(vfs.readFile(`${dir}/${file}`));
    } catch {
      continue;
    }
    const table = text.match(/^\[saved_pipeline\]\s*\n([\s\S]*?)(?=^\[|$(?![\s\S]))/m)?.[1] ?? "";
    const field = (key: string) => {
      const m = table.match(new RegExp(`^${key}\\s*=\\s*"((?:[^"\\\\]|\\\\.)*)"`, "m"));
      return m ? m[1].replace(/\\"/g, '"').replace(/\\\\/g, "\\") : "";
    };
    const slug = file.replace(/\.toml$/, "");
    out.push({ slug, name: field("name") || slug, description: field("description"), modified: field("modified") });
  }
  return out.sort((a, b) => a.name.localeCompare(b.name));
}

export interface PipelinesHost {
  vfs: Vfs;
  /** `qsmxt <args>` out of sight. */
  quiet(args: string[]): Promise<QuietResult>;
  /** Runs a command line in a job tab of its own. */
  command(line: string): void;
  note(text: string, kind?: "info" | "error"): void;
  /** Hands the TUI a message (starting it if needed). */
  tui(message: Record<string, unknown>): void;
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

/** One pipeline's actions. */
function actions(host: PipelinesHost, p: SavedPipeline): [string, () => void][] {
  return [
    ["Load in TUI", () => host.tui({ load_pipeline: p.slug, tab: "pipeline" })],
    ["Rename…", () => void (async () => {
      const name = await askText(`Rename “${p.name}” to:`, p.name);
      if (name && name !== p.name) await pipelines(host, ["rename", p.slug, name], `Renamed to “${name}”.`);
    })()],
    ["Duplicate…", () => void (async () => {
      const name = await askText(`Copy “${p.name}” as:`, `${p.name} copy`);
      if (name) await pipelines(host, ["copy", p.slug, name], `Copied as “${name}”.`);
    })()],
    ["Export", () => void (async () => {
      const path = `/tmp/qsmxt-import/export-${p.slug}.toml`;
      host.vfs.mkdirp("/tmp/qsmxt-import");
      const r = await host.quiet(["pipelines", "export", p.slug, path]);
      if (r.code !== 0 || !host.vfs.exists(path)) return host.note((r.stderr || "Export failed").trim(), "error");
      host.download(host.vfs.readFile(path).slice(), `${p.slug}.toml`);
    })()],
    ["Delete…", () => void (async () => {
      if (await ask(`Delete “${p.name}” from your pipelines? Results made with it are kept.`, { confirm: "Delete", danger: true })) {
        await pipelines(host, ["rm", p.slug], `Deleted “${p.name}”.`);
      }
    })()],
  ];
}

/** A dataset's own pipelines (its code/qsmxt/pipelines/), as the library's are read. */
export function readDatasetPipelines(vfs: Vfs, bids: string): SavedPipeline[] {
  return readFolder(vfs, `${bids}/code/qsmxt/pipelines`);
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
 * the custom ones (the library's, and the dataset's tagged), QSMxT's defaults, and the toolbox
 * pipelines this dataset can run (the others dimmed, with why). One goes at once.
 */
export function runMenu(host: PipelinesHost, anchor: HTMLElement, bids: string, includes: string[], report?: ValidateReport): void {
  const include = includes.length ? ` --include ${includes.map(quoteArg).join(" ")}` : "";
  const run = (pipeline: string[]) => host.command(`qsmxt run ${quoteArg(bids)} ${pipeline.join(" ")}${include}`.replace(/\s+/g, " ").trim());
  const items: MenuEntry[] = [];
  const custom = [...readLibrary(host.vfs).map((p) => ({ p, tag: "" })), ...readDatasetPipelines(host.vfs, bids).map((p) => ({ p, tag: " · this dataset" }))];
  if (custom.length) {
    items.push(["Custom pipelines", null]);
    // A pipeline's results are its variant's (derivatives/qsmxt-variants/<its name>), beside the others.
    for (const { p, tag } of custom) items.push([`Run ${p.name}${tag}`, () => run(["--pipeline", quoteArg(p.slug), "--variant"]), { title: p.description }]);
  }
  items.push(["Defaults", null], ["Run QSMxT defaults", () => run([])]);
  const builtIns = new Map<string, { name: string; ok: boolean; reason?: string }>();
  for (const r of report?.runs ?? []) {
    for (const p of r.pipelines) {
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
  popupMenu(anchor, items);
}
