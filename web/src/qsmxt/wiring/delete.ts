/**
 * Deleting data: a dataset, a results folder or an image folder (a linked folder is unlinked), or
 * one run's results, asking first with their size, and stopping what uses them.
 */
import { formatSize } from "../../app/files.ts";
import { ask, askChoice, toast } from "../../app/ui.ts";
import { ApiFailure } from "../../backend/api.ts";
import { fromPage, toPage } from "../../protocol/index.ts";
import { datasetOf, inVariantsOwn, variantOf } from "../datamodel.ts";
import { MASK_PANEL } from "./mask.ts";
import { errorText, type Page } from "./page.ts";

export type Deleting = ReturnType<typeof createDelete>;

export function createDelete(page: Page) {
  const { vfs, dock, backend, app } = page;
  /** The bytes under `path` (from the files' sizes; nothing is read). */
  function bytesUnder(path: string): number {
    let bytes = 0;
    try {
      for (const [, node] of vfs.walk(path)) bytes += node.size;
    } catch {}
    return bytes;
  }

  /**
   * Whether nothing uses `path` now (the TUI on it, the terminal's command or a job naming it):
   * when something does, asks whether to stop it first (Stop and delete), and stops it.
   */
  async function stopUsersOf(path: string, inside: (p: string | undefined) => boolean, name: string, verb: string): Promise<boolean> {
    const tui = page.shell.tuiRunning && inside(page.tui.state?.bids_dir);
    const terminalCommand = page.shell.busy && !page.shell.tuiRunning && page.shell.current.includes(path);
    const jobsOn = page.jobs.active.filter((j) => j.line.includes(path));
    const users = [...(tui ? ["the TUI"] : []), ...(terminalCommand ? ["the terminal's command"] : []), ...jobsOn.map((j) => `"${j.title}"`)];
    if (!users.length) return true;
    const go = await askChoice(`${name} is in use by ${users.join(", ")}.`, [{ label: `Stop and ${verb}`, value: "stop" as const, danger: true }], "Cancel");
    if (go !== "stop") return false;
    if (tui || terminalCommand) page.shell.stop();
    for (const j of jobsOn) page.jobs.end(j.id);
    // Until they have ended (a few seconds at most).
    const until = performance.now() + 5000;
    while (performance.now() < until && ((tui || terminalCommand) && page.shell.busy || page.jobs.active.some((j) => jobsOn.some((x) => x.id === j.id)))) {
      await new Promise((r) => setTimeout(r, 100));
    }
    return true;
  }

  /** "Delete this run's results…": QSMxT removes run `run` from results folder `deriv`
   * (`results.remove`: its outputs, workflow folder, records and counts, then the step store's
   * unused steps), asked first with their size. */
  async function deleteRunResults(deriv: string, run: string): Promise<void> {
    // What QSMxT says the run made there (its outputs) and its workflow folder: the size asked about.
    const detail = await backend.call("results.get", { folder: fromPage(deriv), runs: [run] }).catch(() => undefined);
    const mine = detail?.runs.find((r) => r.key === run);
    if (!mine) return toast(`No results of ${run.replace(/_/g, " · ")} to delete.`, "info");
    const files = new Set<string>(mine.outputs.filter((o) => o.published).map((o) => toPage(o.path)));
    let bytes = 0;
    for (const f of files) bytes += (vfs.lookup(f) as { size?: number } | undefined)?.size ?? 0;
    if (mine.workflow_dir) bytes += bytesUnder(toPage(mine.workflow_dir));
    const label = run.replace(/_/g, " · ");
    if (!await stopUsersOf(deriv, (p) => !!p && (deriv.startsWith(`${p}/`) || p === deriv), label, "delete")) return;
    if (!await ask(`Delete the results of ${label} (${formatSize(bytes)})? Its other runs' results stay.`, { confirm: "Delete", danger: true })) return;
    try {
      await backend.call("results.remove", { folder: fromPage(deriv), runs: [run] });
    } catch (error) {
      const running = error instanceof ApiFailure && error.code === "variant_running";
      return toast(running ? `A run is writing these results: stop it first, then delete ${label}'s.` : `Could not delete ${label}'s results: ${errorText(error)}`);
    }
    app.refresh(datasetOf(deriv));
    await page.files.explorer.refresh();
    page.recogniser.scan();
    page.datasetsSoon();
    void page.storage.showStoreUse();
    toast(`Deleted the results of ${label}.`, "info");
  }

  /**
   * Delete… on a dataset, a results folder or a DICOM or NIfTI folder: asks first, with what goes
   * and its size. Deleting a dataset takes its results too. A folder linked from this computer is
   * only removed from QSMxT (unlinked): its files there stay. Refused while a command or the TUI
   * uses it.
   */
  async function deleteData(path: string): Promise<void> {
    // QSMxT's own folders beside the variants (the shared step store): never removed by the page.
    if (inVariantsOwn(path)) return refuseVariantsOwn(path);
    // A variant: removed by QSMxT (its index, and the shared steps only it used).
    const slug = variantOf(path);
    if (slug) return deleteVariant(path, slug);
    const inside = (p: string | undefined) => !!p && (p === path || p.startsWith(`${path}/`) || path.startsWith(`${p}/`));
    const name = path.replace(/^\/data\/?/, "");
    if (!await stopUsersOf(path, inside, name, "delete")) return;
    const found = page.recogniser.found.get(path);
    const linkedName = page.storage.linked.list().find((f) => path === `/data/${f.name}`)?.name;
    const inLinked = page.storage.linked.list().find((f) => path.startsWith(`/data/${f.name}/`))?.name;
    const size = formatSize(bytesUnder(path));
    let what = `${name} (${size})`;
    if (found?.kind === "bids") {
      const subjects = found.report?.subjects?.length ?? new Set(found.report?.runs.map((r) => r.key.match(/sub-([^_]+)/)?.[1])).size;
      const results = [...page.recogniser.found.values()].filter((f) => f.kind === "results" && f.path.startsWith(`${path}/`));
      const resultsSize = results.reduce((sum, r) => sum + bytesUnder(r.path), 0);
      what = `${name} (${subjects ? `${subjects} subject${subjects === 1 ? "" : "s"}, ` : ""}${size})`;
      if (resultsSize) what += `, including its QSMxT results (${formatSize(resultsSize)})`;
    } else if (found?.kind === "results") {
      what = `the QSMxT results in ${name} (${size})`;
    }
    const message = linkedName
      ? `Remove ${what} from QSMbly? The folder on this computer is not touched; link it again to work in it.`
      : backend.host ? `Delete ${what} from ${path.replace(/^\/data/, backend.root)} on ${backend.host}? This can't be undone.`
      : `Delete ${what}? This removes it from this browser's storage.${inLinked ? ` The files in ${inLinked} on this computer stay.` : ""}`;
    if (!await ask(message, { confirm: linkedName ? "Remove from QSMbly" : "Delete", danger: true })) return;
    if (linkedName) await page.storage.linked.unlink(linkedName);
    for (const id of dock.ids()) {
      const rest = id.replace(/^(results|run|grid|dataset):/, "");
      if (rest === path || rest.startsWith(`${path}/`) || (id === MASK_PANEL && inside(page.tui.state?.bids_dir))) dock.close(id);
    }
    // A dataset's own TUI on it ends too.
    page.tui.endUnder(path);
    try {
      vfs.remove(path);
    } catch (error) {
      return toast(`Could not delete ${name}: ${error instanceof Error ? error.message : String(error)}`);
    }
    await page.files.explorer.refresh();
    page.recogniser.scan();
    page.datasetsSoon();
    void page.storage.showStoreUse();
    toast(linkedName ? `Removed ${name} from QSMxT.` : `Deleted ${name}.`, "info");
  }
  /** Deleting QSMxT's shared step store (or its sweeps, comparisons) by hand: refused, saying why. */
  function refuseVariantsOwn(path: string): void {
    const name = path.replace(/^\/data\/?/, "");
    toast(`${name} is QSMxT's own, shared by the variants: it is cleaned up when a variant is deleted (or with qsmxt variants gc), never by hand.`, "info");
  }

  /**
   * Delete… on a variant's results: `qsmxt variants rm`, which removes its folder, its line in
   * variants.tsv and the shared steps only it used. Asked first, with its size.
   */
  async function deleteVariant(path: string, slug: string): Promise<void> {
    const bids = datasetOf(path);
    const name = path.replace(/^\/data\/?/, "");
    const inside = (p: string | undefined) => !!p && (p === path || p.startsWith(`${path}/`) || path.startsWith(`${p}/`));
    if (!await stopUsersOf(path, inside, name, "delete")) return;
    if (app.writing(path)) return toast(`${slug} is being written by a run: stop it first.`, "info");
    if (!await ask(`Delete the variant ${slug} (${formatSize(bytesUnder(path))})? QSMxT removes its results and the shared steps only it used. This can't be undone.`, { confirm: "Delete", danger: true })) return;
    for (const id of dock.ids()) {
      const rest = id.replace(/^(results|run|grid):/, "");
      if (rest === path || rest.startsWith(`${path}/`)) dock.close(id);
    }
    const done = await page.checks.quiet(["variants", "rm", bids, slug]);
    if (done.code !== 0) return toast(`Could not delete ${slug}: ${(done.stderr || done.stdout).trim().split("\n").pop() ?? `exit ${done.code}`}`);
    app.refresh(bids);
    await page.files.explorer.refresh();
    page.recogniser.scan();
    page.datasetsSoon();
    void page.storage.showStoreUse();
    toast(`Deleted the variant ${slug}.`, "info");
  }

  return { stopUsersOf, deleteRunResults, deleteData, refuseVariantsOwn };
}
