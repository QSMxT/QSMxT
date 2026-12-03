/** The browser back end: QSMxT compiled to WebAssembly, on the page's own files (qsmxt/process.ts). */
import { WasiProcess, type HostCalls } from "../qsmxt/process.ts";
import type { Vfs } from "../qsmxt/vfs.ts";
import { refusalText, type Backend, type SpawnOptions } from "./backend.ts";
import { ServeV1 } from "./serve.ts";

/** `module`: QSMxT's WebAssembly once compiled (undefined while it loads). */
let runIds = 0;

export function wasiBackend(vfs: Vfs, module: () => WebAssembly.Module | undefined, hostCalls: () => HostCalls, env: () => Record<string, string>, ready: () => Promise<unknown>): Backend {
  const backend: Backend = {
    kind: "wasi",
    root: "/data",
    canDownload: true,
    canUpload: true,
    shell: "qsmxt",
    refusal: (what) => refusalText(what, undefined),
    parallelChecks: 1,
    runsAsJobs: false,
    filesOnServer: false,
    spawn(o: SpawnOptions) {
      const m = module();
      if (!m) throw new Error("QSMxT is still loading");
      const host = hostCalls();
      // Out of sight: no files opened, no events (and a check fetches nothing).
      const preview: HostCalls = { ...host, openFile: () => {}, event: () => {} };
      const check: HostCalls = { ...preview, httpGet: async () => ({ error: "not in a background check" }) };
      // Its events carry data paths (as natively), except the TUI's, whose page link keeps the
      // page's paths.
      // A run's events carry the id the page gives it (PROTOCOL.md §4.1).
      const args = o.args[0] === "run" && !o.args.includes("--run-id") ? [...o.args, "--run-id", `page-${Date.now().toString(36)}-${++runIds}`] : o.args;
      return new WasiProcess({
        module: m, args: ["qsmxt", ...args], env: o.args[0] === "tui" ? o.env : { ...o.env, QSMXT_DATA_ROOT: "/data" }, cwd: o.cwd, vfs, maxPages: o.maxPages,
        host: o.background === "check" ? check : o.background === "preview" ? preview : { ...host, ...(o.event ? { event: o.event } : {}) },
        output: o.output, size: o.size,
      });
    },
    // Asked before QSMxT has compiled: answered once it has.
    call: ((method: string, ...params: unknown[]) => ready().then(() => serve.call(method, params[0]))) as Backend["call"],
  };
  const serve = new ServeV1((o) => backend.spawn(o), env);
  return backend;
}
