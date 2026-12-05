/**
 * QSMxT asked out of sight: the environment its processes get, what it asks of the page (host
 * calls: downloads, dcm2niix), background checks one at a time, `pipelines.show` answers kept for
 * the session, and the Mask preview's long-running process.
 */
import type { Dcm2niixRequest, Dcm2niixResult } from "../dcm2niix-worker.ts";
import type { Spawn } from "../mask/server.ts";
import { LIBRARY } from "../pipelines.ts";
import type { HostCalls } from "../process.ts";
import type { QuietResult } from "../recognise.ts";
import { isTuiEvent } from "../../model/events.ts";
import { fromPage, toPage, type PipelineDetail, type PipelineRef } from "../../protocol/index.ts";
import { splitPath } from "../vfs.ts";
import { errorText, type Page } from "./page.ts";

export type Checks = ReturnType<typeof createQuiet>;

export function createQuiet(page: Page) {
  const { vfs, backend } = page;
  /** A file QSMxT is fetching now (a model's weights), while it comes. */
  let fetching: { name: string; done: number; total: number } | undefined;

  const encoder = new TextEncoder();

  function environment(): Record<string, string> {
    return {
      TERM: "xterm-256color",
      COLORTERM: "truecolor",
      COLUMNS: String(page.terminal.cols),
      LINES: String(page.terminal.rows),
      HOME: "/home/qsmxt",
      TMPDIR: "/tmp",
      USER: "qsmxt",
      QSM_MODEL_CACHE: "/cache/models",
      // Saved pipelines, kept with /data (stored in this browser) rather than the home folder.
      QSMXT_PIPELINES_DIR: LIBRARY,
      RAYON_NUM_THREADS: String(Math.max(1, Math.min(16, navigator.hardwareConcurrency || 4))),
      RUST_BACKTRACE: "0",
    };
  }

  /** A file QSMxT fetches (a model's weights) into `path`: its HTTP status, or why it failed. */
  async function httpGet(url: string, path: string, signal?: AbortSignal): Promise<number | { error: string }> {
    try {
      const response = await fetch(url, { signal });
      if (!response.ok) return response.status;
      const total = Number(response.headers.get("content-length") ?? 0);
      const name = url.split("/").pop()?.split("?")[0] ?? url;
      const chunks: Uint8Array[] = [];
      let done = 0;
      const reader = response.body!.getReader();
      let last = 0;
      for (;;) {
        const { done: finished, value } = await reader.read();
        if (finished) break;
        chunks.push(value);
        done += value.length;
        if (performance.now() - last > 200) {
          fetching = { name, done, total };
          page.activity.update();
          last = performance.now();
        }
      }
      const bytes = new Uint8Array(done);
      let at = 0;
      for (const chunk of chunks) {
        bytes.set(chunk, at);
        at += chunk.length;
      }
      // Stopped meanwhile: nothing is written.
      if (signal?.aborted) return { error: "stopped" };
      const parts = splitPath(path);
      vfs.mkdirp(`/${parts.slice(0, -1).join("/")}`);
      vfs.writeFile(path, bytes);
      return response.status;
    } catch (error) {
      return { error: `${errorText(error)} (the site may not allow downloads from web pages)` };
    }
  }

  const host: HostCalls = {
    async httpGet(url, path, signal) {
      try {
        return await httpGet(url, path, signal);
      } finally {
        fetching = undefined;
        page.activity.update();
      }
    },
    async dcm2niix(args, log, signal) {
      // dcm2niix sees the input folder as /in and writes to /out.
      const input = args[args.length - 1];
      const outIndex = args.indexOf("-o");
      const output = args[outIndex + 1];
      const files: Dcm2niixRequest["files"] = [];
      await vfs.loadAll(input);
      for (const [path, node] of vfs.walk(input)) files.push({ path: path.slice(input.length + 1), data: node.data.slice(0, node.size) });
      const request: Dcm2niixRequest = { args: args.map((a, i) => (i === args.length - 1 ? "/in" : i === outIndex + 1 ? "/out" : a)), files };
      const worker = new Worker(new URL("../dcm2niix-worker.ts", import.meta.url), { type: "module", name: "dcm2niix" });
      try {
        const result = await new Promise<Dcm2niixResult>((resolve, reject) => {
          worker.onmessage = (event: MessageEvent<Dcm2niixResult>) => resolve(event.data);
          worker.onerror = (event) => reject(new Error(event.message));
          signal?.addEventListener("abort", () => reject(new Error("stopped")), { once: true });
          worker.postMessage(request, files.map((f) => f.data.buffer as ArrayBuffer));
        });
        if (signal?.aborted) return -1;
        vfs.mkdirp(output);
        for (const file of result.files) vfs.writeFile(`${output}/${file.name}`, file.data);
        vfs.writeFile(log, encoder.encode(result.log));
        return result.code;
      } catch (error) {
        if (!signal?.aborted) vfs.writeFile(log, encoder.encode(errorText(error)));
        return -1;
      } finally {
        worker.terminate();
      }
    },
    openFile(path) {
      page.files.openFile(path);
    },
    event(json) {
      try {
        if (isTuiEvent(JSON.parse(json))) page.tui.followTui(json);
      } catch {}
    },
  };

  // Runs QSMxT itself is asked about out of sight (`validate --json`, `dicom-convert --dry-run
  // --json`), one at a time, without the terminal.
  const decoder = new TextDecoder();
  let quietQueue: Promise<unknown> = Promise.resolve();
  /** How long a background check may take before it is stopped. */
  const QUIET_LIMIT_S = 60;

  function quiet(args: string[]): Promise<QuietResult> {
    const asked = performance.now();
    const job = quietQueue.then(async () => {
      // A check asked for while QSMxT still compiles waits for it (the stored files are looked at
      // as soon as the page opens).
      if (!(await page.moduleReady)) return { code: -1, stdout: "", stderr: "QSMxT could not load in this browser" };
      return quietProcess(args, asked);
    });
    quietQueue = job.catch(() => undefined);
    return job;
  }

  /**
   * `pipelines.show` for the Dataset view and the Pipelines tabs: answers kept for the session, by
   * the request and the configuration file's time (natively answered in-process; in the browser by
   * `qsmxt serve`, one at a time). `urgent`: the tab in front (natively every request goes at once).
   */
  const showCache = new Map<string, Promise<PipelineDetail>>();
  function pipelineShow(pipeline: PipelineRef, dataset: string | undefined, run: string | undefined, _urgent = false): Promise<PipelineDetail> {
    const file = pipeline.by === "file" ? toPage(pipeline.path) : undefined;
    const params = { pipeline, dataset: dataset ? fromPage(dataset) : null, run: dataset ? run ?? null : null };
    const key = `${JSON.stringify(params)}@${file ? vfs.lookup(file)?.mtime ?? "" : ""}`;
    const known = showCache.get(key);
    if (known) return known;
    const job = backend.call("pipelines.show", params);
    showCache.set(key, job);
    // A failed answer is asked again next time.
    job.catch(() => showCache.delete(key));
    return job;
  }

  /** A background check as a process of its own. */
  function quietProcess(args: string[], asked: number): Promise<QuietResult> {
    return new Promise<QuietResult>((resolve) => {
      if (!page.module) return resolve({ code: -1, stdout: "", stderr: "QSMxT could not load in this browser" });
      const started = performance.now();
      const out: Uint8Array[] = [];
      const err: Uint8Array[] = [];
      const process = backend.spawn({
        args,
        // Short checks: one thread, and a small memory (1 GiB at most) rather than wasm32's 4 GiB.
        env: { ...environment(), TERM: "dumb", COLORTERM: "", NO_COLOR: "1", RAYON_NUM_THREADS: "1", PWD: "/data" },
        maxPages: 16384,
        cwd: "/data",
        background: "check",
        output: (fd, data) => (fd === 1 ? out : err).push(data.slice()),
        size: () => [120, 40],
      });
      const text = (parts: Uint8Array[]) => parts.map((p) => decoder.decode(p, { stream: true })).join("") + decoder.decode();
      const created = performance.now();
      // A check that hangs would hold up every one after it (the recogniser, the BIDS builder).
      const limit = setTimeout(() => {
        err.push(encoder.encode(`\nqsmxt ${args[0]} took longer than ${QUIET_LIMIT_S} s and was stopped`));
        process.kill(124);
      }, QUIET_LIMIT_S * 1000);
      void process.exited.then((code) => {
        clearTimeout(limit);
        const ended = performance.now();
        // Where a background check's time goes (recognise.ts logs the rest): `qsmxtTimings` keeps them.
        const timing = { args: args.join(" "), queued_ms: Math.round(started - asked), setup_ms: Math.round(created - started), run_ms: Math.round(ended - created) };
        console.debug("qsmxt background check", timing);
        const timings = ((window as unknown as { qsmxtTimings?: unknown[] }).qsmxtTimings ??= []);
        timings.push(timing);
        if (timings.length > 50) timings.splice(0, timings.length - 50);
        resolve({ code, stdout: text(out), stderr: text(err) });
      });
    });
  }

  /** A long-running `qsmxt` out of sight, talked to line by line (the Mask preview's server). */
  /** The Mask preview's memory at most, in 64 KiB pages (2 GB). */
  const MASK_PREVIEW_PAGES = 32768;

  const spawnQuiet: Spawn = (args, line) => {
    if (!page.module) throw new Error("QSMxT is still loading");
    const pending = ["", ""];
    const lineDecoder = [new TextDecoder(), new TextDecoder()];
    const process = backend.spawn({
      args,
      env: { ...environment(), TERM: "dumb", COLORTERM: "", NO_COLOR: "1", PWD: "/data" },
      // The Mask preview runs beside the TUI and the jobs: 2 GB at most (masking needs far less
      // than a run), leaving the browser room for them.
      maxPages: MASK_PREVIEW_PAGES,
      cwd: "/data",
      background: "preview",
      output: (fd, data) => {
        const i = fd === 1 ? 0 : 1;
        const lines = (pending[i] + lineDecoder[i].decode(data, { stream: true })).split("\n");
        pending[i] = lines.pop()!;
        for (const text of lines) line(fd, text);
      },
      size: () => [120, 40],
    });
    return { write: (text) => process.writeStdin(encoder.encode(text)), kill: () => process.kill(), exited: process.exited };
  };
  return {
    environment, host, quiet, pipelineShow, spawnQuiet,
    /** A file QSMxT is fetching now (a model's weights), while it comes. */
    get fetching() { return fetching; },
  };
}
