/**
 * The Dataset view's README tab: the dataset's BIDS README (`README`, `README.md` or
 * `README.rst`; Markdown rendered), `dataset_description.json`'s main fields in a small header
 * with what its runs can make (`qsmxt validate`), and Edit / Create README in the page's editor.
 * Writing follows the server's policy: read-only where uploads are off.
 */
import DOMPurify from "dompurify";
import { marked } from "marked";
import { ask } from "../app/ui.ts";
import { editor } from "../app/viewers.ts";
import { capabilitySummary } from "./capabilities.ts";
import type { ValidateReport } from "./recognise.ts";
import type { Vfs } from "./vfs.ts";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

export interface ReadmeHost {
  vfs: Vfs;
  /** Whether files may be written here (the server's policy). */
  canWrite: boolean;
  report?: ValidateReport;
  note(text: string): void;
}

/** The README's names BIDS allows, in the order looked for. */
const NAMES = ["README.md", "README", "README.rst", "README.txt"];

/** The dataset's README, if it has one. */
export function readmeOf(vfs: Vfs, bids: string): string | undefined {
  let names: string[] = [];
  try {
    names = vfs.list(bids).map(([name]) => name);
  } catch {}
  for (const want of NAMES) {
    const found = names.find((n) => n.toLowerCase() === want.toLowerCase());
    if (found) return `${bids}/${found}`;
  }
  return undefined;
}

/** dataset_description.json's fields shown, in this order (others are left out). */
const FIELDS: [string, string][] = [
  ["Authors", "Authors"], ["License", "License"], ["DatasetType", "Type"], ["BIDSVersion", "BIDS"],
  ["DatasetDOI", "DOI"], ["Funding", "Funding"], ["HowToAcknowledge", "How to acknowledge"], ["ReferencesAndLinks", "References"],
];

function text(value: unknown): string {
  if (Array.isArray(value)) return value.map(text).filter(Boolean).join(", ");
  if (value && typeof value === "object") return text((value as { Name?: unknown }).Name ?? "");
  return value === undefined || value === null ? "" : String(value);
}

/** Whether text reads as Markdown: headings, lists, tables, fenced code, links or emphasis. */
function looksLikeMarkdown(text: string): boolean {
  return /^(#{1,6} |\s*[-*+] |\s*\d+\. |```|\|.*\|)|\[[^\]]+\]\([^)]+\)|\*\*[^*]+\*\*|`[^`]+`/m.test(text);
}

export class ReadmePanel {
  readonly element = el("div", "readme-tab");
  private editing: { save(): void; dispose?(): void } | undefined;
  private dirty = false;

  constructor(private readonly host: ReadmeHost, private readonly bids: string) {
    void this.render();
  }

  dispose(): void {
    this.editing?.dispose?.();
  }

  private async header(): Promise<HTMLElement> {
    const head = el("div", "readme-head");
    let description: Record<string, unknown> = {};
    try {
      description = JSON.parse(new TextDecoder().decode(await this.host.vfs.load(`${this.bids}/dataset_description.json`))) as Record<string, unknown>;
    } catch {}
    head.append(el("h2", "", text(description.Name) || this.bids.split("/").pop() || this.bids));
    if (this.host.report?.runs.length) head.append(el("p", "readme-summary", capabilitySummary(this.host.report)));
    const facts = el("dl", "readme-facts");
    for (const [key, label] of FIELDS) {
      const value = text(description[key]);
      if (!value) continue;
      const dd = el("dd", "", value);
      if (key === "DatasetDOI" && /^(doi:|https?:)/i.test(value)) {
        dd.replaceChildren();
        const a = el("a", "", value);
        a.href = value.startsWith("doi:") ? `https://doi.org/${value.slice(4)}` : value;
        a.target = "_blank";
        a.rel = "noopener";
        dd.append(a);
      }
      facts.append(el("dt", "", label), dd);
    }
    if (facts.children.length) head.append(facts);
    return head;
  }

  private async render(): Promise<void> {
    this.editing?.dispose?.();
    this.editing = undefined;
    this.dirty = false;
    const head = await this.header();
    const path = readmeOf(this.host.vfs, this.bids);
    const bar = el("div", "readme-bar");
    const body = el("div", "readme-body");
    if (!path) {
      body.append(el("p", "muted", "This dataset has no README."));
      const create = this.button("Create README", "Write a README.md for this dataset", () => this.edit(`${this.bids}/README.md`, `# ${head.querySelector("h2")?.textContent ?? ""}\n\n`));
      bar.append(el("span", "muted", "README"), el("span", "run-head-gap"), create);
      this.element.replaceChildren(head, bar, body);
      return;
    }
    const name = path.split("/").pop()!;
    let content = "";
    try {
      content = new TextDecoder().decode(await this.host.vfs.load(path));
    } catch {
      body.append(el("p", "muted", `${name} could not be read.`));
    }
    if (/\.rst$/i.test(name)) {
      if (content) body.append(el("pre", "readme-text", content));
    } else if (content) {
      // Markdown (README.md, or a README that reads as Markdown) rendered as the Methods text is;
      // plain text keeps its line breaks. Links open in a tab of their own.
      body.classList.add("markdown", "run-methods");
      const md = /\.md$/i.test(name) || looksLikeMarkdown(content);
      body.innerHTML = DOMPurify.sanitize(marked.parse(content, { async: false, breaks: !md, gfm: true }));
      for (const a of body.querySelectorAll<HTMLAnchorElement>("a[href]")) {
        a.target = "_blank";
        a.rel = "noopener noreferrer";
      }
      this.images(body, path);
    }
    bar.append(el("span", "muted", name), el("span", "run-head-gap"), this.button("Edit", `Edit ${name}`, () => this.edit(path, content)));
    this.element.replaceChildren(head, bar, body);
  }

  /**
   * The README's images: the dataset's own (a path beside the README) read from its files; any
   * other server's never fetched (a shared dataset's README could follow whoever opens it), a link
   * in its place.
   */
  private images(body: HTMLElement, readme: string): void {
    const dir = readme.replace(/\/[^/]*$/, "");
    for (const img of body.querySelectorAll<HTMLImageElement>("img")) {
      const src = img.getAttribute("src") ?? "";
      img.removeAttribute("src");
      img.removeAttribute("srcset");
      if (/^([a-z][a-z0-9+.-]*:|\/\/)/i.test(src)) {
        const link = el("a", "readme-external", `[image: ${img.alt || src}]`);
        if (/^https?:/i.test(src)) {
          link.href = src;
          link.target = "_blank";
          link.rel = "noopener noreferrer";
          link.title = `${src} (not loaded: another server)`;
        }
        img.replaceWith(link);
        continue;
      }
      const path = src.startsWith("/") ? `${this.bids}${src}` : `${dir}/${src}`;
      const parts: string[] = [];
      for (const p of path.split("/")) {
        if (p === "..") parts.pop();
        else if (p !== "." && p !== "") parts.push(p);
      }
      const file = `/${parts.join("/")}`;
      if (!file.startsWith(`${this.bids}/`)) continue;
      void this.host.vfs.load(file).then((bytes) => {
        img.src = URL.createObjectURL(new Blob([bytes.slice()]));
      }, () => img.replaceWith(el("span", "muted", `[image not found: ${src}]`)));
    }
  }

  /** A bar button; disabled, with the reason, where files cannot be written. */
  private button(label: string, title: string, run: () => void): HTMLButtonElement {
    const b = el("button", "run-head-button", label);
    b.type = "button";
    b.title = this.host.canWrite ? title : "Read-only: writing files is off on this server (its policy)";
    b.disabled = !this.host.canWrite;
    b.addEventListener("click", run);
    return b;
  }

  /** The editor in the README's place: Save writes the file, Cancel goes back (asked if changed). */
  private edit(path: string, content: string): void {
    const name = path.split("/").pop()!;
    const state = el("span", "muted", `Editing ${name}`);
    const view = editor(name, new TextEncoder().encode(content), (bytes) => {
      try {
        this.host.vfs.writeFile(path, bytes.slice());
        this.host.note(`${name} saved`);
        void this.render();
      } catch (error) {
        this.host.note(`Could not save ${name}: ${error instanceof Error ? error.message : String(error)}`);
      }
    }, (dirty) => {
      this.dirty = dirty;
      state.textContent = `Editing ${name}${dirty ? " · ● unsaved · Ctrl+S saves" : ""}`;
    });
    this.editing = view;
    const save = el("button", "run-head-button", "Save");
    save.type = "button";
    save.addEventListener("click", () => view.save());
    const cancel = el("button", "run-head-button", "Cancel");
    cancel.type = "button";
    cancel.addEventListener("click", () => void (async () => {
      if (this.dirty && !await ask(`${name} has unsaved changes.`, { confirm: "Discard them", cancel: "Keep editing", danger: true })) return;
      void this.render();
    })());
    const bar = el("div", "readme-bar");
    bar.append(state, el("span", "run-head-gap"), cancel, save);
    const head = this.element.querySelector(".readme-head");
    view.element.classList.add("readme-editor");
    this.element.replaceChildren(...(head ? [head] : []), bar, view.element);
    view.shown?.();
  }
}
