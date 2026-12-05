/**
 * Results sets that build on other results sets (QSMxT#697): a set's "Run on this…" entries
 * (`compose.offers`), the sheet that runs one (`qsmxt run … --pipeline <p> --from need=slug`),
 * and the pills that say a set's sources changed or are gone.
 */
import { el } from "../app/dom.ts";
import type { NeedChoice, Offer, Offers, Reconstruction } from "../protocol/index.ts";
import { popupMenu, runLabel, type MenuEntry } from "./runhead.ts";
import { lineOf } from "./split.ts";
import { composeArgs } from "./composeargs.ts";

export interface ComposeHost {
  /** `compose.offers` on dataset `bids` for these sets (their slugs). */
  offers(bids: string, sets: string[]): Promise<Offers>;
  /** Runs a qsmxt command line (its job, its variant clash asked about). */
  command(line: string): Promise<number | undefined>;
}

/** "Segmentation" → "segmentation"; SWI, R2\* and χ-separation as they are. */
const lower = (label: string) => label.replace(/^[A-Z][a-z]/, (m) => m.toLowerCase());

/**
 * A set's (or several sets') "Run on this…" entries: one `compose.offers` call, an entry per
 * pipeline, those that cannot run greyed with why. `runs`: only these runs (a tile's).
 */
export async function offerEntries(host: ComposeHost, bids: string, sets: string[], runs: string[] = []): Promise<MenuEntry[]> {
  let got: Offers;
  try {
    got = await host.offers(bids, sets);
  } catch (error) {
    console.warn("compose.offers", error);
    return [];
  }
  if (!got.offers.length) return [];
  const head = sets.length > 1 ? `Run on these ${sets.length}…` : "Run on this…";
  return [[head, null], ...got.offers.map((o): MenuEntry => [`Run ${lower(o.label)}…`, () => composeSheet(host, bids, o, runs),
    { disabled: !o.available, title: o.available ? undefined : o.reason ?? undefined }])];
}

/**
 * A menu with a set's "Run on this…" entries before its removing ones. The menu shows at once when
 * the offers come quickly; otherwise it shows without them and is redrawn when they come.
 */
export function popupWithOffers(anchor: HTMLElement, items: MenuEntry[], at: MouseEvent | undefined, load: Promise<MenuEntry[]> | undefined): void {
  if (!load) return popupMenu(anchor, items, at);
  const merged = (extra: MenuEntry[]) => {
    const i = items.findIndex(([, , o]) => o?.danger);
    return i < 0 ? [...items, ...extra] : [...items.slice(0, i), ...extra, ...items.slice(i)];
  };
  let extra: MenuEntry[] | undefined;
  const quick = new Promise((ok) => setTimeout(ok, 250));
  void Promise.race([load.then((e) => { extra = e; }), quick]).then(() => {
    if (extra) return popupMenu(anchor, merged(extra), at);
    popupMenu(anchor, merged([["Run on this…", null], ["Looking…", () => {}, { disabled: true }]]), at);
    const shown = document.querySelector(".layout-popup");
    void load.then((e) => { if (shown?.isConnected) popupMenu(anchor, merged(e), at); });
  });
}

/** The sheet for one offer: its name, method, where each need comes from, and Run. */
export function composeSheet(host: ComposeHost, bids: string, offer: Offer, runs: string[] = []): void {
  const dialog = el("dialog", "ask compose-sheet");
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
    select.addEventListener("change", () => { method = select.value; update(); });
    form.append(field("Method", select));
  }
  for (const need of offer.needs) form.append(needRow(need, chosen, () => update()));
  if (runs.length) form.append(field("Runs", el("span", "compose-text", runs.map(runLabel).join(", "))));
  const command = el("code", "compose-command");
  const buttons = el("div", "ask-buttons");
  const cancel = el("button", "", "Cancel");
  cancel.type = "button";
  const run = el("button", "primary", "Run");
  run.type = "button";
  buttons.append(cancel, run);
  dialog.append(el("h3", "compose-title", `Run ${lower(offer.label)}`), form, command, buttons);
  const args = () => composeArgs(bids, offer, name.value.trim(), method, chosen, runs);
  const ready = () => !!name.value.trim() && (!offer.method_flag || !offer.methods.length || !!method)
    && offer.needs.every((n) => !n.required || (chosen.get(n.need) ?? []).length > 0);
  function update(): void {
    command.textContent = lineOf(args());
    run.disabled = !ready();
  }
  update();
  name.addEventListener("input", update);
  const close = () => {
    dialog.close();
    dialog.remove();
  };
  cancel.addEventListener("click", close);
  run.addEventListener("click", () => {
    if (!ready()) return;
    const line = lineOf(args());
    close();
    void host.command(line);
  });
  name.addEventListener("keydown", (e) => { if (e.key === "Enter" && ready()) run.click(); });
  dialog.addEventListener("cancel", (e) => { e.preventDefault(); close(); });
  dialog.addEventListener("click", (e) => { if (e.target === dialog) close(); });
  document.body.append(dialog);
  dialog.showModal();
  name.focus();
  name.select();
}

function field(label: string, control: HTMLElement): HTMLElement {
  const row = el("label", "compose-field");
  row.append(el("span", "compose-label", label), control);
  return row;
}

/** Where one need comes from: checkboxes (several), plain text (one, required), or a chooser. */
function needRow(need: NeedChoice, chosen: Map<string, string[]>, changed: () => void): HTMLElement {
  const label = `${need.label} from`;
  const candidates = need.candidates;
  if (need.many) {
    const picked = new Set(need.chosen);
    chosen.set(need.need, candidates.filter((c) => picked.has(c.slug)).map((c) => c.slug));
    const list = el("div", "compose-checks");
    for (const c of candidates) {
      const item = el("label", "compose-check");
      const box = el("input");
      box.type = "checkbox";
      box.checked = picked.has(c.slug);
      box.addEventListener("change", () => {
        if (box.checked) picked.add(c.slug);
        else picked.delete(c.slug);
        chosen.set(need.need, candidates.filter((x) => picked.has(x.slug)).map((x) => x.slug));
        changed();
      });
      item.append(box, el("span", "", c.name));
      list.append(item);
    }
    if (!candidates.length) list.append(el("span", "compose-text muted", "none yet"));
    const row = el("div", "compose-field");
    row.append(el("span", "compose-label", label), list);
    return row;
  }
  if (need.required && candidates.length === 1) {
    chosen.set(need.need, [candidates[0].slug]);
    return field(label, el("span", "compose-text", candidates[0].name));
  }
  if (!candidates.length) {
    chosen.set(need.need, []);
    return field(label, el("span", "compose-text muted", need.required ? "none yet" : "from the scan"));
  }
  const select = el("select", "compose-select");
  select.setAttribute("aria-label", label);
  if (!need.required) {
    const scan = el("option", "", "from the scan");
    scan.value = "";
    select.append(scan);
  }
  for (const c of candidates) {
    const option = el("option", "", c.name);
    option.value = c.slug;
    select.append(option);
  }
  select.value = need.chosen[0] ?? (need.required ? candidates[0].slug : "");
  const set = () => chosen.set(need.need, select.value ? [select.value] : []);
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
