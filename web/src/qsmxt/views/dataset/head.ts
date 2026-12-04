/** The Dataset tab's header: the dataset's name, the tabs, how the run went, Re-run, Show log, Stop, Download. */
import { ask } from "../../../app/ui.ts";
import { shownPaths } from "../../../app/paths.ts";
import { gb } from "../../split.ts";
import { popupMenu, runLabel, type MenuEntry } from "../../runhead.ts";
import { seconds } from "../../runtabs.ts";
import { runStatus } from "../../../model/types.ts";
import { el } from "../../../app/dom.ts";
import type { RunView } from "./view.ts";

/** The header: the dataset, the run selector, how it went, Download. */
export function renderHead(v: RunView): void {
  const s = v.state;
  const path = s.bidsDir || s.outputDir;
  const name = el("button", "run-head-name", path.replace(/^\/data\/?/, "").split("/").pop() || path);
  name.type = "button";
  name.title = `${shownPaths(path)}\nClick: copy the path, or show it in Files`;
  name.addEventListener("click", () => popupMenu(name, [
    ["Copy the path", () => void navigator.clipboard?.writeText(shownPaths(path)).then(() => v.host.note?.("Path copied"), () => v.host.note?.("Could not copy"))],
    ...(v.host.reveal ? [["Show in Files", () => v.host.reveal?.(path)] as MenuEntry] : []),
  ]));
  // The table picks the run (no run picker; [ and ] still step through them).
  const parts: HTMLElement[] = [name, v.tabs];
  if (s.variant && !s.sources) parts.splice(1, 0, el("span", "run-badge", s.variant));
  const statuses = s.runs.map((r) => runStatus(s, r));
  const failed = statuses.filter((x) => x === "failed").length;
  const done = statuses.filter((x) => x === "done").length;
  let verdict = "";
  if (s.finished?.stopped && !s.saved) verdict = `${s.finished.error === "Stopped by you" ? "Stopped by you" : "Stopped"}${s.runs.length > 1 && done ? ` · ${done} of ${s.runs.length} done` : ""}`;
  else if (s.finished && !s.saved) verdict = s.runs.length > 1 ? `${done} of ${s.runs.length} done${failed ? ` · ${failed} failed` : ""} · ${seconds(s.finished.seconds)}` : s.finished.ok ? `Done in ${seconds(s.finished.seconds)}` : "Failed";
  else if (!s.finished) verdict = s.runs.length > 1 ? `${done} of ${s.runs.length} done` : "Running…";
  if (verdict && !s.saved) parts.push(el("span", `run-verdict ${failed ? (done ? "partial" : "failed") : s.finished ? "ok" : ""}`, verdict));
  // The run shown's memory: estimated, and what it took (quietly).
  const run = v.selected ?? s.runs[0];
  const est = run ? s.memory?.[run] : undefined;
  const peak = run ? s.peaks?.[run] : undefined;
  if ((est || peak) && !s.saved) parts.push(el("span", "run-memory", [est ? `est. ${gb(est)}` : "", peak ? `took ${gb(peak)}` : ""].filter(Boolean).join(" · ")));
  parts.push(el("span", "run-head-gap"));
  // The grid's own controls (plane, slice, window, outline): on the Grid alone.
  if (v.grid && v.mode === "grid" && v.tab === "images" && v.topView === "images" && !v.gridArea.hidden) parts.push(v.grid.controls);
  const failedRuns = s.runs.filter((r) => runStatus(s, r) === "failed");
  if (failedRuns.length && (s.finished || s.saved) && v.host.rerun && !s.sources) {
    const label = s.finished?.stopped ? (s.runs.length > 1 ? `Re-run (${failedRuns.length})` : "Re-run") : `Re-run failed (${failedRuns.length})`;
    const again = el("button", "run-head-button", label);
    again.type = "button";
    again.title = `Run ${failedRuns.map(runLabel).join(", ")} again, with the same settings`;
    again.addEventListener("click", () => v.host.rerun?.(s, failedRuns));
    parts.push(again);
  }
  const live = v.liveControls ?? (!s.saved ? v.host : undefined);
  if (live?.showLog) {
    const log = el("button", "run-head-button", "Show log");
    log.type = "button";
    log.title = "The run's output, in its log tab";
    log.addEventListener("click", () => live.showLog?.());
    parts.push(log);
  }
  if (live?.stop && (v.liveParts.size || !s.finished)) {
    const stop = el("button", "run-head-button danger", "Stop");
    stop.type = "button";
    stop.title = "Stop this run (asked first)";
    stop.addEventListener("click", () => void ask("Stop this run? Its runs that have finished keep their results; the others stop where they are.", { confirm: "Stop", danger: true }).then((yes) => yes && live.stop?.()));
    parts.push(stop);
  }
  if (v.maskButton && !s.sources) {
    v.maskButton.render();
    parts.push(v.maskButton.element);
  }

  if (s.sources?.length) {
    const download = el("button", "run-head-button", "Download ▾");
    download.type = "button";
    download.setAttribute("aria-haspopup", "menu");
    download.addEventListener("click", () => {
      const items: MenuEntry[] = [];
      const active = s.sources?.find((x) => x.deriv === v.activeSource) ?? s.sources![0];
      if (run && v.host.downloadRun) {
        items.push([`This ${v.isGroup(run) ? "group" : "run"} (${v.keyLabel(run)}, all pipelines)`, () => { for (const src of s.sources ?? []) if (s.steps.some((x) => x.run === run && v.srcOf(x) === src.deriv)) v.host.downloadRun?.({ ...s, outputDir: src.deriv }, run); }]);
        items.push([`${active.name} · this run`, () => v.host.downloadRun?.({ ...s, outputDir: active.deriv }, run)]);
      }
      items.push([`${active.name} · all runs`, () => v.host.download(active.deriv)]);
      popupMenu(download, items);
    });
    parts.push(download);
  } else if (s.outputDir && s.finished) {
    const download = el("button", "run-head-button", "Download ▾");
    download.type = "button";
    download.setAttribute("aria-haspopup", "menu");
    download.addEventListener("click", () => {
      const items: [string, () => void][] = [];
      if (run && v.host.downloadRun && s.runs.length > 1) items.push([`This ${v.isGroup(run) ? "group" : "run"} (${v.keyLabel(run)})`, () => v.host.downloadRun?.(s, run)]);
      items.push([s.runs.length > 1 ? `All runs (${s.runs.length})` : `Results (${runLabel(run ?? "")})`, () => v.host.download(s.outputDir)]);
      popupMenu(download, items);
    });
    parts.push(download);
  }
  v.head.replaceChildren(...parts);
  // Pipeline, Analysis and Methods: only with results (a run going: its planned graph and
  // methods text from the start).
  const going = !s.saved && !s.finished;
  // Overview: a dataset's (its reconstructions); Pipeline: with results, a run going, or a dataset.
  for (const b of v.tabs.querySelectorAll<HTMLButtonElement>('.run-tab[data-tab="overview"]')) b.hidden = !s.bidsDir || !s.sources || !s.saved;
  for (const b of v.tabs.querySelectorAll<HTMLButtonElement>('.run-tab[data-tab="pipeline"]')) b.hidden = !s.steps.length && !going && !s.sources;
  // Why each failed run failed (or the run as a whole, without per-run events).
  // The active reconstruction's (a dataset's view; none on the Overview, which lists them all).
  const es = s.sources && s.saved ? v.activeState() : s;
  const errors = v.tab === "overview" ? [] : es.runs.map((r) => [r, es.done?.[r]?.error] as const).filter(([, e]) => e);
  const lines = errors.map(([r, e]) => el("p", "run-error", `${runLabel(r)}: ${e}`));
  if (!errors.length && s.finished && !s.finished.ok && s.finished.error) lines.push(el("p", "run-error", s.finished.error));
  v.errors.hidden = !lines.length;
  if (lines.length > 3) {
    const box = el("details", "run-error-box");
    box.append(el("summary", "", `${lines.length} runs failed`), ...lines);
    v.errors.replaceChildren(box);
  } else v.errors.replaceChildren(...lines);
}
