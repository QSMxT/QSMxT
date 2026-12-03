import type { Niivue } from "@niivue/niivue";
import { blobUrl, NiivueView } from "./niivueview.ts";

/**
 * Every NiiVue view's options: the three planes without the 3D render tile (little use for these
 * images), side by side in one row. A mesh still opens in the render view.
 */
export { blobUrl, NIIVUE_OPTIONS } from "./niivueview.ts";
import { indentWithTab } from "@codemirror/commands";
import { LanguageDescription } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { Compartment, EditorState, Prec } from "@codemirror/state";
import { oneDark } from "@codemirror/theme-one-dark";
import { EditorView, keymap } from "@codemirror/view";
import { basicSetup } from "codemirror";
import { marked } from "marked";

export interface View {
  element: HTMLElement;
  focus?: () => void;
  /** Called when the tab becomes visible. */
  shown?: () => void;
  dispose?: () => void;
  /** The NiiVue instance, for a view that shows one. */
  niivue?: Niivue;
}

const VOLUME = /\.(nii(\.gz)?|mgz|mgh|nrrd|nhdr|mha|mhd|head|mif(\.gz)?)$/i;
const MESH = /\.(gii|obj|stl|vtk|mz3|ply|pial|white|inflated|sphere|smoothwm|trk|tck|trx)$/i;
const IMAGE = /\.(png|jpe?g|gif|webp|bmp|svg)$/i;
const TEXT = /\.(txt|log|md|markdown|json|csv|tsv|py|sh|m|r|jl|js|ts|yaml|yml|toml|ini|cfg|conf|xml|bvec|bval|tex|lua|c|h|cpp|rs|mat\.txt)$/i;
const MAX_TEXT = 4 * 1024 * 1024;
const MAX_ROWS = 5000;

export const NIIVUE = new RegExp(`${VOLUME.source}|${MESH.source}`, "i");

function mime(name: string): string {
  const extension = name.toLowerCase().split(".").pop() ?? "";
  return ({ png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp",
    bmp: "image/bmp", svg: "image/svg+xml", pdf: "application/pdf", html: "text/html", htm: "text/html" } as Record<string, string>)[extension]
    ?? "application/octet-stream";
}

function looksLikeText(bytes: Uint8Array): boolean {
  const sample = bytes.subarray(0, 8192);
  if (sample.includes(0)) return false;
  try {
    new TextDecoder("utf-8", { fatal: true }).decode(sample.subarray(0, Math.max(0, sample.length - 4)));
    return true;
  } catch {
    return false;
  }
}

function text(bytes: Uint8Array): string {
  const decoded = new TextDecoder().decode(bytes.subarray(0, MAX_TEXT));
  return bytes.length > MAX_TEXT ? `${decoded}\n… (first ${MAX_TEXT / 1024 / 1024} MB shown)` : decoded;
}

function pre(content: string): View {
  const element = document.createElement("pre");
  element.className = "view-text";
  element.textContent = content;
  return { element };
}

/** Renders untrusted HTML in a frame with no access to the page. */
function frame(html: string, scripts = false): View {
  const element = document.createElement("iframe");
  element.className = "view-frame";
  element.sandbox.value = scripts ? "allow-scripts" : "";
  element.srcdoc = html;
  return { element };
}

function table(source: string, separator: string): View {
  const element = document.createElement("div");
  element.className = "view-table";
  const rows = source.split(/\r?\n/).filter((line) => line.length);
  const parse = (line: string) => {
    const cells: string[] = [];
    let cell = "";
    let quoted = false;
    for (let i = 0; i < line.length; i++) {
      const char = line[i];
      if (quoted) {
        if (char === '"' && line[i + 1] === '"') { cell += '"'; i++; }
        else if (char === '"') quoted = false;
        else cell += char;
      } else if (char === '"') quoted = true;
      else if (char === separator) { cells.push(cell); cell = ""; }
      else cell += char;
    }
    cells.push(cell);
    return cells;
  };
  const grid = document.createElement("table");
  for (const [index, line] of rows.slice(0, MAX_ROWS).entries()) {
    const row = grid.insertRow();
    for (const value of parse(line)) {
      const cell = document.createElement(index === 0 ? "th" : "td");
      cell.textContent = value;
      row.append(cell);
    }
  }
  element.append(grid);
  if (rows.length > MAX_ROWS) {
    const more = document.createElement("p");
    more.className = "muted";
    more.textContent = `First ${MAX_ROWS} of ${rows.length} rows shown.`;
    element.append(more);
  }
  return { element };
}

function niivue(bytes: Uint8Array, name: string): View {
  const view = new NiivueView();
  let loaded = false;
  return {
    element: view.element,
    get niivue() { return view.nv; },
    shown: () => {
      view.shown();
      if (loaded) return;
      loaded = true;
      if (MESH.test(name)) {
        // Again on a new NiiVue, should the context pool park this view.
        void view.show(async (nv) => {
          const url = blobUrl(bytes);
          nv.setSliceType(nv.sliceTypeRender);
          try {
            await nv.loadMeshes([{ url, name }]);
          } finally {
            URL.revokeObjectURL(url);
          }
        });
      } else void view.load([{ name, bytes }]);
    },
    dispose: () => view.dispose(),
  };
}

function binary(bytes: Uint8Array, name: string): View {
  const lines = [`${name} · ${bytes.length.toLocaleString()} bytes · no viewer for this type`, ""];
  for (let offset = 0; offset < Math.min(bytes.length, 512); offset += 16) {
    const row = [...bytes.subarray(offset, offset + 16)];
    lines.push(`${offset.toString(16).padStart(6, "0")}  ${row.map((b) => b.toString(16).padStart(2, "0")).join(" ").padEnd(48)}  ${row.map((b) => (b >= 32 && b < 127 ? String.fromCharCode(b) : ".")).join("")}`);
  }
  return pre(lines.join("\n"));
}

/** A view for a workspace file, chosen by its name and contents. */
export function viewFor(name: string, bytes: Uint8Array): View {
  if (NIIVUE.test(name)) return niivue(bytes, name);
  if (IMAGE.test(name) || /\.pdf$/i.test(name)) {
    const url = blobUrl(bytes, mime(name));
    const element = document.createElement(/\.pdf$/i.test(name) ? "iframe" : "img") as HTMLImageElement | HTMLIFrameElement;
    element.className = element instanceof HTMLImageElement ? "view-image" : "view-frame";
    element.src = url;
    return { element, dispose: () => URL.revokeObjectURL(url) };
  }
  if (/\.html?$/i.test(name)) return frame(text(bytes), true);
  if (!TEXT.test(name) && !looksLikeText(bytes)) return binary(bytes, name);
  const content = text(bytes);
  if (/\.(md|markdown)$/i.test(name)) {
    const body = marked.parse(content, { async: false, breaks: false });
    return frame(`<!doctype html><meta charset="utf-8"><style>
      body{font:15px/1.6 system-ui,sans-serif;max-width:860px;margin:24px auto;padding:0 20px;color:#e6e8ec;background:#111318}
      a{color:#5aa9ff}code,pre{background:#1a1d24;border-radius:4px}pre{padding:10px;overflow:auto}code{padding:1px 4px}
      table{border-collapse:collapse}td,th{border:1px solid #2c313b;padding:4px 8px}img{max-width:100%}</style>${body}`);
  }
  if (/\.csv$/i.test(name)) return table(content, ",");
  if (/\.tsv$/i.test(name)) return table(content, "\t");
  if (/\.json$/i.test(name)) {
    try {
      return pre(JSON.stringify(JSON.parse(content), null, 2));
    } catch {
      return pre(content);
    }
  }
  return pre(content);
}

/** Whether a file can be edited as text in the page. */
export function editable(name: string, bytes: Uint8Array): boolean {
  return !NIIVUE.test(name) && !IMAGE.test(name) && !/\.pdf$/i.test(name) && bytes.length <= MAX_TEXT &&
    (TEXT.test(name) || /\.html?$/i.test(name) || looksLikeText(bytes));
}

/**
 * A code editor with syntax highlighting chosen by file name. `save`
 * receives the new contents (Ctrl+S or ⌘S).
 */
export function editor(name: string, bytes: Uint8Array, save: (bytes: Uint8Array) => void, changed: (dirty: boolean) => void): View & { save(): void } {
  const element = document.createElement("div");
  element.className = "view-editor";
  const language = new Compartment();
  let saved = "";
  const doSave = () => {
    saved = view.state.doc.toString();
    save(new TextEncoder().encode(saved));
    changed(false);
    return true;
  };
  const view = new EditorView({
    parent: element,
    state: EditorState.create({
      doc: new TextDecoder().decode(bytes),
      extensions: [
        basicSetup,
        oneDark,
        Prec.highest(keymap.of([indentWithTab, { key: "Mod-s", run: doSave, preventDefault: true }])),
        language.of([]),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) changed(update.state.doc.toString() !== saved);
        }),
      ],
    }),
  });
  saved = view.state.doc.toString();
  // Shell scripts without an extension are common in containers.
  const description = LanguageDescription.matchFilename(languages, name) ??
    (/^#!.*\b(ba|z|da)?sh\b/.test(saved) ? LanguageDescription.matchLanguageName(languages, "shell") : null);
  void description?.load().then((support) => view.dispatch({ effects: language.reconfigure(support) }));
  return {
    element,
    shown: () => view.requestMeasure(),
    dispose: () => view.destroy(),
    save: () => void doSave(),
    focus: () => view.focus(),
  } as View & { save(): void };
}
