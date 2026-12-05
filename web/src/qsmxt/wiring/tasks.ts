/**
 * TUI tasks in tabs of their own: `qsmxt pipelines new|edit --tui` (New pipeline…, a pipeline's
 * Edit) and `qsmxt dicom-convert --tui` / `qsmxt nifti-convert --tui` (Create BIDS dataset…,
 * Build BIDS). Each is a top-level tab holding its own TUI (datasettui.ts, with
 * the task's arguments), not the main terminal's. When its process ends, its exit status says how:
 *
 * - 0, saved: the Pipelines sidebar is refreshed and a toast says so; the tab closes.
 * - 0, converted: the new dataset's tab opens, and the conversion's log moves into its Log tab.
 * - 3 (`EXIT_DISCARDED`), discarded or quit: the tab closes.
 * - anything else: the tab stays, showing what the process printed.
 *
 * After a reload (natively) the tabs are found again from `process.list`'s `info` (their
 * arguments), as the datasets' TUIs are.
 *
 * Each task tab has a strip above its TUI with the task's finish ("Save and exit", "Convert and
 * exit"), which sends the TUI `run` (its F5), so it works without the keyboard in the TUI. F5
 * pressed outside the TUI's terminal does the same on any TUI tab ([`finishKey`]); elsewhere F5
 * stays the browser's (reload).
 */
import { toast } from "../../app/ui.ts";
import { AppStore } from "../../store/app.ts";
import { el } from "../../app/dom.ts";
import type { View } from "../../app/viewers.ts";
import { DatasetTui } from "../datasettui.ts";
import { lineOf } from "../split.ts";
import { TuiPreviewView } from "../tuipreview.ts";
import type { Page } from "./page.ts";

/** A task left without doing its job (Discard, Quit): `qsmxt_tui::EXIT_DISCARDED`. */
export const EXIT_DISCARDED = 3;

export type Tasks = ReturnType<typeof createTasks>;

/** What a task is, from its arguments. */
export function taskKind(args: string[]): "design" | "convert" | undefined {
  if (!args.includes("--tui")) return undefined;
  if (args[0] === "pipelines" && (args[1] === "new" || args[1] === "edit")) return "design";
  if (args[0] === "dicom-convert" || args[0] === "nifti-convert") return "convert";
  return undefined;
}

/** A conversion task's output (its last path after the inputs), if given. */
function convertTarget(args: string[]): string | undefined {
  const plain = args.slice(1).filter((a) => !a.startsWith("-"));
  return plain.length > 1 ? plain[plain.length - 1].replace(/\/+$/, "") : undefined;
}

interface TaskTab {
  id: string;
  title: string;
  args: string[];
  tui: DatasetTui;
}

const STORE_KEY = "qsmxt-task-tabs";

export function createTasks(page: Page) {
  const { backend, vfs } = page;
  const tabs = new Map<string, TaskTab>();
  let count = 0;

  /** The tabs to find again after a reload: each task's process, arguments and title. */
  function remember(): void {
    const list = [...tabs.values()].filter((t) => t.tui.running && t.tui.proc !== undefined).map((t) => ({ proc: t.tui.proc, args: t.args, title: t.title }));
    try {
      sessionStorage.setItem(STORE_KEY, JSON.stringify(list));
    } catch {}
  }

  /** Opens task `args` in a tab titled `title` (following process `adopt`, found again). */
  function open(args: string[], title: string, adopt?: number): void {
    if (!page.module) return toast("QSMxT is still loading.", "info");
    const id = `task:${++count}`;
    let preview: TuiPreviewView | undefined;
    const tui: DatasetTui = new DatasetTui({
      start: (a, output, size, event) => page.runs.startProcess(a, "/data", (_fd, data) => output(data), size, event),
      adopt: backend.adopt ? (proc, output, size, event) => backend.adopt!(proc, (_fd, data) => output(data), size, event, true) : undefined,
      decorate: (term) => page.linkPaths(term, () => "/data"),
      link: {
        pipelines: () => page.datasetsSoon(),
        // A NIfTI conversion's image in focus, beside it.
        preview: (event) => {
          if (!preview) tui.setSide(preview = new TuiPreviewView(vfs));
          preview.show(event);
        },
      },
      handedOver: (a) => void page.commands.command(lineOf(a)),
      mask: (t, event) => page.mask.followDatasetMask(t, event),
      remember: () => remember(),
      ended: (_t, _handed, code) => ended(id, code),
    }, "", adopt, args);
    // The mask viewer only where there is a dataset to preview on.
    if (taskKind(args) === "design" && !args.includes("--bids")) tui.link.pending = { viewer: false };
    const tab = { id, title, args, tui };
    tabs.set(id, tab);
    page.openPanel({
      id, title, tooltip: `qsmxt ${args.join(" ")}`, view: withStrip(tab), withTerminal: true,
      onClose: () => {
        if (tabs.get(id) !== tab) return;
        tabs.delete(id);
        tui.kill();
        remember();
      },
    });
    setTimeout(() => tui.focus(), 50);
    remember();
  }

  /** The task's TUI with its finish strip above it: the button sends `run`, as F5 does. */
  function withStrip(tab: TaskTab): View {
    const kind = taskKind(tab.args);
    const label = kind === "convert" ? "Convert and exit" : "Save and exit";
    const what = kind === "convert" ? "Converts to BIDS and closes this tab"
      : tab.args[1] === "edit" ? "Saves the pipeline to its file and closes this tab" : "Names the new pipeline, saves it to your library and closes this tab";
    const element = el("div", "task-tab");
    const strip = el("div", "task-strip");
    const finish = el("button", "primary", label);
    finish.type = "button";
    finish.title = `${what} (F5)`;
    finish.addEventListener("click", () => {
      if (!finishTask(tab)) toast(`${tab.title} has ended.`, "info");
    });
    strip.append(el("span", "task-strip-hint", `${what}. F5 does the same.`), finish);
    element.append(strip, tab.tui.element);
    return { element, shown: () => tab.tui.shown(), focus: () => tab.tui.focus(), dispose: () => tab.tui.dispose() };
  }

  /** The task's finish (F5): `run` sent to its TUI; false when it is no longer running. */
  function finishTask(tab: TaskTab): boolean {
    if (!tab.tui.running) return false;
    tab.tui.send({ run: true });
    tab.tui.focus();
    return true;
  }

  /**
   * F5 with a TUI tab active (a task's, the main terminal's while its TUI runs, a Dataset tab's
   * TUI view) and the keyboard outside its terminal: the TUI's own F5 (`run`), not a reload. True
   * when it went to a TUI. In the terminal the TUI has the key already (xterm keeps it from the
   * browser).
   */
  function finishKey(): boolean {
    const id = page.dock.activeId;
    if (!id) return false;
    const tab = tabs.get(id);
    if (tab) return finishTask(tab);
    if (id === "terminal") return !!page.tui.state && page.tui.sendTui({ run: true });
    for (const [bids, view] of page.views.openDatasets) {
      if (AppStore.datasetKey(bids) !== id || view.tab !== "tui") continue;
      const t = page.tui.datasetTui(bids);
      if (!t?.running) return false;
      t.send({ run: true });
      t.focus();
      return true;
    }
    return false;
  }
  document.addEventListener("keydown", (event) => {
    if (event.key !== "F5" || event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    if (finishKey()) event.preventDefault();
  });

  /** A task's process ended with `code`. */
  function ended(id: string, code: number | undefined): void {
    const tab = tabs.get(id);
    if (!tab) return;
    remember();
    const kind = taskKind(tab.args);
    if (code === EXIT_DISCARDED) return close(tab);
    if (code !== 0) {
      toast(`${tab.title}: ${code === undefined ? "it stopped" : `failed (exit ${code})`}; its tab shows why.`, "error");
      return;
    }
    const text = tab.tui.text();
    if (kind === "design") {
      const saved = /Saved '(.+)' to /.exec(text)?.[1];
      page.datasetsSoon();
      toast(saved ? `Saved ${saved}` : "Saved", "info");
      return close(tab);
    }
    if (kind === "convert") {
      // The output the page gave; else where QSMxT says it wrote (a /data path, as the page sees it).
      const said = /BIDS written to (\S.*)$/m.exec(text)?.[1]?.trim();
      const target = convertTarget(tab.args) ?? (said?.startsWith("/data/") ? said.replace(/\/+$/, "") : undefined);
      close(tab);
      if (target) converted(tab, target, text);
    }
  }

  function close(tab: TaskTab): void {
    tabs.delete(tab.id);
    remember();
    tab.tui.dispose();
    if (page.dock.has(tab.id)) page.dock.close(tab.id);
  }

  /**
   * A conversion made `target`: its log is kept as the conversion's (the Dataset tab's Log tab
   * once QSMxT has looked at it), and the Dataset tab opens.
   */
  function converted(tab: TaskTab, target: string, text: string): void {
    const line = `qsmxt ${tab.args.join(" ")}`;
    page.jobs.keepLog(line, tab.args, text, target);
    const show = () => {
      const bids = page.views.viewableDataset(target);
      if (!bids) return false;
      page.views.viewDataset(bids);
      return true;
    };
    if (show()) return;
    // Once the recogniser has looked at it.
    let shown = false;
    page.recogniser.onUpdate(() => {
      if (!shown) shown = show();
    });
    toast(`Converted to ${target.replace(/^\/data\/?/, "")}: opening it once QSMxT has looked at it…`, "info");
  }

  /** New pipeline…: `qsmxt pipelines new --tui`, planned on `bids` (a dataset's) if given. */
  function newPipeline(bids?: string): void {
    open(["pipelines", "new", "--tui", ...(bids ? ["--bids", bids] : [])], "New pipeline");
  }

  /** A saved pipeline's Edit: `qsmxt pipelines edit <arg> --tui` (`bids`: a dataset's pipeline). */
  function editPipeline(arg: string, name: string, bids?: string): void {
    open(["pipelines", "edit", arg, "--tui", ...(bids ? ["--bids", bids] : [])], `Edit · ${name}`);
  }

  /** Create BIDS dataset… from a DICOM folder or NIfTI images: the Convert task. */
  function convert(from: "dicom" | "nifti", inputs: string[], target: string | undefined): void {
    // Several DICOM folders: dicom-convert takes one; the full TUI's DICOM mode takes them all.
    if (from === "dicom" && inputs.length > 1) return page.tui.createBids(from, inputs, target ?? "");
    const name = (inputs[0] ?? "").replace(/\/+$/, "").split("/").pop() ?? "";
    const args = from === "dicom"
      ? ["dicom-convert", "--tui", inputs[0], ...(target ? [target] : [])]
      : ["nifti-convert", "--tui", ...inputs, ...(target ? [target] : [])];
    open(args, `Convert · ${inputs.length > 1 ? `${inputs.length} folders` : name}`);
  }

  /** After a reload (natively): the task tabs this page had, found running on the server. */
  async function findAgain(): Promise<void> {
    let saved: { proc: number; args: string[]; title: string }[] = [];
    try {
      saved = JSON.parse(sessionStorage.getItem(STORE_KEY) ?? "[]");
    } catch {}
    if (!saved.length || !backend.adopt) return;
    const list = await backend.call("process.list").catch(() => undefined);
    for (const { proc, args, title } of saved) {
      const info = list?.info?.find((i) => i.proc === proc);
      // The same task (a restarted server numbers its processes again).
      if (!info || JSON.stringify(info.args) !== JSON.stringify(args)) continue;
      if ([...tabs.values()].some((t) => t.tui.proc === proc)) continue;
      open(args, title, proc);
    }
    remember();
  }

  return {
    newPipeline, editPipeline, convert, findAgain,
    /** The task tabs open now (the activity indicator). */
    get open(): { id: string; title: string; running: boolean }[] {
      return [...tabs.values()].map((t) => ({ id: t.id, title: t.title, running: t.tui.running }));
    },
  };
}
