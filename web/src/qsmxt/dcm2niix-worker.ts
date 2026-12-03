/// <reference lib="webworker" />
/**
 * dcm2niix (`@niivue/dcm2niix`, the JPEG-capable build) for `qsmxt dicom-convert` in the browser:
 * one conversion per worker. The page sends the input files and dcm2niix's arguments with
 * `/in` and `/out` for the input and output folders; this returns the files dcm2niix wrote and
 * everything it printed.
 */
import Module from "../../node_modules/@niivue/dcm2niix/dist/dcm2niix.jpeg.js";
import wasmUrl from "../../node_modules/@niivue/dcm2niix/dist/dcm2niix.jpeg.wasm?url";

declare const self: DedicatedWorkerGlobalScope;

export interface Dcm2niixRequest {
  args: string[];
  files: { path: string; data: Uint8Array }[];
}

export interface Dcm2niixResult {
  code: number;
  log: string;
  files: { name: string; data: Uint8Array }[];
}

self.onmessage = async (event: MessageEvent<Dcm2niixRequest>) => {
  const lines: string[] = [];
  try {
    const mod = await Module({
      noInitialRun: true,
      locateFile: () => wasmUrl,
      print: (line: string) => lines.push(line),
      printErr: (line: string) => lines.push(line),
    });
    const fs = mod.FS;
    fs.mkdir("/in");
    fs.mkdir("/out");
    for (const file of event.data.files) {
      const parts = file.path.split("/").filter(Boolean);
      let dir = "/in";
      for (const part of parts.slice(0, -1)) {
        dir += `/${part}`;
        try { fs.mkdir(dir); } catch { /* exists */ }
      }
      fs.writeFile(`${dir}/${parts[parts.length - 1]}`, file.data);
    }
    let code: number;
    try {
      code = mod.callMain(event.data.args);
    } catch (error) {
      code = typeof (error as { status?: number }).status === "number" ? (error as { status: number }).status : 1;
    }
    const files = (fs.readdir("/out") as string[])
      .filter((name) => !name.startsWith("."))
      .map((name) => ({ name, data: fs.readFile(`/out/${name}`) as Uint8Array }));
    const result: Dcm2niixResult = { code, log: lines.join("\n"), files };
    self.postMessage(result, files.map((f) => f.data.buffer as ArrayBuffer));
  } catch (error) {
    lines.push(`dcm2niix failed: ${error instanceof Error ? error.message : error}`);
    const result: Dcm2niixResult = { code: -1, log: lines.join("\n"), files: [] };
    self.postMessage(result);
  }
};
