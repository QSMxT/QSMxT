/** The browser back end: QSMxT compiled to WebAssembly, on the page's own files (qsmxt/process.ts). */
import { WasiProcess, type HostCalls } from "../qsmxt/process.ts";
import type { Vfs } from "../qsmxt/vfs.ts";
import { refusalText, type Backend, type SpawnOptions } from "./backend.ts";

/** `module`: QSMxT's WebAssembly once compiled (undefined while it loads). */
export function wasiBackend(vfs: Vfs, module: () => WebAssembly.Module | undefined, hostCalls: () => HostCalls): Backend {
  return {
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
      return new WasiProcess({
        module: m, args: ["qsmxt", ...o.args], env: o.env, cwd: o.cwd, vfs, maxPages: o.maxPages,
        host: o.background === "check" ? check : o.background === "preview" ? preview : { ...host, ...(o.event ? { event: o.event } : {}) },
        output: o.output, size: o.size,
      });
    },
  };
}
