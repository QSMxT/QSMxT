/**
 * The header's activity indicator: what runs now (QSM runs, jobs, the terminal's command,
 * downloads, uploads, conversions), worked out afresh from the live state each time it is drawn,
 * so it never says something that is over. Idle, a dim "Ready"; busy, a spinner and the current
 * item ("sub-1 · Dipole inversion (2/3)") or "3 tasks". A click opens a list of every task, each
 * going where it is shown, and the last few that ended (✓/✗, Show), which go after a while.
 */

export interface Task {
  label: string;
  /** What it is doing now ("Dipole inversion (2/3)", "12 / 40 files"). */
  detail?: string;
  /** 0–1, when known. */
  progress?: number;
  /** Shows it (its run tab, its card). */
  open?: () => void;
}

interface Ended {
  label: string;
  ok: boolean;
  at: number;
  show?: () => void;
}

/** How long an ended task stays in the list. */
const KEEP_MS = 10 * 60 * 1000;
const KEEP = 5;

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

export class ActivityIndicator {
  private ended: Ended[] = [];
  private popover: HTMLElement | undefined;
  private readonly text = el("span", "activity-text");
  private readonly bar = el("span", "activity-bar");
  private readonly fill = el("span");

  constructor(private readonly button: HTMLButtonElement, private readonly tasks: () => Task[]) {
    this.bar.append(this.fill);
    button.replaceChildren(el("span", "activity-spinner"), this.text, this.bar);
    button.addEventListener("click", () => (this.popover ? this.close() : this.open()));
    setInterval(() => this.update(), 1000);
    this.update();
  }

  /** A task ended: it stays in the list a while. */
  finished(label: string, ok: boolean, show?: () => void): void {
    this.ended.unshift({ label, ok, at: Date.now(), show });
    this.ended = this.ended.slice(0, KEEP);
    this.update();
  }

  update(): void {
    const now = Date.now();
    this.ended = this.ended.filter((e) => now - e.at < KEEP_MS);
    const tasks = this.tasks();
    const busy = tasks.length > 0;
    this.button.classList.toggle("busy", busy);
    this.button.hidden = false;
    if (!busy) {
      this.text.textContent = "Ready";
      this.button.title = this.ended.length ? "Nothing runs now: click for what ended lately" : "Nothing runs now";
    } else if (tasks.length === 1) {
      const t = tasks[0];
      this.text.textContent = t.detail ? `${t.label} · ${t.detail}` : t.label;
      this.button.title = `${this.text.textContent}\nClick: every task`;
    } else {
      this.text.textContent = `${tasks.length} tasks`;
      this.button.title = tasks.map((t) => (t.detail ? `${t.label} · ${t.detail}` : t.label)).join("\n");
    }
    const progress = tasks.length === 1 ? tasks[0].progress : undefined;
    this.bar.hidden = progress === undefined;
    this.fill.style.width = `${Math.round(100 * (progress ?? 0))}%`;
    if (this.popover) this.fillPopover(tasks);
  }

  private open(): void {
    const pop = el("div", "activity-popover");
    pop.setAttribute("role", "dialog");
    pop.setAttribute("aria-label", "Tasks");
    this.popover = pop;
    this.fillPopover(this.tasks());
    document.body.append(pop);
    const box = this.button.getBoundingClientRect();
    pop.style.top = `${box.bottom + 6}px`;
    pop.style.right = `${Math.max(8, window.innerWidth - box.right)}px`;
    const outside = (event: Event) => {
      if (!pop.contains(event.target as Node) && !this.button.contains(event.target as Node)) this.close();
    };
    const key = (event: KeyboardEvent) => { if (event.key === "Escape") this.close(); };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", key);
    this.unlisten = () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", key);
    };
  }

  private unlisten = () => {};

  private close(): void {
    this.popover?.remove();
    this.popover = undefined;
    this.unlisten();
  }

  private fillPopover(tasks: Task[]): void {
    const pop = this.popover!;
    const children: HTMLElement[] = [];
    children.push(el("div", "activity-head", tasks.length ? "Running now" : "Nothing runs now"));
    for (const t of tasks) {
      const row = el("button", "activity-row");
      row.type = "button";
      row.disabled = !t.open;
      row.append(el("span", "activity-spinner"), el("span", "activity-row-label", t.label));
      if (t.detail) row.append(el("span", "activity-row-detail", t.detail));
      if (t.progress !== undefined) {
        const bar = el("span", "activity-bar");
        const fill = el("span");
        fill.style.width = `${Math.round(100 * t.progress)}%`;
        bar.append(fill);
        row.append(bar);
      }
      row.addEventListener("click", () => {
        this.close();
        t.open?.();
      });
      children.push(row);
    }
    if (this.ended.length) {
      children.push(el("div", "activity-head", "Ended lately"));
      for (const e of this.ended) {
        const row = el("div", `activity-row ended ${e.ok ? "ok" : "failed"}`);
        row.append(el("span", "activity-mark", e.ok ? "✓" : "✗"), el("span", "activity-row-label", e.label));
        if (e.show) {
          const show = el("button", "activity-show", "Show");
          show.type = "button";
          show.addEventListener("click", () => {
            this.close();
            e.show?.();
          });
          row.append(show);
        }
        children.push(row);
      }
    }
    pop.replaceChildren(...children);
  }
}
