/** The Data tab's sidebar: the steps with their outputs (per run, or the grid's every run), the selected output's details, and each run's input images. */
import { failuresAt, failuresOf, openFailures } from "./failures.ts";
import { shownPaths } from "../../../app/paths.ts";
import { acquisitionFacts, runFiles } from "../../datasetview.ts";
import { runSteps } from "../../../model/pick.ts";
import { seconds } from "../../runtabs.ts";
import { customMasks } from "../../datamodel.ts";
import { runStatus, type Output, type PlannedStep, type RunState, type Step } from "../../../model/types.ts";
import { coilOf, coilsOf, echoesOf, echoOf, nearestEcho, subjectOf } from "../../../model/bids.ts";
import { el } from "../../../app/dom.ts";
import type { RunView } from "./view.ts";
import { outputOf } from "./modes.ts";
import { explain, groupCount, groupOutputs, MASK_COLOURS, NIFTI, type OutputGroup } from "./shared.ts";

/**
 * The sidebar: the inputs on top, then a section per pipeline with results (the active one open,
 * the others closed until opened), each its steps and outputs; in the grid, every run's at once
 * (a step once with its median time, an output once with how many runs have it).
 */
export function renderSteps(v: RunView): void {
  const s = v.state;
  v.inoutButton.setAttribute("aria-pressed", String(!!v.inout));
  v.inoutButton.textContent = v.inout ? "One image" : "Inputs & outputs";
  v.inoutButton.hidden = !v.inout && !v.state.runs.length;
  const shown = new Set([v.base?.path, ...v.masks.map((m) => m.path)].filter(Boolean));
  const compared = new Set(v.compared.map((o) => o.path));
  const grid = v.mode === "grid" && !v.gridArea.hidden;
  const only = s.runs.length > 1 && !grid ? v.selected : undefined;
  const byStep = new Map<string, Output[]>();
  for (const o of s.outputs) {
    const key = `${v.srcOf(o)}|${o.run}|${o.step}`;
    byStep.set(key, [...(byStep.get(key) ?? []), o]);
  }
  const choice = v.grid?.choice ?? { columns: [] };
  const same = (o: Output, src: string | undefined) => o.input || !src || v.srcOf(o) === src;
  // The grid: the outputs its tiles show, a column each (of an output per echo, the echoes shown).
  const inColumn = (o: Output) => choice.columns.some((c) => o.label === c.label && same(o, c.source) && (echoOf(o.path) === undefined || echoOf(o.path) === (c.echo ?? 1)) && (coilOf(o.path) === undefined || coilOf(o.path) === (c.coil ?? 1)));
  const mark = (outs: Output[]) => new Set(outs.filter((o) => (!grid && shown.has(o.path)) || (grid && (inColumn(o) || (o.label === choice.overlay && same(o, choice.overlaySource))))).map((o) => o.path));
  const items: HTMLElement[] = [];
  // The inputs: always there.
  const runsHere = only ? [only] : s.runs.length ? s.runs : [];
  const inputs = grid ? v.inputsOf(runsHere[0] ?? "") : v.inputsOf(only ?? s.runs[0] ?? "");
  if (inputs.length) {
    const li = v.stepItem({ run: "", step: "inputs", label: "Inputs", started: 0, seconds: 0, cached: false } as Step, inputs, mark(inputs), compared);
    li.classList.add("run-inputs");
    li.querySelector(".run-step-time")?.replaceChildren();
    items.push(li);
  }
  const sources = v.sources();
  v.activeSource ??= s.sources?.length ? s.outputDir : sources[0]?.deriv;
  v.renderShowing();
  // The Showing list chooses the reconstruction; its steps and outputs here (the inputs: none).
  for (const src of s.sources ? sources.filter((x) => x.deriv === v.activeSource) : sources) {
    const steps = s.steps.filter((x) => v.srcOf(x) === src.deriv);
    // A run going: the steps still to come too (planned), dimmed.
    const part = s.sources?.find((x) => x.deriv === src.deriv)?.state ?? s;
    if (grid && (s.sources || s.runs.length > 1)) {
      items.push(...v.gridItems(byStep, src.deriv, mark, compared));
      if (!part.saved) {
        const taken = new Set(steps.map((x) => x.step));
        const order: PlannedStep[] = [];
        for (const r of v.gridRuns()) for (const p of runSteps(part, r)) if (!taken.has(p.step) && !order.some((o) => o.step === p.step)) order.push(p);
        items.push(...order.map((p) => v.plannedItem(p, part, undefined)));
      }
      continue;
    }
    const mine = steps.filter((x) => !only || x.run === only);
    const named = (step: Step): Step => {
      const p = step.label === step.step ? Object.values(part.plans ?? {}).flat().find((x) => x.step === step.step) : undefined;
      return p ? { ...step, label: p.label } : step;
    };
    const item = (step: Step) => v.stepItem(named(step), byStep.get(`${src.deriv}|${step.run}|${step.step}`) ?? [], mark(byStep.get(`${src.deriv}|${step.run}|${step.step}`) ?? []), compared);
    // A run going: its plan's steps in order, those taken as they went, those to come dimmed,
    // those it went past without taking marked skipped.
    const planRun = only ?? s.runs[0];
    const plan = !part.saved && planRun ? runSteps(part, planRun) : [];
    const toCome = plan.filter((p) => !mine.some((x) => x.step === p.step));
    if (plan.length) {
      const lastTaken = plan.map((p) => mine.some((x) => x.step === p.step)).lastIndexOf(true);
      for (const [i, p] of plan.entries()) {
        const taken = mine.filter((x) => x.step === p.step);
        if (taken.length) items.push(...taken.map(item));
        else items.push(v.plannedItem(p, part, planRun, i < lastTaken));
      }
      for (const step of mine.filter((x) => !plan.some((p) => p.step === x.step))) items.push(item(step));
    } else for (const step of mine) items.push(item(step));
    if (only && !mine.length && !toCome.length) {
      const status = runStatus(part, only);
      // Waiting to start: only a run of the run going that has not started yet.
      const queued = v.liveParts.has(src.deriv) && v.liveRunKeys.has(only) && status === "queued";
      const waiting = el("li", "run-step queued");
      const head = el("div", "run-step-head");
      const outside = v.liveParts.has(src.deriv) && !v.liveRunKeys.has(only);
      head.append(el("span", "run-dot"), el("span", "run-step-label", outside ? "Not in this run (the run going is of other runs)" : status === "failed" ? "This run did not run here" : queued ? "Waiting to start: the runs go one after another" : "No results of this reconstruction for this run"));
      waiting.append(head);
      items.push(waiting);
    }
  }
  v.timeline.replaceChildren(...items);
  v.renderDetails();
}

/** A step to come (or skipped, the run over): its name dimmed, no outputs yet. */
export function plannedItem(p: PlannedStep, part: RunState, run: string | undefined, passed = false): HTMLElement {
  const status = run ? runStatus(part, run) : undefined;
  const skipped = passed || status === "done" || status === "failed" || (!!part.finished && !run);
  const li = el("li", `run-step ${skipped ? "skipped" : "planned"}`);
  const head = el("div", "run-step-head");
  head.append(el("span", "run-dot"), el("span", "run-step-label", p.label), el("span", "run-step-time", skipped ? "skipped" : p.only_when ? "if needed" : ""));
  head.title = skipped ? `${p.label}: not run` : `${p.label}: to come${p.only_when ? ` (only when ${p.only_when})` : ""}`;
  li.append(head);
  return li;
}

/** The grid's steps of one pipeline: a step once (median time), an output once with its count. */
export function gridItems(v: RunView, byStep: Map<string, Output[]>, source: string, mark: (o: Output[]) => Set<string>, compared: Set<string>): HTMLElement[] {
  const s = v.state;
  let order: string[] = [];
  const steps = new Map<string, Step[]>();
  // The runs the grid shows (the table's filters): their steps alone.
  const shown = new Set(v.gridRuns());
  for (const st of s.steps.filter((x) => v.srcOf(x) === source && shown.has(x.run))) {
    if (!steps.has(st.step)) order.push(st.step);
    steps.set(st.step, [...(steps.get(st.step) ?? []), st]);
  }
  // In the plan's order, with its names (a step read back without one has only its id).
  const part = s.sources?.find((x) => x.deriv === source)?.state ?? s;
  const planned: PlannedStep[] = [];
  for (const r of shown) for (const p of part.plans?.[r] ?? []) if (!planned.some((x) => x.step === p.step)) planned.push(p);
  if (planned.length) {
    const at = (id: string) => planned.findIndex((p) => p.step === id);
    order = [...order].sort((a, b) => (at(a) < 0 ? 999 : at(a)) - (at(b) < 0 ? 999 : at(b)));
  }
  return order.map((id) => {
    const these = steps.get(id)!.map((x) => (x.label === x.step && planned.find((p) => p.step === x.step) ? { ...x, label: planned.find((p) => p.step === x.step)!.label } : x));
    const times = these.filter((x) => x.seconds !== undefined && !x.cached).map((x) => x.seconds!).sort((a, b) => a - b);
    const median = times.length ? times[Math.floor(times.length / 2)] : undefined;
    const agg: Step = { ...these[0], seconds: median ?? (these.every((x) => x.cached) ? 0 : these[0].seconds), cached: these.every((x) => x.cached), failed: these.some((x) => x.failed) && these.every((x) => x.failed) };
    const byLabel = new Map<string, Output[]>();
    // The runs' outputs, and the shown groups' (a COSMOS or STI step): counted over the runs alone.
    for (const run of [...s.runs, ...v.groupsShown()]) for (const o of byStep.get(`${source}|${run}|${id}`) ?? []) byLabel.set(o.label, [...(byLabel.get(o.label) ?? []), o]);
    const reps: Output[] = [];
    const counts = new Map<string, number>();
    for (const [label, outs] of byLabel) {
      const first = outs[0].run;
      reps.push(...outs.filter((o) => o.run === first));
      const runs = new Set(outs.map((o) => o.run).filter((r) => !v.isGroup(r)));
      if (runs.size) counts.set(label, runs.size);
    }
    const li = v.stepItem(agg, reps, mark(reps), compared);
    li.querySelector(".run-step-time")?.setAttribute("title", median !== undefined ? `Median over ${times.length} runs` : "");
    for (const row of li.querySelectorAll<HTMLElement>(".run-output")) {
      const n = counts.get(row.dataset.label ?? "");
      if (n !== undefined && n < s.runs.length) row.querySelector(".run-output-label")?.append(el("span", "run-output-count", ` ${n}/${s.runs.length}`));
    }
    return li;
  });
}

export function renderDetails(v: RunView): void {
  // The grid: what its tiles show (the first column, of the first run that has it), never an
  // image picked in a run's viewer before.
  const col = v.grid?.choice.columns[0];
  const o = v.mode === "grid" && col ? v.gridRuns().map((r) => outputOf(v, r, col)).find(Boolean) : v.selectedOutput;
  if (o?.input) {
    // An input: what was acquired, from its sidecar and header, and View dataset.
    v.details.hidden = false;
    const facts = el("dl", "run-input-facts");
    const token = (v.detailsToken = (v.detailsToken ?? 0) + 1);
    void acquisitionFacts(v.host.vfs, o.path).then((list) => {
      if (token !== v.detailsToken) return;
      for (const [k, v] of list) facts.append(el("dt", "", k), el("dd", "", v));
    });
    const text = el("p", "", `The run's ${o.label.replace(" (input)", "").toLowerCase()} image as acquired: ${o.path.split("/").pop()}.`);
    if (v.host.viewInputs) {
      const go = el("button", "run-hint-link", "Open dataset");
      go.type = "button";
      go.title = "This run in View dataset: its echoes, sidecar and the other runs";
      go.addEventListener("click", () => v.host.viewInputs?.(v.state.bidsDir, o.run));
      text.append(" ", go);
    }
    v.details.replaceChildren(el("strong", "", o.label), text, facts);
    return;
  }
  const about = o && explain(o);
  v.details.hidden = !about;
  if (!o || !about) return v.details.replaceChildren();
  const [what, section] = about;
  const text = el("p", "", what);
  if (section && v.host.tuiSection) {
    const go = el("button", "run-hint-link", section);
    go.type = "button";
    go.title = `Open the TUI on its ${section} section`;
    go.addEventListener("click", () => v.host.tuiSection?.(section, v.state.bidsDir));
    text.append(" Set in ", go, ".");
  }
  v.details.replaceChildren(el("strong", "", o.label), text);
}

export function stepItem(v: RunView, step: Step | undefined, outputs: Output[], shown: Set<string | undefined>, compared: Set<string>): HTMLElement {
  const state = !step ? "done" : step.stopped ? "stopped" : step.failed ? "failed" : step.seconds === undefined ? "running" : step.cached ? "cached" : "done";
  const item = el("li", `run-step ${state}`);
  const head = el("div", "run-step-head");
  const mark = el("span", state === "running" ? "run-spinner" : "run-dot");
  const label = el("span", "run-step-label", step?.label ?? "Other outputs");
  const time = el("span", "run-step-time", !step ? "" : step.stopped ? "stopped" : step.failed ? "did not finish" : step.cached ? "cached" : step.seconds === undefined ? "" : seconds(step.seconds));
  if (step?.cached && step.was) {
    time.append(el("span", "run-step-was", ` · ${seconds(step.was)}`));
    time.title = `Reused from an earlier run; it took ${seconds(step.was)} then`;
  }
  head.append(mark, label, time);
  if (step && v.state.runs.length > 1) head.title = step.run;
  // A failed step: why, in a pop-over (the grid's: every shown run that failed there).
  if (step?.failed) {
    const list = () => (v.mode === "grid" ? failuresAt(v, step.step) : failuresOf(v, step.run, step.step));
    if (list().length) {
      const why = el("button", "run-step-why");
      why.type = "button";
      why.title = "Why it failed";
      why.setAttribute("aria-haspopup", "dialog");
      why.append(label, time);
      time.textContent = "failed · why?";
      why.addEventListener("click", (e) => {
        e.stopPropagation();
        openFailures(v, why, list());
      });
      head.replaceChildren(mark, why);
    }
  }
  item.append(head);
  if (outputs.length) {
    const list = el("ul", "run-step-outputs");
    list.append(...groupOutputs(outputs).map((g) => v.outputRow(g, shown, compared)));
    item.append(list);
  }
  return item;
}

/** One output (or one per-echo group) as a row: icon, name, echo chips (and coil chips), badges, actions. */
export function outputRow(v: RunView, group: OutputGroup, shown: Set<string | undefined>, compared: Set<string>): HTMLElement {
  const { outputs, label, key } = group;
  const echoes = echoesOf(outputs);
  const coils = coilsOf(outputs);
  const isEchoGroup = outputs.length > 1 && outputs.every((o) => echoOf(o.path) !== undefined);
  const picked = isEchoGroup ? (v.echoes.get(key) ?? echoes[0]!) : undefined;
  const pickedCoil = coils.length > 1 ? (v.coils.get(key) ?? coils[0]) : undefined;
  const at = (echo: number | undefined, coil: number | undefined) => nearestEcho(outputs, echo, coil) ?? outputs[0];
  const current = outputs.find((o) => shown.has(o.path));
  const inCompare = outputs.some((o) => compared.has(o.path));
  const main = isEchoGroup ? at(picked, pickedCoil) : outputs[0];
  const final = main.kind === "chi" && main.published;
  const isMask = main.kind === "mask";
  const maskOn = isMask && v.masks.findIndex((m) => m.path === main.path);
  const row = el("li", `run-output${current && !v.compared.length ? " current" : ""}${inCompare ? " compared" : ""}${final ? " final" : ""}`);
  row.dataset.kind = main.kind;
  row.dataset.label = label;
  // Right-click: its run's menu (Run… and the rest), as on the run's tile.
  row.addEventListener("contextmenu", (event) => {
    if (!main.run) return;
    event.preventDefault();
    v.runContext(main.run, row, event);
  });
  const open = el("button", "run-output-main");
  open.type = "button";
  open.title = `${shownPaths(main.path)}${NIFTI.test(main.path) ? `\n${isMask ? "Click: on or off over the image" : "Click: show"} · Ctrl/Shift-click: side by side` : ""}`;
  const icon = el("span", "run-output-icon");
  const on = typeof maskOn === "number" && maskOn >= 0;
  if (isMask) {
    icon.classList.toggle("on", on);
    if (on) icon.style.color = `var(--mask-${MASK_COLOURS[maskOn % MASK_COLOURS.length]})`;
    icon.innerHTML = on
      ? '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8" fill="currentColor" fill-opacity=".55"/></svg>'
      : '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8"/></svg>';
    open.setAttribute("aria-pressed", String(on));
  } else {
    icon.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="4" y="4" width="16" height="16" rx="3"/><path d="M4 12h16M12 4v16" opacity=".5"/></svg>';
  }
  open.append(icon, el("span", "run-output-label", isEchoGroup ? `${label} · ${groupCount(echoes.length, coils.length)}` : label));
  if (final) open.append(el("span", "run-badge accent", "χ map"));
  else if (main.published) open.append(el("span", "run-badge", "result"));
  open.addEventListener("click", (event) => {
    if (v.mode === "grid" && !v.gridArea.hidden && NIFTI.test(main.path)) return v.gridPick(main, isEchoGroup ? picked : undefined, event);
    return NIFTI.test(main.path) ? v.pick(main, event) : v.host.openFile(main.path);
  });
  row.append(open);
  const tools = el("span", "run-output-tools");
  if (isEchoGroup) {
    const chips = el("span", "run-echoes");
    const showing = outputs.find((o) => shown.has(o.path));
    for (const e of echoes) {
      const o = at(e, pickedCoil);
      const chip = el("button", `run-echo${showing && echoOf(showing.path) === e ? " current" : ""}`, String(e));
      chip.type = "button";
      chip.title = pickedCoil !== undefined ? `Echo ${e}, coil ${coilOf(o.path)}` : `Echo ${e}`;
      chip.addEventListener("click", (event) => {
        v.echoes.set(key, e);
        if (v.mode === "grid" && !v.gridArea.hidden) return v.gridPick(o, e, event);
        v.pick(o, event);
      });
      chips.append(chip);
    }
    // Uncombined coils: which coil's images the echo chips show.
    if (coils.length > 1) {
      const coilChips = el("span", "run-coils");
      coilChips.role = "group";
      coilChips.setAttribute("aria-label", "Receive coil");
      for (const c of coils) {
        const o = at(picked, c);
        const chip = el("button", `run-echo run-coil${showing && coilOf(showing.path) === c ? " current" : ""}`, `c${c}`);
        chip.type = "button";
        chip.title = `Coil ${c}${picked !== undefined ? `, echo ${echoOf(o.path)}` : ""}`;
        chip.addEventListener("click", (event) => {
          v.coils.set(key, c);
          if (v.mode === "grid" && !v.gridArea.hidden) return v.gridPick(o, echoOf(o.path), event);
          v.pick(o, event);
        });
        coilChips.append(chip);
      }
      chips.append(coilChips);
    }
    row.append(chips);
  }
  // Tune: only the Masking step's own mask, which its settings make.
  if (isMask && main.step === "mask" && NIFTI.test(main.path) && v.host.tuneMask) {
    const tune = el("button", "run-tune", "Tune");
    tune.type = "button";
    tune.title = "Load this run's settings into the TUI's Masking section and preview its mask beside it";
    tune.addEventListener("click", () => v.host.tuneMask?.(v.state, main.run));
    tools.append(tune);
  }
  const tab = el("button", "run-open");
  tab.type = "button";
  tab.title = `Open ${main.path.split("/").pop()} in a tab of its own`;
  tab.setAttribute("aria-label", tab.title);
  tab.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M14 4h6v6M20 4l-8 8"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/></svg>';
  tab.addEventListener("click", () => (v.host.openOwnTab ?? v.host.openFile)(main.path));
  tools.append(tab);
  row.append(tools);
  return row;
}

/** Run `run`'s input images, as outputs of its Load step: magnitude and phase per echo (and per
 * coil, uncombined), and
 * the maps it was given (a mask edited by hand, a T1w image). Read once. */
export function inputsOf(v: RunView, run: string): Output[] {
  const known = v.inputs.get(run);
  if (known) return known;
  // A multi-orientation group has no inputs of its own (its members do).
  if (v.isGroup(run)) return [];
  // Its images as QSMxT's report lists them (`dataset.inspect`), else as its folder has them.
  // Uncombined coils: every coil's images (the report's `phase`/`magnitude` are the first coil's).
  const images = v.report()?.runs.find((r) => r.key === run)?.images;
  const files = images?.coils?.length
    ? { phase: images.coils.flatMap((c) => c.phase), magnitude: images.coils.flatMap((c) => c.magnitude) }
    : images ?? runFiles(v.host.vfs, v.state.bidsDir, run);
  const input = (path: string, kind: string, label: string): Output => ({ run, step: "load", path, kind, label, units: null, published: false, input: true });
  const out = [
    ...files.phase.map((p) => input(p, "phase", "Phase (input)")),
    ...files.magnitude.map((p) => input(p, "magnitude", "Magnitude (input)")),
  ];
  const mask = customMasks(v.host.vfs, v.state.bidsDir).get(run);
  if (mask) out.push(input(mask, "mask", "Custom mask (input)"));
  const anat = (files.magnitude[0] ?? files.phase[0] ?? "").replace(/\/[^/]*$/, "");
  const subject = subjectOf(run);
  try {
    for (const [name] of v.host.vfs.list(anat)) {
      if (/_T1w\.nii(\.gz)?$/.test(name) && subject && name.startsWith(subject)) out.push(input(`${anat}/${name}`, "magnitude", "T1w (input)"));
    }
  } catch {}
  v.inputs.set(run, out);
  return out;
}

/** The grid: an output chosen in the sidebar is what every tile shows; a mask, their outline. */
export function gridPick(v: RunView, output: Output, echo?: number, event?: MouseEvent): void {
  if (!v.grid) return;
  const source = output.input ? "" : v.srcOf(output);
  const plain = !(event && (event.ctrlKey || event.metaKey || event.shiftKey)) && output.kind !== "mask";
  // The output chosen in its source (gridColumn's rule): recorded first, so the source shown follows.
  const coil = coilOf(output.path);
  if (plain) v.ui.picks.set(v.state.sources ? source : "", { label: output.label, echo, coil });
  if (v.state.sources) v.setActive(source);
  // Ctrl/Shift-click: a column beside the ones shown (another output, echo or pipeline).
  if (event && (event.ctrlKey || event.metaKey || event.shiftKey)) v.grid.toggleColumn(output.label, echo, source, coil);
  else if (output.kind === "mask") v.grid.setOverlay(v.grid.choice.overlay === output.label ? undefined : output.label, source);
  else v.grid.setOutput(output.label, echo, source, coil);
  v.renderSteps();
}
