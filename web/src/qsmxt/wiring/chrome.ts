/**
 * The page's chrome around the dock: the header's status line and progress, the file sidebar
 * (its size and the Layout menu), the sidebar's tabs, the activity indicator, and the tab's title
 * and wake lock while something runs.
 */
import { formatSize } from "../../app/files.ts";
import { liveState } from "../../model/reducer.ts";
import { ActivityIndicator, type Task } from "../activity.ts";
import { $, button, type Page } from "./page.ts";

export type StatusLine = ReturnType<typeof createStatus>;

/** The header's status line and progress bar. */
export function createStatus() {
  const status = $("#runtime");


  /**
   * The header's loading and failure line (QSMxT loading, or why it cannot run). Once ready it
   * goes: the activity indicator says what runs from then on.
   */
  function setStatus(text: string, kind: "" | "ready" | "failed" | "busy" | "native" = ""): void {
    status.textContent = text;
    status.className = kind;
    status.hidden = kind === "ready";
  }

  const progress = $<HTMLProgressElement>("#progress");
  function showProgress(label: string, done: number, total: number): void {
    progress.hidden = false;
    progress.max = total || 1;
    progress.value = total ? done : 0;
    if (!total) progress.removeAttribute("value");
    progress.title = label;
    setStatus(`${label} ${formatSize(done)}${total ? ` of ${formatSize(total)}` : ""}`, "busy");
  }
  function hideProgress(): void {
    progress.hidden = true;
  }
  return { element: status, setStatus, showProgress, hideProgress };
}

/** The file sidebar's size, and the Layout menu. */
export function createSidebar(page: Page): { layoutItems(): [string, () => void][] } {
  const { dock } = page;
  // The file sidebar: its edge drags to resize it, and a double-click (or the Layout menu) hides it.
  const SIDEBAR_KEY = "qsmxt-sidebar";
  const sidebar = { width: 270, hidden: false };
  try {
    Object.assign(sidebar, JSON.parse(localStorage.getItem(SIDEBAR_KEY) ?? "{}"));
  } catch {
    // No storage: the default width.
  }
  const mainElement = $("main");
  const sash = $("#sidebar-sash");
  // A tab on the sidebar's edge: hides it, and shows it again.
  const edgeTab = document.createElement("button");
  edgeTab.type = "button";
  edgeTab.className = "sidebar-edge-tab";
  edgeTab.addEventListener("pointerdown", (event) => event.stopPropagation());
  edgeTab.addEventListener("click", (event) => {
    event.stopPropagation();
    toggleSidebar();
  });
  sash.append(edgeTab);
  function applySidebar(save = true): void {
    sidebar.width = Math.round(Math.max(160, Math.min(sidebar.width, innerWidth * 0.6)));
    mainElement.style.setProperty("--sidebar-width", `${sidebar.width}px`);
    document.body.classList.toggle("sidebar-hidden", sidebar.hidden);
    sash.setAttribute("aria-valuenow", String(sidebar.hidden ? 0 : sidebar.width));
    edgeTab.textContent = sidebar.hidden ? "›" : "‹";
    edgeTab.title = sidebar.hidden ? "Show the sidebar" : "Hide the sidebar";
    edgeTab.setAttribute("aria-label", edgeTab.title);
    if (!save) return;
    try {
      localStorage.setItem(SIDEBAR_KEY, JSON.stringify(sidebar));
    } catch {
      // Not kept.
    }
  }
  function toggleSidebar(): void {
    sidebar.hidden = !sidebar.hidden;
    applySidebar();
  }
  applySidebar(false);
  sash.addEventListener("pointerdown", (event) => {
    if (event.button !== 0) return;
    event.preventDefault();
    sash.setPointerCapture(event.pointerId);
    const left = mainElement.getBoundingClientRect().left;
    sash.classList.add("dragging");
    const move = (e: PointerEvent) => {
      // Dragging a hidden sidebar's edge out shows it again.
      if (sidebar.hidden && e.clientX - left > 80) sidebar.hidden = false;
      if (!sidebar.hidden) sidebar.width = e.clientX - left;
      applySidebar(false);
    };
    const up = () => {
      sash.classList.remove("dragging");
      sash.removeEventListener("pointermove", move);
      applySidebar();
    };
    sash.addEventListener("pointermove", move);
    sash.addEventListener("pointerup", up, { once: true });
    sash.addEventListener("pointercancel", up, { once: true });
  });
  sash.addEventListener("dblclick", toggleSidebar);
  sash.addEventListener("keydown", (event) => {
    const step = event.shiftKey ? 50 : 10;
    if (event.key === "ArrowLeft") sidebar.width -= step;
    else if (event.key === "ArrowRight") sidebar.width += step;
    else if (event.key === "Enter") return toggleSidebar();
    else return;
    event.preventDefault();
    applySidebar();
  });

  // The Layout menu: the sidebar, the terminal, and the default arrangement.
  const layoutItems = (): [string, () => void][] => [
    [sidebar.hidden ? "Show the file sidebar" : "Hide the file sidebar", toggleSidebar],
    [dock.has("terminal") ? "Go to the terminal" : "Show the terminal", () => dock.reopen("terminal")],
    [dock.has("welcome") ? "Go to the welcome" : "Show welcome", () => page.showWelcome()],
    ["New terminal", () => page.jobs.newShell()],
    ["Reset layout", () => {
      sidebar.hidden = false;
      sidebar.width = 270;
      applySidebar();
      dock.reset();
      // The default: the Welcome tab first, then the terminal with the TUI.
      if (!dock.has("terminal")) dock.reopen("terminal");
      if (!page.shell.busy && page.module) page.shell.execute("qsmxt tui");
      page.showWelcome();
    }],
  ];
  const layoutButton = $<HTMLButtonElement>("#layout-menu");
  layoutButton.addEventListener("click", (event) => {
    event.stopPropagation();
    document.querySelector(".layout-popup")?.remove();
    const menu = document.createElement("div");
    menu.className = "context-menu layout-popup";
    menu.role = "menu";
    for (const [label, run] of layoutItems()) {
      const entry = button(label, "", () => {
        menu.remove();
        run();
      });
      entry.role = "menuitem";
      menu.append(entry);
    }
    const box = layoutButton.getBoundingClientRect();
    menu.style.top = `${box.bottom + 4}px`;
    menu.style.right = `${innerWidth - box.right}px`;
    document.body.append(menu);
    menu.querySelector("button")?.focus();
    const dismiss = (e: Event) => {
      if (e instanceof KeyboardEvent && e.key !== "Escape") return;
      if (e.target instanceof Node && menu.contains(e.target) && e.type !== "keydown") return;
      menu.remove();
      removeEventListener("pointerdown", dismiss, true);
      removeEventListener("keydown", dismiss, true);
    };
    addEventListener("pointerdown", dismiss, true);
    addEventListener("keydown", dismiss, true);
  });
  return { layoutItems };
}

/** The sidebar's tabs: Files (the explorer), Datasets and Pipelines, kept for the session. */
export function createSideTabs(page: Page): (which: "files" | "datasets" | "pipelines") => void {
  function sideTab(which: "files" | "datasets" | "pipelines"): void {
    for (const [id, name] of [["#side-files", "files"], ["#side-datasets", "datasets"], ["#side-pipelines", "pipelines"]] as const) {
      const b = $(id);
      b.classList.toggle("on", name === which);
      b.setAttribute("aria-selected", String(name === which));
    }
    for (const pane of document.querySelectorAll<HTMLElement>(".files-pane")) pane.hidden = which !== "files";
    $("#datasets-pane").hidden = which !== "datasets";
    $("#pipelines-pane").hidden = which !== "pipelines";
    if (which === "datasets") page.datasets.render();
    if (which === "pipelines") page.pipelinesPanel.render();
    try {
      sessionStorage.setItem("qsmxt-side-tab", which);
    } catch {}
  }
  $("#side-files").addEventListener("click", () => sideTab("files"));
  $("#side-datasets").addEventListener("click", () => sideTab("datasets"));
  $("#side-pipelines").addEventListener("click", () => sideTab("pipelines"));
  try {
    const side = sessionStorage.getItem("qsmxt-side-tab");
    if (side === "datasets" || side === "pipelines") sideTab(side);
  } catch {}
  return sideTab;
}

/** The header's activity indicator (activity.ts): every task going now, from the live state. */
export function createActivity(page: Page): ActivityIndicator {
  const { app, dock } = page;
  function liveTasks(): Task[] {
    const tasks: Task[] = [];
    for (const info of app.going()) {
      const s = liveState(info.run);
      const panel = info.key;
      const step = [...s.steps].reverse().find((x) => x.seconds === undefined) ?? s.steps[s.steps.length - 1];
      const current = step?.run ?? s.runs.find((r) => !s.done?.[r]) ?? s.runs[0] ?? "";
      const at = s.runs.indexOf(current);
      const finishedRuns = s.runs.filter((r) => s.done?.[r]).length;
      const what = step ? (step.seconds === undefined && step.what) || step.label : "Starting";
      tasks.push({
        label: current.replace(/_/g, " · ") || (s.bidsDir.split("/").pop() ?? "QSM"),
        detail: `${what}${s.runs.length > 1 ? ` (${at + 1}/${s.runs.length})` : ""}`,
        progress: s.runs.length > 1 ? finishedRuns / s.runs.length : undefined,
        open: () => dock.has(panel) && dock.focus(panel),
      });
    }
    // Jobs that are not a run with a view (conversions, checks), and the terminal's command.
    const followed = app.going().length > 0;
    for (const j of page.jobs.active) {
      if (followed && /^QSM run/.test(j.title)) continue;
      tasks.push({ label: j.title, detail: j.queued ? "queued" : undefined, open: () => page.jobs.reveal(j.id) });
    }
    for (const t of page.tui.datasetTuis) {
      tasks.push({ label: `TUI on ${t.bids.replace(/^\/data\/?/, "")}`, detail: "its Dataset tab", open: () => page.tui.onDataset(t.bids) });
    }
    if (page.shell.busy && !page.shell.tuiRunning && !(followed && /^run\b/.test(page.shell.current))) {
      tasks.push({ label: `qsmxt ${page.shell.current}`.trim(), open: () => { dock.reopen("terminal"); page.terminal.focus(); } });
    }
    for (const p of page.recogniser.pending) {
      if (p.finished || p.error) continue;
      tasks.push({
        label: `${p.kind === "Upload" ? "Uploading" : "Downloading"} ${p.path.replace(/^\/data\/?/, "") || "/data"}`,
        detail: p.total ? `${p.done} / ${p.total} files${p.bytes ? ` · ${(p.bytes / 1e6).toFixed(0)} MB` : ""}` : undefined,
        progress: p.total ? p.done / p.total : undefined,
        open: () => page.showWelcome(),
      });
    }
    const fetching = page.checks.fetching;
    if (fetching) {
      tasks.push({ label: `Downloading ${fetching.name}`, detail: fetching.total ? `${(fetching.done / 1e6).toFixed(0)} of ${(fetching.total / 1e6).toFixed(0)} MB` : `${(fetching.done / 1e6).toFixed(0)} MB`, progress: fetching.total ? fetching.done / fetching.total : undefined });
    }
    return tasks;
  }
  const activity = new ActivityIndicator($<HTMLButtonElement>("#activity"), liveTasks);
  return activity;
}

export type Title = ReturnType<typeof createTitle>;

// A long run keeps going: the screen stays awake while something runs, leaving the page asks
// first, and the tab's title says how far it has got ("▶ 2/3 · 45% · QSMxT", "✓ Done", "✗ Failed").
export function createTitle(page: Page) {
  const BASE_TITLE = document.title;
  let wakeLock: { release(): Promise<void> } | undefined;
  let wantAwake = false;
  async function keepAwake(on: boolean): Promise<void> {
    wantAwake = on;
    const wake = (navigator as unknown as { wakeLock?: { request(type: "screen"): Promise<{ release(): Promise<void>; addEventListener(t: string, f: () => void): void }> } }).wakeLock;
    if (on && !wakeLock && wake && document.visibilityState === "visible") {
      try {
        const lock = await wake.request("screen");
        wakeLock = lock;
        lock.addEventListener("release", () => { if (wakeLock === lock) wakeLock = undefined; });
      } catch {
        // Not allowed now (a hidden tab, a battery saver): asked again when the tab shows.
      }
    } else if (!on && wakeLock) {
      const lock = wakeLock;
      wakeLock = undefined;
      await lock.release().catch(() => {});
    }
  }
  // A hidden tab loses its wake lock: it is asked for again when the tab shows.
  document.addEventListener("visibilitychange", () => { if (wantAwake) void keepAwake(true); });

  /** Whether a command (or a run) is going now: the main terminal's (not the idle TUI's) or a job's. */
  function somethingRuns(): boolean {
    return page.jobs.busy || (page.shell.busy && !page.shell.tuiRunning);
  }

  window.addEventListener("beforeunload", (event) => {
    if (!somethingRuns()) return;
    // The browser shows its own "leave the page?" (no text of ours): only while something runs.
    event.preventDefault();
    event.returnValue = "";
  });

  let lastTitleState = "";
  function showProgressInTitle(): void {
    const running = somethingRuns();
    void keepAwake(running);
    const s = page.runs.lastRun && liveState(page.runs.lastRun.run);
    let title = BASE_TITLE;
    if (s && !s.saved && !s.finished && running) {
      // Runs done, and the running run's steps against a run's usual number (the first one done's).
      const finishedRuns = s.runs.filter((r) => s.done?.[r]).length;
      const perRun = Math.max(9, ...s.runs.filter((r) => s.done?.[r]).map((r) => s.steps.filter((x) => x.run === r).length));
      const current = s.runs.find((r) => !s.done?.[r]) ?? s.runs[s.runs.length - 1];
      const stepsDone = s.steps.filter((x) => x.run === current && x.seconds !== undefined).length;
      const fraction = (finishedRuns + Math.min(1, stepsDone / perRun)) / Math.max(1, s.runs.length);
      title = `▶ ${s.runs.length > 1 ? `${Math.min(s.runs.length, finishedRuns + 1)}/${s.runs.length} · ` : ""}${Math.round(100 * fraction)}% · ${BASE_TITLE}`;
    } else if (s?.finished && !s.saved && lastTitleState.startsWith("▶")) {
      title = `${s.finished.ok ? "✓ Done" : s.finished.stopped ? "■ Stopped" : "✗ Failed"} · ${BASE_TITLE}`;
    } else if (running) title = `▶ ${BASE_TITLE}`;
    else if (/^[✓✗■]/.test(lastTitleState)) title = lastTitleState;
    lastTitleState = title;
    if (document.title !== title) document.title = title;
  }
  setInterval(showProgressInTitle, 1500);
  // The finished mark stays until the tab is come back to (focused again), then goes.
  window.addEventListener("focus", () => setTimeout(() => {
    if (/^[✓✗■]/.test(lastTitleState)) {
      lastTitleState = BASE_TITLE;
      document.title = BASE_TITLE;
    }
  }, 4000));
  return { showProgressInTitle };
}
