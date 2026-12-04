/**
 * What the page's parts (wiring/*.ts) share: one object main.ts makes, whose members are read
 * when used (main.ts's getters), so a part made before another can still reach it later, as the
 * functions of one module did. Parts never import main.ts (its top-level await).
 */
import type { Terminal } from "@xterm/xterm";
import type { Backend } from "../../backend/backend.ts";
import type { AppStore } from "../../store/app.ts";
import type { ActivityIndicator } from "../activity.ts";
import type { DatasetsView } from "../datasets.ts";
import type { Dock, PanelHandle, PanelSpec } from "../dock.ts";
import type { Guide } from "../guide.ts";
import type { Jobs } from "../jobs.ts";
import type { NativeLink } from "../native.ts";
import type { PipelinesHost } from "../pipelines.ts";
import type { PipelinesPanel } from "../pipelinespanel.ts";
import type { Recogniser } from "../recognise.ts";
import type { Shell } from "../shell.ts";
import type { Vfs } from "../vfs.ts";
import type { Welcome } from "../welcome.ts";
import type { StatusLine, Title } from "./chrome.ts";
import type { Conversions } from "./convert.ts";
import type { DatasetViews } from "./datasets.ts";
import type { Deleting } from "./delete.ts";
import type { Dicompare } from "../dicompare/index.ts";
import type { Files } from "./files.ts";
import type { Commands } from "./jobs.ts";
import type { Mask } from "./mask.ts";
import type { Checks } from "./quiet.ts";
import type { Runs } from "./runs.ts";
import type { Storage } from "./storage.ts";
import type { Tasks } from "./tasks.ts";
import type { TuiWiring } from "./tui.ts";

export const $ = <T extends HTMLElement>(selector: string) => document.querySelector<T>(selector)!;

export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function button(label: string, title: string, onClick: (event: MouseEvent) => void): HTMLButtonElement {
  const element = document.createElement("button");
  element.type = "button";
  element.textContent = label;
  element.title = title;
  element.addEventListener("click", onClick);
  return element;
}

export function dataPath(abs: string): string | undefined {
  return abs === "/data" ? "" : abs.startsWith("/data/") ? abs.slice(6) : undefined;
}

export interface Page {
  readonly params: URLSearchParams;
  /** Served by `qsmxt web`: the link to it. */
  readonly nativeLink: NativeLink | undefined;
  readonly vfs: Vfs;
  readonly backend: Backend;
  readonly downloadsOff: boolean;
  readonly uploadsOff: boolean;
  readonly dock: Dock;
  readonly app: AppStore;
  readonly status: StatusLine;
  /** The compiled qsmxt.wasm (natively, a stand-in): undefined until it has loaded. */
  readonly module: WebAssembly.Module | undefined;
  readonly moduleReady: Promise<WebAssembly.Module | undefined>;
  readonly terminal: Terminal;
  readonly terminalElement: HTMLElement;
  linkPaths(term: Terminal, cwd: () => string): void;
  readonly files: Files;
  readonly views: DatasetViews;
  readonly checks: Checks;
  readonly mask: Mask;
  readonly runs: Runs;
  readonly tui: TuiWiring;
  /** TUI tasks in tabs of their own (wiring/tasks.ts). */
  readonly tasks: Tasks;
  readonly commands: Commands;
  readonly deleting: Deleting;
  readonly storage: Storage;
  readonly title: Title;
  readonly qsmxtSays: Conversions;
  readonly recogniser: Recogniser;
  readonly jobs: Jobs;
  readonly guide: Guide;
  readonly shell: Shell;
  readonly datasets: DatasetsView;
  readonly pipelinesHost: PipelinesHost;
  readonly pipelinesPanel: PipelinesPanel;
  readonly welcome: Welcome;
  readonly activity: ActivityIndicator;
  /** dicompare reports for DICOM conversions (dicompare/). */
  readonly dicompare: Dicompare;
  openPanel(spec: PanelSpec): PanelHandle;
  datasetsSoon(): void;
  showWelcome(activate?: boolean): void;
  sideTab(which: "files" | "datasets" | "pipelines"): void;
}
