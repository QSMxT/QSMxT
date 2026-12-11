/**
 * Results sets that build on other results sets (QSMxT#697): the Run modal's form for a building
 * block (`compose.offers`; `qsmxt run … --pipeline <p> --from need=slug`),
 * and the pills that say a set's sources changed or are gone.
 */
import { el } from "../app/dom.ts";
import type { NeedChoice, Offer, Reconstruction } from "../protocol/index.ts";
import { runLabel } from "./runhead.ts";
import { alsoComputes, composeArgs, needsOf } from "./composeargs.ts";

/** "Segmentation" → "segmentation"; SWI, R2\* and χ-separation as they are. */
export const lower = (label: string) => label.replace(/^[A-Z][a-z]/, (m) => m.toLowerCase());

/** A run sheet's form (the Run modal's right side): its fields, the command it makes, and whether it can run. */
export interface SheetForm {
  element: HTMLElement;
  /** The `qsmxt` arguments as chosen. */
  args(): string[];
  ready(): boolean;
  /** Its first field focused. */
  focus(): void;
}

/** One offer's form: its name, method, where each need comes from; `changed` after each change. */
export function composeForm(bids: string, offer: Offer, runs: string[], changed: () => void): SheetForm {
  const form = el("div", "compose-form");
  const chosen = new Map<string, string[]>();
  const name = el("input", "ask-input");
  name.type = "text";
  name.value = offer.suggested_name;
  name.setAttribute("aria-label", "Name");
  form.append(field("Name", name));
  let method: string | undefined;
  if (offer.method_flag && offer.methods.length) {
    const select = el("select", "compose-select");
    select.setAttribute("aria-label", "Method");
    for (const m of offer.methods) {
      const option = el("option", "", m.available ? m.label : `${m.label} (${m.reason ?? "cannot run here"})`);
      option.value = m.id;
      option.disabled = !m.available;
      if (m.reason) option.title = m.reason;
      select.append(option);
    }
    method = offer.methods.find((m) => m.available)?.id;
    if (method) select.value = method;
    select.addEventListener("change", () => { method = select.value; needRows(); update(); });
    form.append(field("Method", select));
  }
  // The method's needs, a row each; a choice the user made is kept where the new rows offer it.
  const needsBox = el("div", "compose-form compose-needs");
  const touched = new Set<string>();
  function needRows(): void {
    const kept = new Map(chosen);
    chosen.clear();
    needsBox.replaceChildren(...needsOf(offer, method).map((need) => {
      const was = kept.get(need.need);
      const start = was && touched.has(need.need) ? { ...need, chosen: was } : need;
      return needRow(start, chosen, () => { touched.add(need.need); update(); });
    }));
  }
  needRows();
  form.append(needsBox);
  if (runs.length) form.append(field("Runs", el("span", "compose-text", runs.map(runLabel).join(", "))));
  // What the run makes besides the pipeline's own outputs, said plainly.
  const computes = el("p", "compose-text compose-computes");
  form.append(computes);
  function update(): void {
    computes.textContent = alsoComputes(needsOf(offer, method), chosen);
    computes.hidden = !computes.textContent;
    changed();
  }
  name.addEventListener("input", update);
  const sheet: SheetForm = {
    element: form,
    args: () => composeArgs(bids, offer, name.value.trim(), method, chosen, runs),
    ready: () => offer.available && !!name.value.trim() && (!offer.method_flag || !offer.methods.length || !!method)
      && needsOf(offer, method).every((n) => (chosen.get(n.need) ?? []).length > 0 || (!n.required && !n.computable && !n.candidates.length)),
    focus: () => { name.focus(); name.select(); },
  };
  queueMicrotask(update);
  return sheet;
}

export function field(label: string, control: HTMLElement): HTMLElement {
  const row = el("label", "compose-field");
  row.append(el("span", "compose-label", label), control);
  return row;
}

/** Choosing to compute a need in the new set (`--from <need>=compute`). */
const COMPUTE = "compute";
const COMPUTE_LABEL = "Compute in this set";

/**
 * Where one need comes from, always shown: checkboxes (several sets, or computing it), a chooser
 * (its sets, and computing it), or a line when there is one way.
 */
function needRow(need: NeedChoice, chosen: Map<string, string[]>, changed: () => void): HTMLElement {
  const label = need.label;
  // A set of another chain than the one this builds on is labelled so: it is used only when chosen.
  // (χ itself is what the chain starts from: its sets are not labelled.)
  const shown = (c: { name: string; same_chain: boolean }) => (c.same_chain || need.need === "chi" ? c.name : `from ${c.name} (another χ)`);
  const options = [...need.candidates.map((c) => ({ value: c.slug, name: shown(c) })), ...(need.computable ? [{ value: COMPUTE, name: COMPUTE_LABEL }] : [])];
  const known = new Set(options.map((o) => o.value));
  const start = need.chosen.filter((x) => known.has(x));
  if (need.many && options.length > 1) {
    // Computing it and taking it from sets exclude each other.
    const picked = new Set(start);
    const boxes = new Map<string, HTMLInputElement>();
    const record = () => chosen.set(need.need, options.map((o) => o.value).filter((v) => picked.has(v)));
    record();
    const list = el("div", "compose-checks");
    for (const o of options) {
      const item = el("label", "compose-check");
      const box = el("input");
      box.type = "checkbox";
      box.checked = picked.has(o.value);
      boxes.set(o.value, box);
      box.addEventListener("change", () => {
        if (box.checked) {
          if (o.value === COMPUTE) picked.clear();
          else picked.delete(COMPUTE);
          picked.add(o.value);
        } else picked.delete(o.value);
        for (const [v, b] of boxes) b.checked = picked.has(v);
        record();
        changed();
      });
      item.append(box, el("span", "", o.name));
      list.append(item);
    }
    const row = el("div", "compose-field");
    row.append(el("span", "compose-label", label), list);
    return row;
  }
  if (options.length <= 1) {
    const only = options[0];
    chosen.set(need.need, only ? [only.value] : []);
    const text = !only ? "None yet" : only.value === COMPUTE ? "Computed in this set" : only.name;
    return field(label, el("span", `compose-text${only ? "" : " muted"}`, text));
  }
  const select = el("select", "compose-select");
  select.setAttribute("aria-label", label);
  for (const o of options) {
    const option = el("option", "", o.name);
    option.value = o.value;
    select.append(option);
  }
  select.value = start[0] ?? options[0].value;
  const set = () => chosen.set(need.need, [select.value]);
  set();
  select.addEventListener("change", () => { set(); changed(); });
  return field(label, select);
}

/** A set's sources changed ("Stale", amber) or are gone ("Orphaned", grey): its pills, with why. */
export function sourcePills(info: Reconstruction | undefined): HTMLElement[] {
  const pills: HTMLElement[] = [];
  for (const state of ["stale", "orphaned"] as const) {
    const of = (info?.sources ?? []).filter((s) => s.state === state);
    if (!of.length) continue;
    const pill = el("span", `source-pill ${state}`, state === "stale" ? "Stale" : "Orphaned");
    pill.title = of.map((s) => s.detail ?? `${s.name ?? s.slug} (${s.need})`).join("\n");
    pills.push(pill);
  }
  return pills;
}

/** Whether a set's sources have changed since it ran. */
export const isStale = (info: Reconstruction | undefined) => !!info?.sources.some((s) => s.state === "stale");
