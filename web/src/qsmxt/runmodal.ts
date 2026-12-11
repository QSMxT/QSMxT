/**
 * The Run modal: every way to run something on the runs or results sets right-clicked (or a
 * dataset, from the Pipelines tab or a Run… button). On the left, what can run: the QSM
 * pipelines (QSMxT's defaults, the saved ones, the toolbox reproductions) and the building
 * blocks `compose.offers` gives, those that cannot run greyed with why; on the right, the chosen
 * one's sheet (its name, sources and settings, the command it runs) and Run.
 */
import { el } from "../app/dom.ts";
import type { Call } from "../backend/api.ts";
import type { Offers } from "../protocol/index.ts";
import { composeForm, field, type SheetForm } from "./compose.ts";
import { savedPipelines, shortNames, type SavedPipeline } from "./pipelines.ts";
import type { ValidateReport } from "./recognise.ts";
import { menuAnchor, runLabel } from "./runhead.ts";
import { blockChoices, DEFAULTS_KEY, nextChoice, pipelineArgs, pipelineChoices, startChoice, toolboxOf, type PipelineChoice, type RunChoice } from "./runchoices.ts";
import { lineOf } from "./split.ts";
import "./runmodal.css";

export interface RunModalHost {
  /** A protocol v1 request (`pipelines.list`). */
  call: Call;
  /** Runs a qsmxt command line in a job tab of its own. */
  command(line: string): unknown;
  /** New pipeline…: designed in a TUI tab of its own, planned on `bids`. */
  newPipeline(bids?: string): void;
  /** `compose.offers` (none on a server without it: no building blocks). */
  offers?(bids: string, sets: string[], runs?: string[]): Promise<Offers>;
  /** A dataset's `qsmxt validate` report, once it has one. */
  report(bids: string): ValidateReport | undefined;
  /** The BIDS datasets there are (page paths), for the dataset chooser. */
  datasets(): string[];
}

/** What to run on. */
export interface RunTarget {
  /** The dataset. */
  bids: string;
  /** Its runs (keys or `--include` patterns); none: every run. */
  runs?: string[];
  /** The results sets to build on (their slugs); none: the runs' inputs. */
  sets?: string[];
  /** The sets' names, for the title. */
  setNames?: string[];
  /** The choice to start on (runchoices.ts keys). */
  pick?: string;
  /** Offer the other datasets (the Pipelines tab: a pipeline run on a dataset chosen here). */
  chooseDataset?: boolean;
}

/** How long a lookup may take before the modal shows the list without it. */
const LOOKUP_MS = 4000;

const withTimeout = <T>(p: Promise<T>, fallback: T): Promise<T> =>
  Promise.race([p.catch(() => fallback), new Promise<T>((ok) => setTimeout(() => ok(fallback), LOOKUP_MS))]);

const datasetName = (bids: string) => bids.replace(/^\/data\/?/, "") || bids;

/** The title's "on …": the run, the runs, the sets, or the dataset. */
function onWhat(t: RunTarget): string {
  const runs = t.runs ?? [];
  if (t.setNames?.length) return t.setNames.length > 2 ? `${t.setNames.length} results sets` : t.setNames.join(" and ");
  if (runs.length === 1) return runLabel(runs[0].replace(/_\*$/, ""));
  if (runs.length > 1) return `${runs.length} runs`;
  return datasetName(t.bids);
}

/** Opens the Run modal on `target`. */
export function openRunModal(host: RunModalHost, target: RunTarget): void {
  document.querySelector(".layout-popup")?.remove();
  document.querySelector("dialog.run-modal")?.remove();
  // Focus goes back where it was: the button that opened it, else what the menu was opened on.
  const active = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : undefined;
  const inMenu = !!active?.closest(".layout-popup");
  const returnTo = !active || inMenu ? menuAnchor() : active;
  const dialog = el("dialog", "ask run-modal");
  dialog.setAttribute("aria-label", "Run");
  const title = el("h3", "run-modal-title");
  const head = el("div", "run-modal-head");
  head.append(title);
  const list = el("div", "run-modal-list");
  list.role = "listbox";
  list.setAttribute("aria-label", "What to run");
  const sheetBox = el("div", "run-modal-sheet");
  const command = el("code", "compose-command run-modal-command");
  const body = el("div", "run-modal-body");
  body.append(list, sheetBox);
  const buttons = el("div", "ask-buttons run-modal-buttons");
  const newPipeline = el("button", "quiet run-modal-new", "New pipeline…");
  newPipeline.type = "button";
  newPipeline.title = "A pipeline of your own, designed in a TUI tab of its own (planned on this dataset)";
  const cancel = el("button", "", "Cancel");
  cancel.type = "button";
  const run = el("button", "primary", "Run");
  run.type = "button";
  buttons.append(newPipeline, cancel, run);
  dialog.append(head, body, command, buttons);

  let t: RunTarget = target;
  let choices: RunChoice[] = [];
  let current: RunChoice | undefined;
  let sheet: SheetForm | undefined;
  let library: SavedPipeline[] = [];
  let own: SavedPipeline[] = [];
  let blocks: RunChoice[] | "looking" | "none" = host.offers ? "looking" : "none";
  /** Which load the lists come from (a dataset chosen again starts another). */
  let generation = 0;
  /** A choice made here (a click, the arrow keys, a field changed): the lists arriving keep it. */
  let userChose = false;

  if (target.chooseDataset) {
    const all = host.datasets();
    if (all.length > 1) {
      const select = el("select", "compose-select run-modal-dataset");
      select.setAttribute("aria-label", "Dataset");
      for (const d of all) {
        const option = el("option", "", datasetName(d));
        option.value = d;
        select.append(option);
      }
      select.value = target.bids;
      select.addEventListener("change", () => {
        t = { ...t, bids: select.value, runs: [], sets: [], setNames: [], pick: current?.key };
        userChose = false;
        load();
      });
      head.append(field("Dataset", select));
    }
  }

  function toolbox() {
    return toolboxOf(host.report(t.bids)?.runs ?? [], t.runs ?? []);
  }

  /** The list drawn again from what is known, the choice kept where it still is. */
  function render(focus = false): void {
    const pipelines = pipelineChoices(library, own, toolbox(), shortNames);
    choices = [...pipelines, ...(Array.isArray(blocks) ? blocks : [])];
    // Until one is chosen here, the one asked for (it may be listed only once the lookups come).
    const wanted = userChose ? current?.key : t.pick;
    // On results sets, a building block first (a QSM pipeline starts from the runs' inputs).
    const next = startChoice(choices, wanted, t.sets?.length ? "Building blocks" : undefined);
    const rows: HTMLElement[] = [];
    let section = "";
    for (const c of choices) {
      if (c.section !== section) {
        section = c.section;
        rows.push(el("div", "run-modal-section", section));
      }
      rows.push(option(c));
    }
    if (blocks === "looking") rows.push(el("div", "run-modal-section", "Building blocks"), el("div", "run-modal-looking muted", "Looking…"));
    list.replaceChildren(...rows);
    if (next && next.key !== current?.key) choose(next, false);
    else markCurrent();
    if (focus) list.querySelector<HTMLElement>(".run-modal-option.on")?.focus();
  }

  function option(c: RunChoice): HTMLElement {
    const b = el("button", `run-modal-option${c.available ? "" : " unavailable"}`);
    b.type = "button";
    b.role = "option";
    b.dataset.key = c.key;
    b.append(el("span", "run-modal-label", c.label));
    if (!c.available && c.reason) {
      b.append(el("small", "run-modal-reason", c.reason));
      b.title = c.reason;
    } else if (c.kind === "pipeline" && c.description && c.description !== c.label) b.title = c.description;
    b.setAttribute("aria-disabled", String(!c.available));
    b.addEventListener("click", () => { userChose = true; choose(c, true); });
    return b;
  }

  function markCurrent(): void {
    for (const b of list.querySelectorAll<HTMLElement>(".run-modal-option")) {
      const on = b.dataset.key === current?.key;
      b.classList.toggle("on", on);
      b.setAttribute("aria-selected", String(on));
      b.tabIndex = on ? 0 : -1;
    }
  }

  function choose(c: RunChoice, focus: boolean): void {
    current = c;
    markCurrent();
    const runs = t.runs ?? [];
    sheet = c.kind === "block" ? composeForm(t.bids, c.offer, runs, update) : pipelineForm(t.bids, c, runs, host.report(t.bids)?.runs.length, update);
    const heading = el("h4", "run-modal-sheet-title", c.kind === "block" ? `Run ${c.label}` : `Run ${c.name}`);
    const parts: HTMLElement[] = [heading];
    if (!c.available) parts.push(el("p", "run-modal-why", c.reason ?? "It cannot run on these runs."));
    parts.push(sheet.element);
    sheetBox.replaceChildren(...parts);
    update();
    if (focus) list.querySelector<HTMLElement>(".run-modal-option.on")?.focus();
  }

  function update(): void {
    title.textContent = `Run on ${onWhat(t)}`;
    if (!sheet || !current) {
      command.textContent = "";
      run.disabled = true;
      return;
    }
    command.textContent = lineOf(sheet.args());
    run.disabled = !current.available || !sheet.ready();
    run.title = !current.available ? current.reason ?? "" : run.disabled ? "Choose where each input comes from, and a name" : command.textContent;
  }

  function load(): void {
    const mine = ++generation;
    library = [];
    own = [];
    blocks = host.offers ? "looking" : "none";
    current = undefined;
    sheet = undefined;
    render(true);
    void Promise.all([withTimeout(savedPipelines(host.call), []), withTimeout(savedPipelines(host.call, t.bids), [])]).then(([lib, ds]) => {
      if (mine !== generation) return;
      library = lib;
      own = ds;
      render(list.contains(document.activeElement));
    });
    if (host.offers) {
      void withTimeout(host.offers(t.bids, t.sets ?? [], t.runs ?? []).then((o) => blockChoices(o.offers)), [] as RunChoice[]).then((b) => {
        if (mine !== generation) return;
        blocks = b;
        render(list.contains(document.activeElement));
      });
    }
  }

  const close = () => {
    generation++;
    dialog.close();
    dialog.remove();
    if (returnTo?.isConnected) returnTo.focus();
  };
  const go = () => {
    if (run.disabled || !sheet) return;
    const line = lineOf(sheet.args());
    close();
    void host.command(line);
  };
  list.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp" && e.key !== "Home" && e.key !== "End") return;
    e.preventDefault();
    const at = choices.findIndex((c) => c.key === current?.key);
    const i = e.key === "Home" ? 0 : e.key === "End" ? choices.length - 1 : nextChoice(choices, at, e.key === "ArrowDown" ? 1 : -1);
    if (!choices[i]) return;
    userChose = true;
    choose(choices[i], true);
  });
  // Enter runs (from the list or a text field; a button or a chooser keeps its own Enter).
  dialog.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || e.isComposing) return;
    const on = e.target as HTMLElement;
    const field = on instanceof HTMLInputElement && on.type !== "checkbox";
    if (!on.classList.contains("run-modal-option") && !field) return;
    e.preventDefault();
    go();
  });
  sheetBox.addEventListener("input", () => { userChose = true; });
  cancel.addEventListener("click", close);
  run.addEventListener("click", go);
  newPipeline.addEventListener("click", () => { close(); host.newPipeline(t.bids); });
  dialog.addEventListener("cancel", (e) => { e.preventDefault(); close(); });
  dialog.addEventListener("click", (e) => { if (e.target === dialog) close(); });
  document.body.append(dialog);
  dialog.showModal();
  load();
}

/** A QSM pipeline's form: the name its results are kept under, what it is, and the runs. */
function pipelineForm(bids: string, c: PipelineChoice, runs: string[], total: number | undefined, changed: () => void): SheetForm {
  const form = el("div", "compose-form");
  const name = el("input", "ask-input");
  name.type = "text";
  name.setAttribute("aria-label", "Name");
  if (c.key === DEFAULTS_KEY) name.placeholder = "QSMxT results (derivatives/qsmxt)";
  else name.value = c.name;
  form.append(field("Name", name));
  if (c.description && c.description !== c.name) form.append(field("Pipeline", el("span", "compose-text compose-wrap", c.description)));
  const which = runs.length ? runs.map((r) => runLabel(r.replace(/_\*$/, ""))).join(", ") : total ? `All ${total} run${total === 1 ? "" : "s"}` : "Every run";
  form.append(field("Runs", el("span", "compose-text compose-wrap", which)));
  name.addEventListener("input", changed);
  return {
    element: form,
    args: () => pipelineArgs(bids, c, name.value, runs),
    ready: () => c.available,
    focus: () => name.focus(),
  };
}
