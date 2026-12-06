/** The Data tab's Images | Analysis switch, and the Analysis panel. */
import { AnalysisPanel, hasStats } from "../../analysis.ts";
import { type Recon } from "../../recon.ts";
import { el } from "../../../app/dom.ts";
import type { RunView } from "./view.ts";

/** The reconstructions Analysis shows: the compared ones, else the active one. */
export function statsRecons(v: RunView): Recon[] {
  const all = v.recons();
  if (v.comparing.length >= 2) return all.filter((r) => v.comparing.includes(r.deriv));
  return all.filter((r) => r.deriv === v.activeSource);
}

export function renderViewSwitch(v: RunView): void {
  const s = v.state;
  const stats = !!s.sources && v.statsRecons().some((r) => hasStats(v.host.vfs, r.state));
  if (!stats && v.topView === "analysis") v.setTopView("images");
  v.viewSwitch.hidden = !stats;
  if (!stats) return;
  const buttons = (["images", "analysis"] as const).map((which) => {
    const b = el("button", `run-table-tab${v.topView === which ? " on" : ""}`, which === "images" ? "Images" : "Analysis");
    b.type = "button";
    b.addEventListener("click", () => v.setTopView(which));
    return b;
  });
  v.viewSwitch.replaceChildren(...buttons);
}

export function setTopView(v: RunView, view: "images" | "analysis"): void {
  if (view === v.topView && (view !== "analysis" || v.analysis)) return;
  v.topView = view;
  v.renderViewSwitch();
  v.renderHead();
  if (view === "analysis") {
    v.dropPanes();
    v.gridArea.hidden = true;
    v.mainEl.hidden = true;
    v.analysisBox.hidden = false;
    v.renderAnalysis();
    return;
  }
  v.analysis = undefined;
  v.analysisBox.replaceChildren();
  v.analysisBox.hidden = true;
  v.viewSig = "";
  if (v.comparing.length >= 2) v.showCompareImages();
  else v.applySelectionAfterCompare();
}

/** Back to Images (a run opened from elsewhere while Analysis showed). */
export function leaveAnalysis(v: RunView): void {
  if (v.topView !== "analysis") return;
  v.topView = "images";
  v.analysis = undefined;
  v.analysisBox.replaceChildren();
  v.analysisBox.hidden = true;
  v.renderViewSwitch();
}

export function renderAnalysis(v: RunView): void {
  const sources = v.statsRecons().map((r) => ({ state: r.state, name: r.name, colour: r.colour }));
  v.analysis = new AnalysisPanel({
    vfs: v.host.vfs, tuiSection: v.host.tuiSection && ((section: string) => v.host.tuiSection?.(section, v.state.bidsDir)),
    openRun: (run) => (v.table ? v.table.choose(run, "only") : undefined),
    save: (bytes, name, type) => v.host.save?.(bytes, name, type),
  }, sources);
  v.analysis.setScope(v.scope());
  v.analysisBox.replaceChildren(v.analysis.element);
}
