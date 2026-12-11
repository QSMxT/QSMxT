/** The Dataset tab's menus: a run's right-click menu, a reconstruction's menu, and renaming a reconstruction. */
import { ask, askText } from "../../../app/ui.ts";
import { quote } from "../../guide.ts";
import { lineOf } from "../../split.ts";
import { type Recon } from "../../recon.ts";
import { popupMenu, type MenuEntry } from "../../runhead.ts";
import { variantOf } from "../../datamodel.ts";
import { chiMap, runStatus } from "../../../model/types.ts";
import { fromPage, toPage, type Renamed } from "../../../protocol/index.ts";
import { ApiFailure } from "../../../backend/api.ts";
import type { RunView } from "./view.ts";
import { NIFTI } from "./shared.ts";
import { isStale } from "../../compose.ts";

/**
 * A run's right-click menu (a table row or a tile): on the selected runs when it is one
 * of them ("on N runs"), else on it alone.
 */
export function runContext(v: RunView, run: string, anchor: HTMLElement, at?: MouseEvent): void {
  const h = v.host;
  const s = v.state;
  const st = v.activeState();
  const deriv = v.activeSource ?? st.outputDir;
  // A multi-orientation group: open it, its runs, copy its key, download. It is never run, re-run
  // or masked on its own (its members are), nor taken into the runs' selection.
  if (v.isGroup(run)) {
    const g = st.groups?.[run] ?? s.groups?.[run];
    const items: MenuEntry[] = [["Open", () => v.openDetail(run)]];
    const members = (g?.members ?? []).filter((m) => s.runs.includes(m));
    if (members.length && v.table) items.push([`Select its ${members.length} runs`, () => v.table?.selectMany(members)]);
    items.push(["Copy group key", () => void navigator.clipboard?.writeText(run).then(() => h.note?.("Group key copied"), () => h.note?.("Could not copy"))]);
    if (st.steps.some((x) => x.run === run) && h.downloadRun) items.push(["Download results", () => h.downloadRun?.({ ...st, outputDir: deriv }, run)]);
    return popupMenu(anchor, items, at);
  }
  const chosen = v.tableChosen;
  // The selection when the run is in it (a right-click selects a run outside it first), else the run.
  const set = chosen.length > 1 && chosen.includes(run) ? chosen : [run];
  const n = set.length;
  const on = n > 1 ? ` on ${n} runs` : "";
  const hasResults = (r: string) => st.steps.some((x) => x.run === r);
  const withResults = set.filter(hasResults);
  const noResults = "No results yet: Run… makes them";
  // The same items in the same order on every run; those that need results greyed until it has them.
  const items: MenuEntry[] = [];
  items.push([n > 1 ? `Open ${n} side by side` : "Open", () => v.openRuns(set)]);
  // The set shown, when it is a named one (the plain results are not a source): what builds on it.
  const recon = withResults.length ? v.recons().find((r) => r.deriv === deriv) : undefined;
  const slug = recon?.info?.slug;
  if (h.runOn) items.push([`Run…${on}`, () => h.runOn?.({ bids: s.bidsDir, runs: set, ...(slug ? { sets: [slug], setNames: [] } : {}) })]);
  if (h.tuiOn) items.push([`Open in TUI${on}`, () => h.tuiOn?.(s.bidsDir, set)]);
  if (n === 1) {
    const magnitude = v.inputsOf(run).filter((o) => o.label === "Magnitude (input)").pop();
    const chi = chiMap(st, run);
    items.push(["View inputs", () => { if (!magnitude) return; v.openDetail(run); v.show(magnitude); }, magnitude ? undefined : { disabled: true, title: "No input images found for this run" }]);
    items.push(["View results", () => { if (!chi) return; v.openDetail(run); v.show(chi); }, chi ? undefined : { disabled: true, title: noResults }]);
    items.push(["Compare inputs & outputs", () => v.showInOut(run), magnitude || chi ? { title: "This run's magnitude, phase, field and χ side by side, crosshairs linked" } : { disabled: true, title: "No images for this run yet" }]);
    if (h.tuneMask) {
      const mask = st.outputs.find((o) => o.run === run && o.kind === "mask" && o.step === "mask" && NIFTI.test(o.path));
      if (mask) {
        items.push(["Preview mask", () => {
          // The run's image with its brain mask over it.
          v.openDetail(run);
          if (v.base?.run === run) v.toggleMask(mask, true);
          else v.show(mask);
        }]);
      } else {
        // No mask yet: the Mask preview makes one from the run's inputs (`qsmxt mask preview`), with
        // the TUI's Masking section beside it to tune.
        items.push(["Preview mask", () => h.tuneMask?.(st, run), v.inputsOf(run).length
          ? { title: "Make this run's brain mask from its inputs in the Mask preview, with the masking settings beside it to tune" }
          : { disabled: true, title: "No input images found for this run" }]);
      }
      items.push(["Tune mask", () => h.tuneMask?.(st, run), mask ? undefined : { disabled: true, title: "No mask yet: Preview mask makes one from the inputs" }]);
    }
  }
  const failed = set.filter((r) => runStatus(st, r) === "failed");
  if (failed.length && h.rerun && (st.saved || st.finished)) items.push([`Re-run${failed.length > 1 ? ` (${failed.length} failed)` : ""}`, () => h.rerun?.({ ...s, outputDir: deriv }, failed)]);
  items.push([n > 1 ? `Copy ${n} run keys` : "Copy run key", () => void navigator.clipboard?.writeText(set.join(n > 1 ? "\n" : "")).then(() => h.note?.(n > 1 ? `${n} run keys copied` : "Run key copied"), () => h.note?.("Could not copy"))]);
  const first = v.inputsOf(run)[0]?.path;
  if (n === 1 && h.reveal) items.push(["Show in Files", () => { if (first) h.reveal?.(first.replace(/\/[^/]*$/, "")); }, first ? undefined : { disabled: true, title: "No input images found for this run" }]);
  if (h.downloadRun) {
    items.push([`Download results${withResults.length > 1 ? ` (${withResults.length} runs)` : ""}`, () => { for (const r of withResults) h.downloadRun?.({ ...st, outputDir: deriv }, r); },
      withResults.length ? undefined : { disabled: true, title: noResults }]);
  }
  if (h.deleteRunResults && (st.saved || st.finished || !withResults.length)) {
    const many = withResults.length > 1 || (!withResults.length && n > 1);
    items.push([`Delete ${many ? `${withResults.length || n} runs'` : "this run's"} results…`, () => void (async () => { for (const r of withResults) await h.deleteRunResults?.(deriv, r); })(),
      withResults.length ? { danger: true } : { danger: true, disabled: true, title: noResults }]);
  }
  popupMenu(anchor, items, at);
}

/**
 * A reconstruction's menu at `anchor` (or a right-click's cursor), Run… first: on every set in
 * the comparison when it is one of them, else on it alone.
 */
export function openReconMenu(v: RunView, r: Recon, anchor: HTMLElement, at?: MouseEvent): void {
  popupMenu(anchor, reconMenu(v, r, anchor), at);
}

/** A reconstruction's menu: Run…, re-run (all, or the failed), download, rename or name, delete. */
export function reconMenu(v: RunView, r: Recon, anchor: HTMLElement): MenuEntry[] {
  const h = v.host;
  const s = v.state;
  const st = r.state;
  const items: MenuEntry[] = [];
  if (h.runOn) {
    // Every set in the comparison when it is one of them; the plain results are not a source (their runs' inputs are).
    const group = v.comparing.length > 1 && v.comparing.includes(r.deriv) ? v.recons().filter((x) => v.comparing.includes(x.deriv)) : [r];
    const named = group.filter((x) => x.info?.slug);
    items.push([group.length > 1 ? `Run… on ${group.length} results sets` : "Run…", () => h.runOn?.({ bids: s.bidsDir, sets: named.map((x) => x.info!.slug!), setNames: group.map((x) => x.name) })]);
  }
  const ran = st.runs.filter((x) => st.steps.some((y) => y.run === x));
  const failed = st.runs.filter((x) => runStatus(st, x) === "failed");
  if (h.rerun && ran.length) items.push([`Re-run (${ran.length} run${ran.length === 1 ? "" : "s"})`, () => h.rerun?.({ ...s, outputDir: r.deriv }, ran)]);
  if (h.rerun && failed.length) items.push([`Re-run failed (${failed.length})`, () => h.rerun?.({ ...s, outputDir: r.deriv }, failed)]);
  // Its sources changed since it ran: the same pipeline again, on the same sources (its config's [sources]).
  const config = r.info?.config;
  if (isStale(r.info) && config && h.command) {
    items.push(["Re-run with updated inputs", () => void h.command?.(lineOf(["run", s.bidsDir, "--config", toPage(config), "--variant", r.name]))]);
  }
  items.push(["Download", () => h.download(r.deriv)]);
  if (r.unnamed && h.command) {
    items.push(["Name this…", () => void (async () => {
      const name = await askText("Name these results (they move to derivatives/qsmxt-variants/<name>):", "");
      if (!name) return;
      const code = await h.command?.(`qsmxt variants keep ${quote(s.bidsDir)} ${quote(name)}`);
      if (code === 0) h.refresh?.(s.bidsDir);
    })()]);
  } else if (!r.unnamed && h.canWrite !== false && h.call) {
    items.push(["Rename…", () => void v.renameRecon(r)]);
  }
  const masks = v.maskButton?.count ?? 0;
  if (masks) items.push([`Custom masks (${masks})…`, () => v.maskButton?.showList(anchor)]);
  if (h.deleteData) items.push([`Delete ${r.name}…`, () => h.deleteData?.(r.deriv), { danger: true }]);
  return items;
}

/**
 * Renames a reconstruction (`qsmxt variants rename`): its new name asked, what moves shown first
 * (`--dry`), then done, and the dataset's lists made again. A variant recorded as running (a run
 * that stopped before finishing) is renamed only when asked again (`--force`).
 */
export async function renameRecon(v: RunView, r: Recon): Promise<void> {
  const h = v.host;
  const call = h.call;
  const slug = variantOf(r.deriv);
  if (!call || !slug) return;
  const bids = v.state.bidsDir;
  const name = (await askText(`Rename “${r.name}” to:`, r.name))?.trim();
  if (!name || name === r.name) return;
  const rename = (force: boolean, dry: boolean) => call("variants.rename", { dataset: fromPage(bids), variant: slug, name, dry, force });
  // Typing the new name is the confirmation: rename, and say where the folder went.
  let result: Renamed;
  try {
    result = await rename(false, false);
  } catch (error) {
    // A variant recorded as running (a run that stopped before finishing): only when asked again.
    if (!(error instanceof ApiFailure) || error.code !== "variant_running") return h.note?.(error instanceof Error ? error.message : String(error));
    if (!await ask(`${error.message}.`, { confirm: "Rename anyway", danger: true })) return;
    try {
      result = await rename(true, false);
    } catch (again) {
      return h.note?.(again instanceof Error ? again.message : String(again));
    }
  }
  h.note?.(`Renamed “${r.name}” to “${result.name}”${result.moved ? ` (folder qsmxt-variants/${result.slug})` : ""}`);
  if (result.stale_comparisons?.length && h.command) {
    const sweep = result.stale_comparisons.map((p) => p.match(/(?:^|\/)sweeps\/([^/]+)\//)?.[1]).find(Boolean);
    h.noteAction?.("Comparisons mention the old name", "Re-run compare", () => void h.command?.(`qsmxt compare ${quote(bids)}${sweep ? ` --sweep ${quote(sweep)}` : ""}`));
  }
  // The moved folder's files arrive (the watcher), then the lists are made again.
  const dir = `${r.deriv.replace(/\/[^/]+$/, "")}/${result.slug}`;
  const had = h.vfs.exists(`${r.deriv}/workflow`);
  const arrived = () => h.vfs.exists(`${dir}/variant.json`) && (!had || h.vfs.exists(`${dir}/workflow`));
  for (let i = 0; i < 60 && !arrived(); i++) await new Promise((ok) => setTimeout(ok, 250));
  setTimeout(() => h.refresh?.(bids), 300);
}
