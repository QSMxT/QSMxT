/** The Data tab's Showing list (inputs and reconstructions), and comparing reconstructions: the compare bar, the settings that differ, the runs × reconstructions panes. */
import type { Candidate } from "../../compare.ts";
import type { Plane } from "../../nifti.ts";
import { CompareView } from "../../compare.ts";
import { differsOf, type Recon } from "../../recon.ts";
import { popupMenu, runLabel } from "../../runhead.ts";
import { paintTile, percentileWindow } from "../../qcgrid.ts";
import { chiMap, type Output } from "../../../model/types.ts";
import { el } from "../../../app/dom.ts";
import type { RunView } from "./view.ts";
import { NIFTI } from "./shared.ts";

export function renderShowing(v: RunView): void {
  const s = v.state;
  v.showingBox.hidden = !s.sources;
  if (!s.sources) return;
  const list = el("ul", "showing-list");
  const row = (deriv: string, name: string, colour: string, count: string, recon?: Recon): HTMLElement => {
    const li = el("li", `showing-row${deriv === v.activeSource ? " active" : ""}`);
    const main = el("button", "showing-main");
    main.type = "button";
    const dot = el("span", "recon-dot");
    dot.style.background = colour;
    main.append(dot, el("span", "showing-name", name), el("span", "showing-count", count));
    main.title = recon ? `${name} · ${recon.kind}\nClick: show it · right-click: its menu` : "The runs' input images";
    main.addEventListener("click", () => v.viewSource(deriv, false));
    li.append(main);
    if (recon) {
      main.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        popupMenu(main, v.reconMenu(recon, main), e);
      });
      const on = v.comparing.includes(deriv);
      const cmp = el("button", `showing-compare${on ? " on" : ""}`, "⇄");
      cmp.type = "button";
      cmp.title = on ? "Out of the comparison" : "Into the comparison: side by side with the others (two or more)";
      cmp.addEventListener("click", () => v.toggleCompare(deriv));
      li.append(cmp);
    }
    return li;
  };
  list.append(row("", "Inputs", "#6b7385", `${s.runs.length}`));
  for (const r of v.recons()) list.append(row(r.deriv, r.name, r.colour, `${r.ok}/${r.total}${r.running ? " · running" : r.failed ? ` · ${r.failed} ✗` : ""}`, r));
  v.renderViewSwitch();
  const parts: HTMLElement[] = [el("h3", "", "Showing"), list];
  if (v.comparing.length >= 2) parts.push(v.differPanel());
  v.showingBox.replaceChildren(...parts);
}

/** Comparing: the settings the compared reconstructions set differently, and the report. */
export function differPanel(v: RunView): HTMLElement {
  const box = el("div", "showing-differs");
  const head = el("h3", "", "Settings that differ");
  box.append(head, el("p", "muted", "Reading their settings…"));
  const recons = v.recons().filter((r) => v.comparing.includes(r.deriv));
  const report = v.reportHtml();
  const link = report ? el("button", "run-hint-link", "Open report.html") : undefined;
  link?.addEventListener("click", () => v.host.openFile(report!, "view"));
  const diff = v.host.diff;
  if (!diff) {
    box.replaceChildren(head, el("p", "muted", "Not available here."), ...(link ? [link] : []));
    return box;
  }
  void Promise.all(recons.map((r) => differsOf(diff, r))).then((lists) => {
    const paths = new Map<string, { label: string; from: string }>();
    for (const l of lists) for (const d of l ?? []) if (!paths.has(d.path)) paths.set(d.path, { label: d.label, from: d.from });
    const rows: HTMLElement[] = [];
    for (const [path, { label, from }] of paths) {
      const values = lists.map((l) => l?.find((d) => d.path === path)?.to ?? from);
      if (new Set(values).size < 2) continue;
      const div = el("div", "differs-row");
      div.title = path;
      div.append(el("strong", "", label));
      values.forEach((value, i) => {
        const line = el("div", "differs-val");
        const dot = el("span", "recon-dot");
        dot.style.background = recons[i].colour;
        line.append(dot, `${recons[i].name}: ${value}${value === from ? " (default)" : ""}`);
        div.append(line);
      });
      rows.push(div);
    }
    box.replaceChildren(head, ...(rows.length ? rows : [el("p", "muted", lists.some((l) => !l) ? "A recorded configuration could not be read." : "The same settings.")]), ...(link ? [link] : []));
  });
  return box;
}

/** The newest `report.html` QSMxT wrote comparing this dataset's variants (qsmxt compare, sweeps). */
export function reportHtml(v: RunView): string | undefined {
  let best: [number, string] | undefined;
  try {
    for (const [path, node] of v.host.vfs.walk(`${v.state.bidsDir}/derivatives/qsmxt-variants`)) {
      if (path.endsWith("/report.html") && (!best || node.mtime > best[0])) best = [node.mtime, path];
    }
  } catch {}
  return best?.[1];
}

export function renderCompareBar(v: RunView): void {
  const bar = v.compareBar;
  bar.hidden = v.comparing.length < 2;
  if (bar.hidden) return bar.replaceChildren();
  const recons = v.recons().filter((r) => v.comparing.includes(r.deriv));
  const names = el("span", "compare-mode-names");
  for (const r of recons) {
    const dot = el("span", "recon-dot");
    dot.style.background = r.colour;
    names.append(dot, el("span", "", r.name));
  }
  const diff = el("label", "compare-mode-diff");
  const box = el("input");
  box.type = "checkbox";
  box.checked = v.diffColumn;
  box.addEventListener("change", () => {
    v.diffColumn = box.checked;
    if (v.topView === "images" && v.tab === "images") v.showCompareImages();
  });
  diff.title = `A column of ${recons[0]?.name ?? "A"} − ${recons[1]?.name ?? "B"}, in a diverging map`;
  diff.append(box, " Difference column (A − B)");
  const stop = el("button", "run-head-button", "Stop comparing");
  stop.type = "button";
  stop.addEventListener("click", () => {
    v.comparing = [];
    v.compareChanged();
  });
  bar.replaceChildren(el("strong", "", `Comparing ${recons.length} reconstructions`), names, el("span", "run-head-gap"), diff, stop);
}

/** Comparing, Images: rows = runs (the chosen, else every run the table shows), columns = reconstructions. */
export function showCompareImages(v: RunView): void {
  if (v.comparing.length < 2 || v.topView !== "images") return;
  const recons = v.recons().filter((r) => v.comparing.includes(r.deriv));
  const pool = v.tableChosen.length ? v.tableChosen : (v.tableRuns ?? v.state.runs);
  const runs = pool;
  const like = v.base && !v.base.input ? v.base : undefined;
  const pick = (r: Recon, run: string) => (like ? r.state.outputs.filter((o) => o.run === run && o.step === like.step && o.label === like.label && NIFTI.test(o.path)).pop() : undefined) ?? chiMap(r.state, run);
  const cands: Candidate[] = [];
  for (const run of runs) {
    const outs = recons.map((r) => pick(r, run));
    recons.forEach((r, i) => cands.push({ output: outs[i], source: `${r.name} · ${runLabel(run)}`, colour: r.colour }));
    if (v.diffColumn) {
      const name = `${recons[0].name} − ${recons[1].name}`;
      cands.push(outs[0] && outs[1] ? { output: outs[0], minus: outs[1], source: name } : { source: `${name}: not available for ${runLabel(run)}` });
    }
  }
  v.dropPanes();
  v.mode = "detail";
  v.viewSig = `cmp:${v.comparing.join()}|${runs.join()}|${v.diffColumn}`;
  v.gridPane.dataset.mode = "multi";
  v.gridArea.hidden = true;
  v.analysisBox.hidden = true;
  v.mainEl.hidden = false;
  v.detailBack.hidden = false;
  const plane = v.grid?.plane ?? "axial";
  // Every run: a viewer for the rows on screen (at most about 12), a slice for the others.
  v.compare = new CompareView(v.host.vfs, cands, {
    columns: recons.length + (v.diffColumn ? 1 : 0), lazy: true, maxLive: 12,
    ready: (nv) => v.look.apply(nv, plane),
    ...(v.host.slice ? { placeholder: (o: Output) => v.sliceCanvas(o, plane) } : {}),
  });
  v.compared = cands.map((c) => c.output).filter((o): o is Output => !!o);
  v.viewer.element.hidden = true;
  v.stageNote.hidden = true;
  v.stage.append(v.compare.element);
  v.compare.shown();
  v.captionText.textContent = `${runs.length} run${runs.length === 1 ? "" : "s"} × ${recons.length} reconstructions${like ? ` · ${like.label}` : " · χ"}${runs.length > 3 ? " · scroll for more runs" : ""}`;
  v.renderHead();
  v.renderSteps();
}

/** A slice of `o` as a small canvas (cut on the server), for an off-screen comparison pane. */
export async function sliceCanvas(v: RunView, o: Output, plane: Plane): Promise<HTMLCanvasElement | undefined> {
  const t = await v.host.slice?.(o.path, plane, 0);
  if (!t) return undefined;
  const canvas = el("canvas");
  canvas.width = canvas.height = 240;
  const [min, max] = o.kind === "chi" ? [-0.1, 0.1] : percentileWindow(t.slice.values) ?? [0, 1];
  paintTile(canvas, t, min, max);
  return canvas;
}
