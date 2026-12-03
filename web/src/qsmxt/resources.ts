/**
 * A run's resource timeline: its memory (and, where known, CPU) over time, with its steps, kept
 * beside its outputs as `resources.json` in its workflow folder (`workflow/<run>/`), the file
 * QSMxT writes: `{"interval_s", "samples": [{"t", "rss_bytes", "cpu_cores"}], "steps": [{"name",
 * "start", "end"}]}` (times in seconds from the run's start). A run that shared its process
 * with others has no samples there but `process_file` and `process_t0`: the process's samples,
 * on a clock `process_t0` seconds ahead of the run's.
 *
 * In the browser QSMxT cannot measure its memory (its samples are null), so the page samples
 * the processes it starts: their WebAssembly memory every half second (a WebAssembly memory only
 * grows, so this is the peak so far; `cpu_cores` null). When the process ends, those samples go
 * into each run's file, on the run's clock (lined up by the steps both know), keeping QSMxT's
 * step bands; a run with no file of QSMxT's gets one with the page's steps.
 */
import type { RunState } from "../model/types.ts";
import type { Vfs } from "./vfs.ts";

export interface ResourceSample {
  t: number;
  rss_bytes: number | null;
  cpu_cores: number | null;
}

export interface Resources {
  interval_s: number;
  samples: ResourceSample[];
  steps: { name: string; start: number; end: number }[];
  /** A run that shared its process: the process's file (beside the run folders), and when the
   * run started on its clock. */
  process_file?: string;
  process_t0?: number;
}

function readJson<T>(vfs: Vfs, path: string): T | undefined {
  try {
    return JSON.parse(new TextDecoder().decode(vfs.readFile(path))) as T;
  } catch {
    return undefined;
  }
}

/** Whether the samples say how much memory was used. */
const measured = (samples: ResourceSample[]) => samples.some((s) => s.rss_bytes !== null && s.rss_bytes > 0);

const INTERVAL_S = 0.5;

/** Samples a process's memory until it ends, then writes each of its runs' timelines. */
export function sampleProcess(vfs: Vfs, memory: () => number, exited: Promise<number>, state: () => RunState | undefined, runsOf: () => string[]): void {
  const started = performance.now();
  const samples: ResourceSample[] = [];
  const timer = setInterval(() => {
    samples.push({ t: +((performance.now() - started) / 1000).toFixed(2), rss_bytes: memory(), cpu_cores: null });
  }, INTERVAL_S * 1000);
  void exited.then(() => {
    clearInterval(timer);
    const s = state();
    if (!s || !samples.length) return;
    for (const run of runsOf()) {
      const dir = workflowDir(vfs, s.outputDir, run);
      if (!dir) continue;
      // The run's steps on the process's clock (its events' times are from the process's start).
      const ours = s.steps.filter((x) => x.run === run && !x.cached && x.seconds !== undefined)
        .map((x) => ({ name: x.label, start: x.started, end: x.started + (x.seconds ?? 0) }));
      const path = `${dir}/resources.json`;
      const theirs = vfs.exists(path) ? readJson<Resources>(vfs, path) : undefined;
      if (theirs && measured(theirs.samples)) continue;
      // The run's start on the process's clock: where a step both know starts, less its start in
      // QSMxT's file; else the run's first step (QSMxT's run clock starts just before it).
      const both = theirs?.steps.find((b) => ours.some((o) => o.name === b.name));
      const offset = both ? ours.find((o) => o.name === both.name)!.start - both.start : ours[0]?.start ?? 0;
      const end = theirs?.steps.length ? offset + Math.max(...theirs.steps.map((b) => b.end)) : Math.max(...ours.map((o) => o.end), offset);
      const own = samples.filter((x) => x.t >= offset - INTERVAL_S && x.t <= end + INTERVAL_S).map((x) => ({ ...x, t: +Math.max(0, x.t - offset).toFixed(2) }));
      const steps = theirs?.steps.length ? theirs.steps
        : ours.map((o) => ({ name: o.name, start: +(o.start - offset).toFixed(2), end: +(o.end - offset).toFixed(2) }));
      const file: Resources = { ...(theirs ?? {}), interval_s: INTERVAL_S, samples: own, steps };
      delete file.process_file;
      delete file.process_t0;
      try {
        vfs.writeFile(path, new TextEncoder().encode(JSON.stringify(file)));
      } catch {}
    }
  });
}

/** The folder of run `run` under `deriv`'s workflow (where its `.pipeline_state.json` is). */
export function workflowDir(vfs: Vfs, deriv: string, run: string): string | undefined {
  try {
    for (const [path] of vfs.walk(`${deriv}/workflow`)) {
      if (!path.endsWith("/.pipeline_state.json")) continue;
      try {
        const st = JSON.parse(new TextDecoder().decode(vfs.readFile(path))) as { run_key?: string };
        if (st.run_key === run) return path.slice(0, path.lastIndexOf("/"));
      } catch {}
    }
  } catch {}
  return undefined;
}

/** Run `run`'s timeline, if it has one: a run that shared its process gets its window of the
 * process's samples. */
export function readResources(vfs: Vfs, deriv: string, run: string): Resources | undefined {
  const dir = workflowDir(vfs, deriv, run);
  if (!dir || !vfs.exists(`${dir}/resources.json`)) return undefined;
  const r = readJson<Resources>(vfs, `${dir}/resources.json`);
  if (!r || r.samples.length || !r.process_file) return r;
  const process = readJson<Resources>(vfs, `${deriv}/workflow/${r.process_file}`);
  if (!process) return r;
  const t0 = r.process_t0 ?? 0;
  const end = t0 + Math.max(0, ...r.steps.map((s) => s.end));
  return { ...r, samples: process.samples.filter((s) => s.t >= t0 && s.t <= end).map((s) => ({ ...s, t: s.t - t0 })) };
}

/** A timeline's peak memory, if it was measured. */
export function peakBytes(r: Resources | undefined): number | undefined {
  const peak = Math.max(0, ...(r?.samples ?? []).map((s) => s.rss_bytes ?? 0));
  return peak || undefined;
}

const NS = "http://www.w3.org/2000/svg";

function svg<K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number>, text = ""): SVGElementTagNameMap[K] {
  const e = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
  if (text) e.textContent = text;
  return e;
}

/** Memory (GB) and, where known, CPU (cores) over time, the steps as bands, the peak marked. */
export function resourceChart(r: Resources): SVGSVGElement {
  const W = 640;
  const H = 200;
  const pad = { l: 44, r: 44, t: 26, b: 24 };
  const end = Math.max(r.samples.at(-1)?.t ?? 1, ...r.steps.map((s) => s.end), 1);
  const known = r.samples.filter((s) => s.rss_bytes !== null);
  const peak = known.reduce<ResourceSample | undefined>((m, s) => (!m || (s.rss_bytes ?? 0) > (m.rss_bytes ?? 0) ? s : m), undefined);
  const gbMax = Math.max(0.1, (peak?.rss_bytes ?? 0) / 1e9) * 1.1;
  const cpu = r.samples.some((s) => s.cpu_cores !== null);
  const cpuMax = Math.max(1, ...r.samples.map((s) => s.cpu_cores ?? 0)) * 1.1;
  const x = (t: number) => pad.l + (t / end) * (W - pad.l - pad.r);
  const yMem = (b: number) => H - pad.b - (b / 1e9 / gbMax) * (H - pad.t - pad.b);
  const yCpu = (c: number) => H - pad.b - (c / cpuMax) * (H - pad.t - pad.b);
  const chart = svg("svg", { viewBox: `0 0 ${W} ${H}`, class: "resource-chart", role: "img", "aria-label": "Memory over the run, with its steps" });
  r.steps.forEach((s, i) => {
    const band = svg("rect", { x: x(s.start), y: pad.t, width: Math.max(1, x(s.end) - x(s.start)), height: H - pad.t - pad.b, class: i % 2 ? "band odd" : "band" });
    band.append(svg("title", {}, `${s.name}: ${(s.end - s.start).toFixed(1)} s`));
    chart.append(band);
    if (x(s.end) - x(s.start) > 46) chart.append(svg("text", { x: x(s.start) + 3, y: pad.t - 6, class: "band-label" }, s.name));
  });
  const line = (samples: ResourceSample[], y: (s: ResourceSample) => number, cls: string) => svg("polyline", { points: samples.map((s) => `${x(s.t).toFixed(1)},${y(s).toFixed(1)}`).join(" "), class: cls });
  if (known.length) chart.append(line(known, (s) => yMem(s.rss_bytes ?? 0), "mem"));
  if (cpu) chart.append(line(r.samples.filter((s) => s.cpu_cores !== null), (s) => yCpu(s.cpu_cores ?? 0), "cpu"));
  if (peak?.rss_bytes) {
    chart.append(svg("circle", { cx: x(peak.t), cy: yMem(peak.rss_bytes), r: 3.5, class: "peak" }));
    chart.append(svg("text", { x: Math.min(x(peak.t) + 6, W - pad.r - 60), y: yMem(peak.rss_bytes) - 6, class: "peak-label" }, `peak ${(peak.rss_bytes / 1e9).toFixed(2)} GB`));
  } else {
    chart.append(svg("text", { x: pad.l + 6, y: pad.t + 16, class: "axis" }, "Memory was not measured for this run"));
  }
  chart.append(svg("text", { x: 4, y: pad.t + 8, class: "axis" }, `${gbMax.toFixed(1)} GB`), svg("text", { x: 4, y: H - pad.b, class: "axis" }, "0"));
  if (cpu) chart.append(svg("text", { x: W - pad.r + 4, y: pad.t + 8, class: "axis cpu-axis" }, `${cpuMax.toFixed(1)} cores`));
  chart.append(svg("text", { x: W - pad.r, y: H - 6, class: "axis", "text-anchor": "end" }, `${end.toFixed(0)} s`));
  return chart;
}
