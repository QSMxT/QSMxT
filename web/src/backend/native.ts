/** The native back end: QSMxT on the server that serves the page (`qsmxt web`, qsmxt/native.ts). */
import { NativeProcess, type Hello, type NativeLink } from "../qsmxt/native.ts";
import { PROTOCOL } from "../protocol/index.ts";
import { refusalText, type Backend, type SpawnOptions } from "./backend.ts";

export function nativeBackend(link: NativeLink, hello: Hello): Backend {
  const policy = hello.policy;
  return {
    kind: "native",
    host: hello.host,
    root: hello.root,
    canDownload: policy?.download !== false,
    canUpload: policy?.upload !== false,
    shell: policy?.shell ?? "qsmxt",
    refusal: (what) => refusalText(what, hello.host),
    parallelChecks: 3,
    runsAsJobs: true,
    filesOnServer: true,
    freeBytes: async () => {
      const h = await link.call("hello", { protocol: PROTOCOL, client: "qsmxt-page", inline: { max_bytes: 65536, nifti_head: true, sniff: true } }).catch(() => undefined) as { free_bytes?: number | null } | undefined;
      return Number(h?.free_bytes ?? 0) || undefined;
    },
    spawn(o: SpawnOptions) {
      // The browser's own settings (threads, home, temp, caches) are the server's there.
      const { RAYON_NUM_THREADS: _threads, PWD: _pwd, HOME: _home, TMPDIR: _tmp, USER: _user, QSM_MODEL_CACHE: _models, ...env } = o.env;
      return new NativeProcess(link, { args: o.args, env, cwd: o.cwd, pty: o.pty ?? false, output: o.output, size: o.size, event: o.event });
    },
    adopt: (proc, output, size, event) => new NativeProcess(link, { args: [], env: {}, cwd: "/data", pty: false, output, size, event, adopt: proc }),
    loginShell: policy?.shell === "full" ? (output, size) => new NativeProcess(link, { args: [], env: {}, cwd: "/data", pty: true, output, size, shell: true }) : undefined,
    call: ((method: string, ...params: unknown[]) => link.call(method, params[0])) as Backend["call"],
    slice: (path, plane, fraction, mask, outline) => link.slice(path, plane, fraction, mask, outline),
    readFresh: (path) => link.read(path),
    putFile: (abs, file) => link.putFile(abs, file),
  };
}
