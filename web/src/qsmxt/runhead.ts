/**
 * The run view's header controls: the subject/run selector (a searchable list with each run's
 * state, ‹ › and [ ]), and small menus (Download). In-page popovers, in the page's style.
 */
import type { RunStatus } from "./runview.ts";
import { startsSomething } from "../app/ui.ts";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

const MARK: Record<RunStatus, string> = { done: "✓", running: "●", queued: "○", failed: "✗" };

/** A run's name as people read it: `sub-1 · MEGRE`. */
export const runLabel = (run: string) => run.replace(/_/g, " · ");

/** Closes `pop` on a click outside it or Escape; `closed` runs after. */
function dismissible(pop: HTMLElement, anchor: HTMLElement, closed: () => void): () => void {
  const outside = (event: Event) => {
    if (!pop.contains(event.target as Node) && !anchor.contains(event.target as Node)) close();
  };
  const escape = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      close();
      anchor.focus();
    }
  };
  const close = () => {
    pop.remove();
    document.removeEventListener("pointerdown", outside, true);
    document.removeEventListener("keydown", escape, true);
    closed();
  };
  setTimeout(() => {
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", escape, true);
  }, 0);
  return close;
}

/** Places `pop` under `anchor`, inside the window. */
function place(pop: HTMLElement, anchor: HTMLElement, alignRight = false): void {
  document.body.append(pop);
  const box = anchor.getBoundingClientRect();
  const width = pop.offsetWidth;
  const left = alignRight ? box.right - width : box.left;
  pop.style.left = `${Math.max(8, Math.min(left, innerWidth - width - 8))}px`;
  pop.style.top = `${box.bottom + 4}px`;
}

/**
 * One entry of a menu: an action (`[label, run]`, with an optional title, and `disabled`), or a
 * section's header (`[label, null]`).
 */
/** `danger`: removes something (red, after a separator). */
export type MenuEntry = [string, (() => void) | null, { title?: string; disabled?: boolean; danger?: boolean }?];

/** A small menu of actions under `anchor`: actions that start something in the accent colour, no repeats. */
export function popupMenu(anchor: HTMLElement, items: MenuEntry[]): void {
  document.querySelector(".layout-popup")?.remove();
  const menu = el("div", "context-menu layout-popup");
  menu.role = "menu";
  let close = () => {};
  for (const [label, run, opts] of dedupe(items)) {
    if (run === null) {
      menu.append(el("div", "menu-header", label));
      continue;
    }
    if (opts?.danger && !menu.querySelector("button.danger")) menu.append(el("hr"));
    const item = el("button", opts?.danger ? "danger" : startsSomething(label) ? "starts" : "", label);
    item.type = "button";
    item.role = "menuitem";
    if (opts?.title) item.title = opts.title;
    if (opts?.disabled) item.disabled = true;
    item.addEventListener("click", () => {
      close();
      run();
    });
    menu.append(item);
  }
  place(menu, anchor, true);
  close = dismissible(menu, anchor, () => {});
  menu.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
}

/** The entries without a repeated action (headers kept). */
function dedupe(items: MenuEntry[]): MenuEntry[] {
  const seen = new Set<string>();
  return items.filter(([label, run]) => run === null || (!seen.has(label) && !!seen.add(label)));
}

export interface SelectorHost {
  runs(): string[];
  status(run: string): RunStatus;
  selected(): string | undefined;
  pick(run: string): void;
  /** Adds the shown output of `run` beside the current one (compare). */
  compare?(run: string): void;
  /** Whether `run` has a mask edited by hand (marked ●). */
  marked?(run: string): boolean;
}

/** The subject/run selector: ‹ [current ▾] ›, with a searchable list. */
export class RunSelector {
  readonly element = el("div", "run-selector");
  private readonly current = el("button", "run-selector-current");
  private readonly prev = el("button", "run-selector-step", "‹");
  private readonly next = el("button", "run-selector-step", "›");
  private open = false;

  constructor(private readonly host: SelectorHost) {
    for (const [b, title, delta] of [[this.prev, "Previous run ( [ )", -1], [this.next, "Next run ( ] )", 1]] as const) {
      b.type = "button";
      b.title = title;
      b.setAttribute("aria-label", title);
      b.addEventListener("click", () => this.step(delta));
    }
    this.current.type = "button";
    this.current.setAttribute("aria-haspopup", "listbox");
    this.current.addEventListener("click", () => (this.open ? undefined : this.showList()));
    this.element.append(this.prev, this.current, this.next);
    this.render();
  }

  /** The previous (−1) or next (+1) run, wrapping. */
  step(delta: number): void {
    const runs = this.host.runs();
    if (runs.length < 2) return;
    const i = Math.max(0, runs.indexOf(this.host.selected() ?? runs[0]));
    this.host.pick(runs[(i + delta + runs.length) % runs.length]);
  }

  render(): void {
    const runs = this.host.runs();
    const run = this.host.selected() ?? runs[0];
    const several = runs.length > 1;
    this.current.replaceChildren();
    if (run) {
      const status = this.host.status(run);
      this.current.append(el("span", `run-mark ${status}`, MARK[status]), el("span", "run-selector-label", runLabel(run)));
      if (this.host.marked?.(run)) this.current.append(el("span", "run-custom-mask", "●"));
    } else {
      this.current.append(el("span", "run-selector-label", "No runs yet"));
    }
    if (several) this.current.append(el("span", "run-selector-count", `${runs.indexOf(run) + 1} of ${runs.length}`), el("span", "run-selector-caret", "▾"));
    this.current.disabled = !several;
    this.current.title = several ? "Choose the subject and run shown ( [ and ] step through them)" : "The only run of these results";
    this.prev.disabled = this.next.disabled = !several;
  }

  private showList(): void {
    const pop = el("div", "run-selector-pop");
    pop.role = "listbox";
    const search = el("input", "run-selector-search");
    search.type = "search";
    search.placeholder = "Filter runs";
    search.setAttribute("aria-label", "Filter runs");
    const list = el("div", "run-selector-list");
    let close = () => {};
    const fill = () => {
      const needle = search.value.trim().toLowerCase();
      const runs = this.host.runs().filter((r) => !needle || r.toLowerCase().includes(needle));
      list.replaceChildren(...runs.map((r) => {
        const row = el("div", `run-selector-item${r === this.host.selected() ? " current" : ""}`);
        const pick = el("button", "run-selector-pick");
        pick.type = "button";
        pick.role = "option";
        const status = this.host.status(r);
        pick.append(el("span", `run-mark ${status}`, MARK[status]), el("span", "", runLabel(r)));
        if (this.host.marked?.(r)) pick.append(el("span", "run-custom-mask", "● custom mask"));
        pick.title = status;
        pick.addEventListener("click", () => {
          close();
          this.host.pick(r);
        });
        row.append(pick);
        if (this.host.compare && r !== this.host.selected()) {
          const cmp = el("button", "run-selector-compare", "⇆");
          cmp.type = "button";
          cmp.title = `Compare with ${runLabel(r)}: the same output side by side`;
          cmp.setAttribute("aria-label", cmp.title);
          cmp.addEventListener("click", () => {
            close();
            this.host.compare?.(r);
          });
          row.append(cmp);
        }
        return row;
      }));
      if (!runs.length) list.append(el("p", "run-selector-none", "No run matches"));
    };
    search.addEventListener("input", fill);
    search.addEventListener("keydown", (event) => {
      if (event.key === "Enter") list.querySelector<HTMLButtonElement>(".run-selector-pick")?.click();
    });
    pop.append(search, list);
    fill();
    place(pop, this.current);
    this.open = true;
    close = dismissible(pop, this.current, () => { this.open = false; });
    search.focus();
    list.querySelector(".current")?.scrollIntoView({ block: "nearest" });
  }
}

export interface RunFilterHost {
  runs(): string[];
  status(run: string): RunStatus;
  marked?(run: string): boolean;
  changed(): void;
}

/** The BIDS entities a run filter narrows by: the subjects, sessions, acquisitions and runs. */
const ENTITIES: [string, string][] = [["sub", "Subjects"], ["ses", "Sessions"], ["acq", "Acquisitions"], ["run", "Runs"]];
const STATUSES: [string, string][] = [["done", "Done"], ["failed", "Failed"], ["other", "Not run yet"]];

/**
 * Which runs a Grid or Table shows: "All 4 runs ▾", ticking subjects, sessions, acquisitions and
 * runs, and their status (done, failed, a custom mask). Narrows; never selects one.
 */
export class RunFilter {
  readonly element = el("button", "run-head-button run-filter");
  /** The values left out, by entity ("sub", …, and "status"); the custom-mask-only switch. */
  private readonly off = new Map<string, Set<string>>();
  private maskOnly = false;

  constructor(private readonly host: RunFilterHost) {
    this.element.type = "button";
    this.element.setAttribute("aria-haspopup", "dialog");
    this.element.title = "Which runs show: by subject, session, acquisition, run and status";
    this.element.addEventListener("click", () => this.showPop());
    this.render();
  }

  private value(run: string, entity: string): string {
    return run.split("_").find((t) => t.startsWith(`${entity}-`))?.slice(entity.length + 1) ?? "";
  }

  private statusOf(run: string): string {
    const s = this.host.status(run);
    return s === "done" || s === "failed" ? s : "other";
  }

  /** Whether run `run` shows. */
  shows(run: string): boolean {
    if (this.maskOnly && !this.host.marked?.(run)) return false;
    if (this.off.get("status")?.has(this.statusOf(run))) return false;
    return ENTITIES.every(([e]) => !this.off.get(e)?.has(this.value(run, e)));
  }

  /** The runs that show. */
  shown(): string[] {
    return this.host.runs().filter((r) => this.shows(r));
  }

  get narrowed(): boolean {
    return this.maskOnly || [...this.off.values()].some((s) => s.size > 0);
  }

  render(): void {
    const all = this.host.runs().length;
    const n = this.shown().length;
    // How they went, when it matters: failed or still running.
    const statuses = this.shown().map((r) => this.host.status(r));
    const failed = statuses.filter((s) => s === "failed").length;
    const running = statuses.filter((s) => s === "running" || s === "queued").length;
    const how = [failed ? `${failed} failed` : "", running ? `${running} running` : ""].filter(Boolean).join(" · ");
    this.element.textContent = `${this.narrowed ? `${n} of ${all} runs` : `All ${all} run${all === 1 ? "" : "s"}`}${how ? ` · ${how}` : ""} ▾`;
    this.element.classList.toggle("on", this.narrowed);
  }

  private close: (() => void) | undefined;

  private showPop(): void {
    if (this.close) return this.close();
    const pop = el("div", "run-selector-pop run-filter-pop");
    pop.role = "dialog";
    pop.setAttribute("aria-label", "Which runs show");
    const runs = this.host.runs();
    const changed = () => {
      this.render();
      this.host.changed();
      fill();
    };
    const group = (title: string, key: string, values: [string, string, number][]) => {
      const box = el("fieldset", "run-filter-group");
      box.append(el("legend", "", title));
      const off = this.off.get(key) ?? new Set<string>();
      this.off.set(key, off);
      for (const [value, label, count] of values) {
        const row = el("label", "run-filter-item");
        const check = el("input");
        check.type = "checkbox";
        check.checked = !off.has(value);
        check.addEventListener("change", () => {
          if (check.checked) off.delete(value);
          else off.add(value);
          changed();
        });
        row.append(check, el("span", "", label), el("span", "run-filter-count", String(count)));
        box.append(row);
      }
      return box;
    };
    const fill = () => {
      const parts: HTMLElement[] = [];
      for (const [e, title] of ENTITIES) {
        const counts = new Map<string, number>();
        for (const r of runs) {
          const v = this.value(r, e);
          counts.set(v, (counts.get(v) ?? 0) + 1);
        }
        if (counts.size < 2) continue;
        parts.push(group(title, e, [...counts].sort(([a], [b]) => a.localeCompare(b, undefined, { numeric: true })).map(([v, n]) => [v, v ? `${e}-${v}` : `(no ${e})`, n])));
      }
      const statuses = new Map<string, number>();
      for (const r of runs) statuses.set(this.statusOf(r), (statuses.get(this.statusOf(r)) ?? 0) + 1);
      parts.push(group("Status", "status", STATUSES.filter(([s]) => statuses.has(s)).map(([s, label]) => [s, label, statuses.get(s)!])));
      const marked = runs.filter((r) => this.host.marked?.(r)).length;
      if (marked) {
        const row = el("label", "run-filter-item");
        const check = el("input");
        check.type = "checkbox";
        check.checked = this.maskOnly;
        check.addEventListener("change", () => {
          this.maskOnly = check.checked;
          changed();
        });
        row.append(check, el("span", "", "Only runs with a custom mask"), el("span", "run-filter-count", String(marked)));
        parts.at(-1)!.append(row);
      }
      const foot = el("div", "run-filter-foot");
      const reset = el("button", "run-copy", "Show all");
      reset.type = "button";
      reset.disabled = !this.narrowed;
      reset.addEventListener("click", () => {
        this.off.clear();
        this.maskOnly = false;
        changed();
      });
      foot.append(el("span", "muted", `${this.shown().length} of ${runs.length} shown`), reset);
      pop.replaceChildren(...parts, foot);
    };
    fill();
    place(pop, this.element);
    this.close = dismissible(pop, this.element, () => { this.close = undefined; });
  }
}
