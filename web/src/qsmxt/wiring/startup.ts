/**
 * Starting QSMxT: cross-origin isolation (threads), qsmxt.wasm fetched and compiled, /data read
 * back, the TUI started; or, with `qsmxt web`, connected to the server and its folder.
 */
import { formatSize } from "../../app/files.ts";
import { toast } from "../../app/ui.ts";
import { setRealRoot } from "../../app/paths.ts";
import { pickFolder } from "../folderpicker.ts";
import type { NativeLink } from "../native.ts";
import { gb } from "../split.ts";
import { wasmBytes, wasmUrl } from "../wasmsource.ts";
import { neurodeskHosted } from "../neurodesk.ts";
import { $, errorText, type Page } from "./page.ts";

export type Startup = ReturnType<typeof createStartup>;

export function createStartup(page: Page) {
  const { vfs, dock } = page;
  // A host can name another module, gzipped or not (wasmsource.ts): ?wasm=URL or <meta name="qsmxt-wasm">.
  const WASM_URL = wasmUrl(page.params, document.querySelector<HTMLMetaElement>('meta[name="qsmxt-wasm"]')?.content, document.baseURI);


  // Cross-origin isolation, which shared wasm memory (threads) needs: a static host cannot set the
  // headers, so a service worker adds them and the page reloads under it once. QSMxT's own worker
  // (public/qsmxt-sw.js, scope "./qsmxt": this page and qsmxt/) does what isolation.js does for the
  // site's other pages, and keeps the app for offline use (an installable app, qsmxt.webmanifest).
  async function isolate(): Promise<boolean> {
    // Native: no shared wasm memory needed.
    if (page.nativeLink) return true;
    if (!("serviceWorker" in navigator)) return crossOriginIsolated;
    // In a Neurodesk catalogue the catalogue's own worker (coi-serviceworker.js, which its build
    // adds to the page) isolates the page and reloads it once; a second worker for the same scope
    // would replace it, so the page registers none and gives that reload time to happen.
    if (neurodeskHosted()) {
      if (!crossOriginIsolated) await new Promise((resolve) => setTimeout(resolve, 10_000));
      return crossOriginIsolated;
    }
    // Its own scope: qsmxt.html and qsmxt/ beside other pages (neurodesktop.wasm), or its folder
    // (qsmbly's terminal/), the longest scope there, so the site's other worker keeps its pages.
    const scope = /\/qsmxt\.html$/.test(location.pathname) ? "./qsmxt" : "./";
    const register = () => navigator.serviceWorker.register(new URL("qsmxt-sw.js", document.baseURI), { scope });
    if (crossOriginIsolated) {
      // A new version of the worker takes over mid-session (it skips waiting and claims the page):
      // the page itself is still the old one until reloaded.
      if (navigator.serviceWorker.controller) {
        navigator.serviceWorker.addEventListener("controllerchange", () => {
          toast("QSMbly was updated.", "info", { label: "Reload", run: () => location.reload() });
        }, { once: true });
      }
      // Isolated already (the server's headers, or a worker): the app's worker for next time.
      void register().catch((error) => console.warn("qsmxt: the offline service worker did not register", error));
      return true;
    }
    if (navigator.serviceWorker.controller && sessionStorage.getItem("qsmxt-isolation-reload")) return false;
    await register();
    await navigator.serviceWorker.ready;
    sessionStorage.setItem("qsmxt-isolation-reload", "1");
    location.reload();
    return new Promise(() => {});
  }

  let module: WebAssembly.Module | undefined;
  /** The module once it has compiled (undefined when it could not load): background work waits for it. */
  let moduleSettled: (m: WebAssembly.Module | undefined) => void = () => {};
  const moduleReady = new Promise<WebAssembly.Module | undefined>((resolve) => { moduleSettled = resolve; });

  /** Fetches and compiles qsmxt.wasm (inflated when gzipped), showing how much has arrived. */
  async function loadModule(): Promise<WebAssembly.Module> {
    const response = await fetch(WASM_URL);
    if (!response.ok || !response.body) throw new Error(`HTTP ${response.status} fetching ${WASM_URL}`);
    const total = Number(response.headers.get("content-length") ?? 0);
    let loaded = 0;
    let last = 0;
    const counted = response.body.pipeThrough(new TransformStream<Uint8Array, Uint8Array>({
      transform(chunk, controller) {
        loaded += chunk.length;
        if (performance.now() - last > 100) {
          page.status.showProgress("Loading QSMxT", loaded, total);
          last = performance.now();
        }
        controller.enqueue(chunk);
      },
    }));
    const started = performance.now();
    const compiled = await WebAssembly.compileStreaming(new Response(wasmBytes(counted), { headers: { "Content-Type": "application/wasm" } }));
    page.status.hideProgress();
    console.info(`qsmxt.wasm: ${formatSize(loaded)} loaded and compiled in ${((performance.now() - started) / 1000).toFixed(1)} s`);
    return compiled;
  }

  /**
   * QSMxT cannot start: the header says so, and the terminal (opened, as it is not shown by
   * default) and a toast say why, so a failure is never silent (a phone shows only the header).
   */
  function failed(status: string, detail: string): void {
    page.status.setStatus(status, "failed");
    page.terminal.writeln(`\r\n\x1b[1;31m${detail}\x1b[0m`);
    dock.reopen("terminal");
    toast(detail, "error");
  }

  async function start(): Promise<void> {
    if (page.nativeLink) return startNative(page.nativeLink);
    page.terminal.writeln("\x1b[1;38;5;69mQSMbly\x1b[0m: QSMxT in your browser \x1b[2m(qsmxt compiled to WebAssembly)\x1b[0m");
    if (!await isolate()) {
      moduleSettled(undefined);
      failed("This browser cannot run QSMxT here", "QSMxT needs shared memory for its threads (a cross-origin isolated page), which this browser did not allow. Try a current Chrome, Edge or Firefox.");
      return;
    }
    const t0 = performance.now();
    try {
      module = await loadModule();
      moduleSettled(module);
    } catch (error) {
      moduleSettled(undefined);
      failed("QSMxT failed to load", `Could not load ${WASM_URL}: ${errorText(error)}`);
      return;
    }
    const seconds = ((performance.now() - t0) / 1000).toFixed(1);
    (window as unknown as Record<string, unknown>).qsmxtLoadSeconds = Number(seconds);
    page.status.setStatus("Ready", "ready");
    page.terminal.writeln(`\x1b[2mLoaded in ${seconds} s. Type \x1b[0;1mhelp\x1b[0;2m for commands; the TUI starts now (press q to leave it).\x1b[0m\r\n`);
    // /data as it was stored in this browser, before anything looks at it.
    await page.storage.restoreData();
    await page.files.explorer.refresh();
    page.recogniser.scan();
    // Nothing open (no saved tabs, Welcome turned off): Welcome. The Terminal opens on demand.
    if (!dock.api.totalPanels) page.showWelcome();
    if (page.params.get("start") === "shell") page.shell.showPrompt();
    else page.shell.execute("qsmxt tui");
  }

  /** Stops every QSMxT this page runs (the TUI, the terminal's command, jobs), for a folder switch. */
  async function stopEverything(): Promise<void> {
    if (page.shell.busy) page.shell.stop();
    for (const j of page.jobs.active) page.jobs.end(j.id);
    for (const id of dock.ids()) if (id.startsWith("shell:")) dock.close(id);
    const until = performance.now() + 5000;
    while (performance.now() < until && (page.shell.busy || page.jobs.active.length)) await new Promise((r) => setTimeout(r, 150));
    await new Promise((r) => setTimeout(r, 600));
  }

  /** With `qsmxt web`: connected to it, its files as /data, then as ever. */
  async function startNative(link: NativeLink): Promise<void> {
    const h = link.hello;
    setRealRoot(h.root);
    const where = `${h.host} · native`;
    page.terminal.writeln(`\x1b[1;38;5;69mQSMbly\x1b[0m: QSMxT on ${h.host} \x1b[2m(native, ${h.cpus} CPUs${h.memory_bytes ? `, ${gb(h.memory_bytes)}` : ""}; /data is ${h.root})\x1b[0m`);
    page.status.setStatus("Connecting…", "busy");
    link.onState = (up) => {
      if (up) page.status.setStatus(where, "native");
      else {
        page.status.setStatus(`Connection to ${h.host} lost · reconnecting…`, "failed");
        const runs = page.jobs.active.filter((j) => /^QSM run/.test(j.title)).length;
        toast(runs
          ? `The connection to qsmxt web on ${h.host} was lost: reconnecting. ${runs} run${runs === 1 ? "" : "s"} keep${runs === 1 ? "s" : ""} going after the server stops, and show here again when it is back.`
          : `The connection to qsmxt web on ${h.host} was lost: reconnecting.`, "error");
      }
    };
    // Runs going on there that this page did not start (a reload, or the server restarted).
    const adopted = new Set<number>();
    link.onJobs = (found) => {
      for (const j of found) {
        if (adopted.has(j.proc)) continue;
        adopted.add(j.proc);
        page.jobs.adopt(j.args, j.proc, j.events, j.log);
      }
    };
    await link.connect();
    void link.findJobs();
    // The datasets' own TUIs this page had before a reload, still running there.
    void page.tui.findDatasetTuis();
    // And its TUI tasks' tabs (New pipeline, Edit, Convert).
    void page.tasks.findAgain();
    // Not WebAssembly: no module to compile (the page's "loaded" checks see one).
    module = {} as WebAssembly.Module;
    moduleSettled(module);
    page.status.setStatus(where, "native");
    page.status.element.title = `QSMxT runs on ${h.host}, natively; /data is ${h.root} there`;
    // What only the in-browser files have: their storage, its footer, linked folders.
    $(".subtitle").textContent = `on ${h.host}`;
    const filesHeading = $("#explorer h2");
    filesHeading.title = `The folder qsmxt web serves on ${h.host} (QSMxT sees it as /data)`;
    const filesPath = filesHeading.querySelector<HTMLElement>(".muted");
    const short = h.home && (h.root === h.home || h.root.startsWith(`${h.home}/`)) ? `~${h.root.slice(h.home.length)}` : h.root;
    link.onRoot = () => {
      toast(`Opening the new folder…`, "info");
      setTimeout(() => location.reload(), 300);
    };
    if (filesPath && h.browse) {
      // The path opens the folder picker (qsmxt web --browse).
      filesPath.classList.add("files-root-pick");
      filesPath.setAttribute("role", "button");
      filesPath.tabIndex = 0;
      const pick = () => pickFolder(link, stopEverything, (t, k) => toast(t, k ?? "info"));
      filesPath.addEventListener("click", pick);
      filesPath.addEventListener("keydown", (e) => { if (e.key === "Enter") pick(); });
    }
    if (filesPath) {
      // Cut from the start (the end names the folder), the whole path on hover.
      filesPath.classList.add("files-root");
      filesPath.replaceChildren(Object.assign(document.createElement("bdi"), { textContent: short }));
      filesPath.title = h.browse ? `${h.root}\nClick: open another folder` : h.root;
    }
    $("#store-note").textContent = `Files are in ${short} on ${h.host}.`;
    $<HTMLButtonElement>("#store-clear").hidden = true;
    void page.storage.showStoreUse();
    await link.attach(vfs);
    page.terminal.writeln("\x1b[2mType \x1b[0;1mhelp\x1b[0;2m for commands; the TUI starts now (press q to leave it).\x1b[0m\r\n");
    await page.files.explorer.refresh();
    page.recogniser.scan();
    // Nothing open (no saved tabs, Welcome turned off): Welcome. The Terminal opens on demand.
    if (!dock.api.totalPanels) page.showWelcome();
    if (page.params.get("start") === "shell") page.shell.showPrompt();
    else page.shell.execute("qsmxt tui");
  }
  return {
    start, moduleReady, failed,
    /** The compiled qsmxt.wasm (natively, a stand-in): undefined until it has loaded. */
    get module(): WebAssembly.Module | undefined { return module; },
  };
}
