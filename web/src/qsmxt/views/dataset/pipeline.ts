/** The Dataset tab's Pipeline tab: the active reconstruction's pipeline (or QSMxT defaults' planned one). */
import { PipelineView } from "../../pipelineview.ts";
import { clock, whenRan } from "../../recon.ts";
import { runLabel, type MenuEntry } from "../../runhead.ts";
import { graphBox, methodsPanel, pipelinePanel, seconds, stepsSide } from "../../runtabs.ts";
import { type PipelineRef } from "../../../protocol/index.ts";
import { el } from "../../../app/dom.ts";
import type { RunView } from "./view.ts";
import { pipelinePicker } from "./showing.ts";

/**
 * The Pipeline tab, for the active reconstruction: its header (name, kind, when, how long, QSMxT's
 * version, the run it is planned on), its graph (as the run drew it, else as planned), its
 * settings against QSMxT's defaults, its methods text (provisional while it runs), and the
 * steps' times and memory. With the inputs active: QSMxT defaults' planned pipeline.
 */
export function renderPipeline(v: RunView): void {
  const token = ++v.pipelineToken;
  const s = v.state;
  const st = v.activeState();
  // A run's pipeline (a multi-orientation group has none of its own: its first member's).
  const selected = v.selected && v.isGroup(v.selected) ? st.groups?.[v.selected]?.members.find((m) => s.runs.includes(m)) ?? s.runs[0] : v.selected;
  const run = v.pipelineRun ?? (v.tableChosen.length === 1 ? v.tableChosen[0] : undefined) ?? selected ?? s.runs[0];
  const note = (t: string) => v.host.note?.(t);
  const show = v.host.show;
  // The Showing picker on top (the Data tab's selection, shared), then what is shown.
  const picker = pipelinePicker(v);
  const fill = (...nodes: Node[]) => v.panels.pipeline.replaceChildren(...(picker ? [picker] : []), ...nodes);
  const going = !st.saved && !st.finished;
  const config = `${st.outputDir}/pipeline_config.toml`;
  // Without `qsmxt pipelines show` (or a recorded configuration): the run's own files alone.
  if (!show || (v.activeSource !== "" && !v.host.vfs.exists(config))) {
    const box = el("div", "run-pipeline-tab");
    box.append(pipelinePanel(v.host.vfs, st, s.runs.length > 1 ? run : undefined), methodsPanel(v.host.vfs, st, note));
    fill(box);
    return;
  }
  // One of the dataset's saved pipelines (from the Pipelines sidebar): it, until closed.
  const saved = v.ui.savedPipeline;
  if (saved && show) {
    const view = new PipelineView({ show: (p, ds, r) => show(p, ds, r, true), note, actions: saved.actions ?? (() => []) }, saved.arg, s.bidsDir);
    const bar = el("div", "run-saved-pipeline-bar");
    const back = el("button", "run-head-button", "Close");
    back.type = "button";
    back.title = "Back to the reconstruction's pipeline";
    back.addEventListener("click", () => {
      v.ui.savedPipeline = undefined;
      v.renderPipeline();
    });
    bar.append(el("span", "muted", `This dataset's saved pipeline: ${saved.name}`), back);
    fill(bar, view.element);
    return;
  }
  // The tab in front: its answer ahead of the Overview's background ones.
  const host = { show: (p: PipelineRef, ds: string | undefined, r: string | undefined) => show(p, ds, r, true), note: (t: string) => note(t), actions: () => [] as MenuEntry[] };
  if (v.activeSource === "") {
    const view = new PipelineView(host, "qsmxt-defaults", s.bidsDir, undefined, { run, note: `No reconstruction chosen (Inputs): QSMxT defaults' pipeline, planned on ${runLabel(run ?? "")}. Choose a reconstruction to see its own.` });
    fill(view.element);
    return;
  }
  const recon = v.recons().find((r) => r.deriv === st.outputDir);
  const steps = stepsSide(st, s.runs.length > 1 ? run : undefined);
  const extra = el("section", "pipeline-view-steps");
  extra.append(el("h3", "", "Steps and memory"), steps);
  const version = (() => {
    try {
      const d = JSON.parse(new TextDecoder().decode(v.host.vfs.readFile(`${st.outputDir}/dataset_description.json`))) as { GeneratedBy?: { Name?: string; Version?: string }[] };
      return d.GeneratedBy?.find((g) => /qsmxt/i.test(g.Name ?? ""))?.Version;
    } catch {
      return undefined;
    }
  })();
  void Promise.resolve(recon && whenRan(recon)).then((w) => {
    if (token !== v.pipelineToken) return;
    const when = going ? "running now" : w ? `ran ${clock(w.start)}${w.approx ? " (approx.)" : ""}` : "";
    const facts = [[when, recon?.seconds ? seconds(recon.seconds) : "", version ? `QSMxT ${version}` : "", run ? `planned on ${runLabel(run)}` : ""].filter(Boolean).join(" · ")];
    const view = new PipelineView(host, config, s.bidsDir, undefined, {
      run, title: recon?.name ?? st.variant ?? "QSMxT results", kind: recon?.kind, facts,
      graph: graphBox(v.host.vfs, st, s.runs.length > 1 ? run : undefined),
      methods: methodsPanel(v.host.vfs, st, note), extra,
      settings: recon ? v.settingsOf(recon) : Promise.resolve(undefined),
    });
    fill(view.element);
  });
}
