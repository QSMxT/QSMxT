/**
 * The files at /data: the explorer, a file or a view in a panel, uploads and drops, the example
 * dataset, zip downloads, a NIfTI file's metadata, and one image over another.
 */
import { Gunzip } from "fflate";
import { Explorer } from "../../app/explorer.ts";
import { formatSize, type Entry } from "../../app/files.ts";
import { shownPaths } from "../../app/paths.ts";
import { ask, toast } from "../../app/ui.ts";
import { blobUrl, editable, editor, viewFor, type View } from "../../app/viewers.ts";
import type { PanelSpec } from "../dock.ts";
import { downloadZip as zipDownload, type ZipItem } from "../download.ts";
import { quote } from "../guide.ts";
import { overlayKind } from "../outputs.ts";
import { LIBRARY } from "../pipelines.ts";
import { inVariantsOwn } from "../datamodel.ts";
import { isLoaded } from "../vfs.ts";
import type { RunState } from "../views/dataset/view.ts";
import { layeredView, layerStyle } from "../volumes.ts";
import { $, button, dataPath, errorText, type Page } from "./page.ts";

const EXAMPLE_BASE = "https://huggingface.co/datasets/qsmxt/qsm-example-data/resolve/main";
export const EXAMPLE_DIR = "/data/qsm-example";
/** In the example's folder while it downloads ([`fetchExample`]). */
export const EXAMPLE_MARKER = ".downloading";

export type Files = ReturnType<typeof createFiles>;

/** Where a file's panel is: a dock tab, or a Dataset tab's File view. */
export interface FilePlace {
  isPreview(path: string): boolean;
  setDirty(path: string, dirty: boolean): void;
  /** An edited preview stays. */
  pin(path: string): void;
  /** Read again into its panel (Reload, Edit, Preview). */
  reopen(path: string, mode: "edit" | "view", preview: boolean): void;
}

/** A file's panel: its bar (path, Save, Edit or Preview, Reload, Download) over its editor or viewer. */
export interface FilePanel {
  readonly element: HTMLElement;
  readonly view: View;
  /** Its path now (a move in the explorer changes it). */
  readonly file: { path: string };
  readonly name: string;
  readonly editing: boolean;
  readonly canEdit: boolean;
  /** Its unsaved edits, if any, discarded or kept (asked first): whether it may close. */
  confirmClose(): boolean | Promise<boolean>;
  dispose(): void;
  /** The file was moved to `to`. */
  moved(to: string): void;
}


export function createFiles(page: Page) {
  const { vfs, dock, backend } = page;
  const decoder = new TextDecoder();
  /** The explorer's view of /data (paths relative to it). */
  const workspace = {
    abs: (path: string) => `/data${path ? `/${path}` : ""}`,
    async list(path: string): Promise<Entry[]> {
      // A folder not listed yet (natively, a run's intermediate files): listed when opened.
      await vfs.lazy?.(this.abs(path));
      return vfs.list(this.abs(path))
        // The saved pipelines' folder is shown in the Datasets tab's Pipelines, not as files.
        .filter(([name]) => path || name !== ".qsmxt")
        .map(([name, node]) => ({ name, path: path ? `${path}/${name}` : name, dir: node.kind === "dir", size: node.kind === "file" ? node.size : undefined }))
        .sort((a, b) => Number(b.dir) - Number(a.dir) || a.name.localeCompare(b.name));
    },
    async read(path: string): Promise<Uint8Array> {
      return (await vfs.load(this.abs(path))).slice();
    },
    async write(path: string, bytes: Uint8Array): Promise<void> {
      vfs.writeFile(this.abs(path), bytes);
    },
    async remove(path: string): Promise<void> {
      vfs.remove(this.abs(path));
    },
    async rename(from: string, to: string): Promise<void> {
      if (vfs.exists(this.abs(to))) throw new Error(`/data/${to} already exists`);
      vfs.rename(this.abs(from), this.abs(to));
    },
    async mkdir(path: string): Promise<void> {
      vfs.mkdirp(this.abs(path));
    },
    async exists(path: string): Promise<boolean> {
      return vfs.exists(this.abs(path));
    },
    async unique(dir: string, name: string): Promise<string> {
      const dot = name.indexOf(".");
      const [stem, extension] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
      for (let i = 0; ; i++) {
        const candidate = `${dir ? `${dir}/` : ""}${stem}${i ? `-${i}` : ""}${extension}`;
        if (!vfs.exists(this.abs(candidate))) return candidate;
      }
    },
  };

  /** Unsaved editors, by panel id. */
  const unsaved = new Set<string>();

  /** Formats shown rendered on Preview: the editor is the default view of every text file. */
  const PREVIEW = /\.(md|markdown|csv|tsv)$/i;

  /** The open file panels, by panel id (the file's path): how each follows its file's moves. */
  const fileTabs = new Map<string, { editing: boolean; canEdit: boolean; moved(to: string): void }>();

  interface OpenOptions {
    /** A preview tab (a single click in the explorer): the next preview replaces it. */
    preview?: boolean;
    /** Read the file again into its open panel (Reload, Edit, Preview), instead of showing it. */
    replace?: boolean;
    /** A panel of its own even for a dataset's file ("Open in a tab of its own"). */
    ownTab?: boolean;
  }

  /** Reads `path` and makes its panel (undefined, said why, when it cannot be read). */
  function filePanel(path: string, mode: boolean | "edit" | "view", place: FilePlace): FilePanel | undefined {
    let name = path.split("/").pop()!;
    let bytes: Uint8Array;
    try {
      bytes = vfs.readFile(path).slice();
    } catch (error) {
      toast(`Could not open ${path}: ${errorText(error)}`);
      return undefined;
    }
    const wantsEditor = mode === true || mode === "edit";
    const canEdit = editable(name, bytes);
    // Rendered by default: HTML reports. Everything else that is text opens in the editor.
    const editing = canEdit && (wantsEditor || (mode === false && !/\.html?$/i.test(name)));
    // The file's path now: a move in the explorer changes it (and the panel's id).
    const file = { path };
    const dirty = document.createElement("span");
    dirty.className = "dirty";
    const where = document.createElement("code");
    where.textContent = `${path} · ${formatSize(bytes.length)}`;
    const view: View & { save?: () => void } = editing
      ? editor(name, bytes, async (contents) => {
        // Moved or deleted outside this tab (by a command or the shell): saving would bring it back
        // at the old place, so ask first.
        if (!vfs.exists(file.path) && !await ask(`${file.path} was moved or deleted since it was opened. Save it there again?`, { confirm: "Save it there" })) return;
        vfs.writeFile(file.path, contents.slice());
        where.textContent = `${file.path} · ${formatSize(contents.length)}`;
        dirty.textContent = "";
        unsaved.delete(file.path);
        place.setDirty(file.path, false);
      }, (changed) => {
        dirty.textContent = changed ? "● unsaved · Ctrl+S saves" : "";
        if (changed) unsaved.add(file.path);
        else unsaved.delete(file.path);
        place.setDirty(file.path, changed);
        if (changed) place.pin(file.path);
      })
      : viewFor(name, bytes);
    unsaved.delete(path);
    const panel = document.createElement("div");
    panel.className = "panel";
    const bar = document.createElement("div");
    bar.className = "panel-bar";
    // Download: the file as it is when clicked (after a Save too), not as it was opened.
    const download = button("Download", "Download this file", async () => {
      let current: Uint8Array;
      try {
        current = await vfs.load(file.path);
      } catch (error) {
        return toast(`Could not read ${file.path}: ${errorText(error)}`);
      }
      const link = document.createElement("a");
      link.href = blobUrl(current);
      link.download = name;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 30000);
    });
    /** Switches the panel between the editor and the rendered file, keeping unsaved edits only if asked. */
    const switchTo = async (next: "edit" | "view") => {
      if (unsaved.has(file.path) && !await ask(`${name} has unsaved changes.`, { confirm: "Discard them", cancel: "Keep editing", danger: true })) return;
      place.reopen(file.path, next, place.isPreview(file.path));
    };
    bar.append(where, dirty);
    if (editing) {
      bar.append(button("Save", "Save (Ctrl+S): QSMxT sees the change", () => view.save?.()));
      if (PREVIEW.test(name)) bar.append(button("Preview", "Show the saved file rendered", () => void switchTo("view")));
    } else if (canEdit) bar.append(button("Edit", "Edit as text", () => void switchTo("edit")));
    bar.append(button("Reload", "Read the file again", () => void switchTo(editing ? "edit" : "view")), download);
    panel.append(bar, view.element);
    return {
      element: panel, view, file, editing, canEdit,
      get name() { return name; },
      confirmClose: () => !unsaved.has(file.path) ||
        ask(`${name} has unsaved changes.`, { confirm: "Close without saving", cancel: "Keep open", danger: true }),
      dispose: () => {
        view.dispose?.call(view);
        unsaved.delete(file.path);
      },
      moved(to: string) {
        if (unsaved.delete(file.path)) unsaved.add(to);
        file.path = to;
        name = to.split("/").pop()!;
        const node = vfs.lookup(to);
        where.textContent = `${to} · ${formatSize(node?.kind === "file" ? node.size : bytes.length)}`;
      },
    };
  }

  /** A file kept in the browser and not read yet: read first (then `then`). False when it is ready now. */
  function readFirst(path: string, then: () => void): boolean {
    const stored = vfs.lookup(path);
    if (stored?.kind !== "file" || isLoaded(stored)) return false;
    void vfs.ensure(stored).then(then, (error) => toast(`Could not read ${path}: ${errorText(error)}`));
    return true;
  }

  /**
   * Opens the file at absolute `path`. A file of a dataset opens in its Dataset tab (an image in its
   * Data view, on its run; anything else in its File view); other files in a panel of their own:
   * text in the editor (`"view"`: rendered or read-only instead), other files in their viewer. A
   * file that is open already is shown (and kept, if it was a preview), unless `replace` or a
   * request to edit it asks for it again.
   */
  function openFile(path: string, mode: boolean | "edit" | "view" = false, options: OpenOptions = {}): void {
    if (readFirst(path, () => openFile(path, mode, options))) return;
    if (!options.ownTab && page.views.openInDataset(path, mode, options.replace)) return;
    const open = fileTabs.get(path);
    const wantsEditor = mode === true || mode === "edit";
    if (open && dock.has(path) && !options.replace && !(wantsEditor && open.canEdit && !open.editing)) {
      if (!options.preview) dock.pin(path);
      dock.focus(path);
      return;
    }
    const made = filePanel(path, mode, {
      isPreview: (p) => dock.isPreview(p),
      setDirty: (p, dirty) => dock.handle(p).setDirty(dirty),
      pin: (p) => dock.handle(p).pin(),
      reopen: (p, next, preview) => openFile(p, next, { replace: true, preview, ownTab: true }),
    });
    if (!made) return;
    const record = {
      editing: made.editing,
      canEdit: made.canEdit,
      moved(to: string) {
        fileTabs.delete(made.file.path);
        fileTabs.set(to, record);
        made.moved(to);
      },
    };
    fileTabs.set(path, record);
    dock.open({
      id: path,
      title: made.name,
      tooltip: path,
      preview: options.preview,
      view: {
        element: made.element,
        shown: () => made.view.shown?.(),
        focus: () => made.view.focus?.(),
        get niivue() { return made.view.niivue; },
        dispose: () => {
          made.dispose();
          if (fileTabs.get(made.file.path) === record) fileTabs.delete(made.file.path);
        },
      },
      confirmClose: () => made.confirmClose(),
    });
    if (made.editing && !options.preview) made.view.focus?.();
  }

  /** Panels of files under `from` (a moved or renamed file or folder) follow it to `to`. */
  function filesMoved(from: string, to: string): void {
    for (const id of dock.ids()) {
      if (id !== from && !id.startsWith(`${from}/`)) continue;
      const next = to + id.slice(from.length);
      fileTabs.get(id)?.moved(next);
      dock.rename(id, next, next.split("/").pop(), next);
    }
  }

  /** Shows `view` in a panel that is not a file's (a run, an overlay, metadata). */
  function openView(key: string, name: string, view: View, note = "", position?: PanelSpec["position"], pathBar = true): void {
    const panel = document.createElement("div");
    panel.className = "panel";
    const bar = document.createElement("div");
    bar.className = "panel-bar";
    const where = document.createElement("code");
    where.textContent = shownPaths(note || name);
    bar.append(where);
    // A view that names its own folder (the Dataset view) goes without the path line.
    if (pathBar) panel.append(bar);
    else panel.style.gridTemplateRows = "minmax(0, 1fr)";
    panel.append(view.element);
    dock.open({
      id: key,
      title: name,
      tooltip: note || name,
      ...(position ? { position } : {}),
      view: {
        element: panel,
        shown: () => view.shown?.(),
        focus: () => view.focus?.(),
        get niivue() { return view.niivue; },
        dispose: () => view.dispose?.(),
      },
    });
  }

  // Explorer.

  const explorer = new Explorer($("#tree"), workspace, {
    open: (path, editing, preview) => openFile(workspace.abs(path), editing ? "edit" : false, { preview }),
    terminalHere: (dir) => {
      if (page.shell.busy) return toast("Wait for the running command to finish (or stop it).", "info");
      page.shell.execute(`cd ${quote(workspace.abs(dir))}`);
      dock.focus("terminal");
    },
    renamed: (from, to) => filesMoved(workspace.abs(from), workspace.abs(to)),
    deleted: (path) => {
      for (const open of dock.ids()) {
        const rel = dataPath(open);
        if (rel !== undefined && (rel === path || rel.startsWith(`${path}/`))) dock.close(open);
      }
    },
    error: (message) => toast(message),
  }, {
    emptyText: "Drop files or folders here (NIfTI, BIDS or DICOM), or:",
    emptyActions: [["Upload files", "#upload"], ["Upload a folder", "#upload-folder"], ["Get example data", "#example"]],
    // The real folder, with qsmxt web.
    location: backend.root,
    badge: (entry) => page.guide.badge(entry),
    menu: (entry) => page.guide.menu(entry),
    menuMany: (entries) => page.guide.menuMany(entries),
    // A recognised dataset, results or image folder: deleteData, which says what goes and its size.
    remove: (entry) => {
      const abs = workspace.abs(entry.path);
      // QSMxT's shared step store (and its sweeps, comparisons): never deleted by hand.
      if (inVariantsOwn(abs)) return () => page.deleting.refuseVariantsOwn(abs);
      return page.recogniser.found.has(abs) || page.storage.linked.list().some((f) => abs === `/data/${f.name}`) ? () => void page.deleting.deleteData(abs) : undefined;
    },
  });

  let refreshTimer: ReturnType<typeof setTimeout> | undefined;
  function refreshSoon(delay = 400): void {
    clearTimeout(refreshTimer);
    refreshTimer = setTimeout(() => void explorer.refresh(), delay);
  }
  vfs.onChange((path) => { if (path.startsWith("/data")) refreshSoon(); });
  vfs.onChange((path) => { if (path.startsWith(LIBRARY)) page.datasetsSoon(); });

  async function addFiles(files: Iterable<[string, File]>): Promise<void> {
    if (page.uploadsOff) return toast(backend.refusal("upload"), "info");
    const dir = explorer.currentDir();
    let count = 0;
    let bytes = 0;
    const list = [...files];
    // A card and the folder from the start: a folder upload's top folder, else where files go.
    const tops = new Set(list.map(([relative]) => relative.split("/")[0]).filter((_, i) => list[i][0].includes("/")));
    const where = tops.size === 1 ? (dir ? `${dir}/${[...tops][0]}` : [...tops][0]) : dir;
    const targetAbs = workspace.abs(where ?? "");
    vfs.mkdirp(targetAbs);
    const activity = page.recogniser.activity(`Uploading… 0/${list.length} files`, "Uploading…", { path: targetAbs, kind: "Upload" });
    activity.progress(0, list.length, 0);
    void explorer.refresh();
    let failed = false;
    try {
      for (const [relative, file] of list) {
        const target = dir ? `${dir}/${relative}` : relative;
        const path = relative.includes("/") ? target : await workspace.unique(dir, relative);
        // Natively: straight from the file to the server's disk (streamed, not held here).
        if (backend.putFile) await backend.putFile(workspace.abs(path), file);
        else vfs.writeFile(workspace.abs(path), new Uint8Array(await file.arrayBuffer()));
        count++;
        bytes += file.size;
        activity.progress(count, list.length, bytes);
      }
    } catch (error) {
      failed = true;
      activity.fail(`Upload stopped after ${count} of ${list.length} files: ${errorText(error)}`, () => void addFiles(list.slice(count)));
    } finally {
      if (!failed) activity.done();
    }
    if (!backend.filesOnServer) page.status.setStatus("Ready", "ready");
    if (count) toast(`Added ${count} file${count === 1 ? "" : "s"} (${formatSize(bytes)}) to ${backend.root}${dir ? `/${dir}` : ""}`, "info");
    if (dir) explorer.expand(dir);
    await explorer.refresh();
  }

  /** Every file in a dropped folder, with its path inside the drop. */
  async function droppedFiles(items: DataTransferItemList): Promise<[string, File][]> {
    const out: [string, File][] = [];
    const walk = async (entry: FileSystemEntry, prefix: string): Promise<void> => {
      if (entry.isFile) {
        const file = await new Promise<File>((resolve, reject) => (entry as FileSystemFileEntry).file(resolve, reject));
        out.push([`${prefix}${entry.name}`, file]);
      } else if (entry.isDirectory) {
        const reader = (entry as FileSystemDirectoryEntry).createReader();
        for (;;) {
          const batch = await new Promise<FileSystemEntry[]>((resolve, reject) => reader.readEntries(resolve, reject));
          if (!batch.length) break;
          for (const child of batch) await walk(child, `${prefix}${entry.name}/`);
        }
      }
    };
    const entries = [...items].map((item) => item.webkitGetAsEntry()).filter((e): e is FileSystemEntry => !!e);
    for (const entry of entries) await walk(entry, "");
    return out;
  }

  const uploadInput = $<HTMLInputElement>("#upload-input");
  uploadInput.addEventListener("change", () => {
    if (uploadInput.files) void addFiles([...uploadInput.files].map((f) => [f.name, f]));
    uploadInput.value = "";
  });
  const folderInput = $<HTMLInputElement>("#upload-folder-input");
  folderInput.addEventListener("change", () => {
    if (folderInput.files) void addFiles([...folderInput.files].map((f) => [f.webkitRelativePath || f.name, f]));
    folderInput.value = "";
  });
  $("#upload").addEventListener("click", () => uploadInput.click());
  $("#upload-folder").addEventListener("click", () => folderInput.click());
  $("#refresh").addEventListener("click", () => void explorer.refresh());
  $("#new-folder").addEventListener("click", () => void explorer.create("folder"));
  $("#new-file").addEventListener("click", () => void explorer.create("file"));

  const explorerPanel = $("#explorer");
  // Files dragged in from the computer upload; drags within the tree move (explorer.ts).
  explorerPanel.addEventListener("dragover", (event) => {
    if (!event.dataTransfer?.types.includes("Files")) return;
    event.preventDefault();
    explorerPanel.classList.add("over");
  });
  explorerPanel.addEventListener("dragleave", () => explorerPanel.classList.remove("over"));
  explorerPanel.addEventListener("drop", (event) => {
    if (!event.dataTransfer?.types.includes("Files")) return;
    event.preventDefault();
    explorerPanel.classList.remove("over");
    const items = event.dataTransfer?.items;
    if (items?.length) void droppedFiles(items).then(addFiles, (error) => toast(`Drop failed: ${errorText(error)}`));
  });

  // Example data: one subject, 5-echo 3D GRE (the dataset qsmbly uses), as a BIDS dataset.
  async function fetchExample(): Promise<void> {
    // Natively: QSMxT fetches it there.
    if (backend.filesOnServer) {
      const code = await page.commands.command(`qsmxt example ${EXAMPLE_DIR}`);
      if (code !== 0) throw new Error("qsmxt example did not finish");
      return;
    }
    const files: string[] = [];
    for (let echo = 1; echo <= 5; echo++) {
      for (const part of ["mag", "phase"]) for (const ext of ["nii.gz", "json"]) files.push(`sub-1_echo-${echo}_part-${part}_MEGRE.${ext}`);
    }
    let done = 0;
    let bytes = 0;
    // Until it is complete the dataset carries a marker: a reload part-way resumes the download
    // (the files already here are kept) rather than leaving a dataset that only looks complete.
    const marker = `${EXAMPLE_DIR}/${EXAMPLE_MARKER}`;
    // The dataset is only looked at once it is complete (recognise.ts); its card and its folder
    // show from the start, with the download's progress.
    const activity = page.recogniser.activity(`Downloading example data… 0/${files.length} files`, "Downloading…", { path: EXAMPLE_DIR, kind: "BIDS dataset" });
    activity.progress(0, files.length, 0);
    vfs.mkdirp(EXAMPLE_DIR);
    vfs.writeFile(marker, new TextEncoder().encode("The example dataset is still downloading.\n"));
    void explorer.refresh();
    try {
      for (const name of files) {
        const target = `${EXAMPLE_DIR}/sub-1/anat/${name}`;
        done++;
        const existing = vfs.lookup(target);
        if (existing?.kind === "file") {
          bytes += existing.size;
          activity.progress(done, files.length, bytes);
          continue;
        }
        const response = await fetch(`${EXAMPLE_BASE}/${name}`);
        if (!response.ok) throw new Error(`HTTP ${response.status} for ${name}`);
        const data = new Uint8Array(await response.arrayBuffer());
        vfs.writeFile(target, data);
        bytes += data.length;
        activity.update(`Downloading example data… ${done}/${files.length} files`);
        activity.progress(done, files.length, bytes);
      }
      vfs.writeFile(`${EXAMPLE_DIR}/dataset_description.json`, new TextEncoder().encode(JSON.stringify({
        Name: "QSMxT example (5-echo 3D GRE, Siemens Prisma Fit)", BIDSVersion: "1.10.0", DatasetType: "raw",
        SourceDatasets: [{ URL: "https://huggingface.co/datasets/qsmxt/qsm-example-data" }],
      }, null, 2)));
      vfs.remove(marker);
    } catch (error) {
      // The card says why, with a Retry (files already here are kept and skipped).
      activity.fail(`The download stopped: ${errorText(error)}`, () => $<HTMLButtonElement>("#example").click());
      throw error;
    }
    activity.done();
    page.status.hideProgress();
    page.status.setStatus("Ready", "ready");
    explorer.expand("qsm-example/sub-1/anat");
    await explorer.refresh();
  }

  $("#example").addEventListener("click", async (event) => {
    const trigger = event.currentTarget as HTMLButtonElement;
    trigger.disabled = true;
    try {
      await fetchExample();
      toast("Example dataset in /data/qsm-example. Run it from the TUI, or: qsmxt run /data/qsm-example /data/qsm-example-out", "info");
    } catch (error) {
      page.status.hideProgress();
      // The Welcome card shows it with a Retry; the toast is for when Welcome is not open.
      if (!dock.has("welcome")) toast(`Example data failed: ${errorText(error)}`);
    } finally {
      trigger.disabled = false;
    }
  });

  /** Every file under `dir`, as a zip download. */
  async function downloadZip(dir: string): Promise<void> {
    if (page.downloadsOff) return toast(backend.refusal("download"), "info");
    // Its folders not listed yet (a run's step records), listed first.
    await vfs.lazy?.(dir, true);
    const base = dir.split("/").pop() || "results";
    const items: ZipItem[] = [];
    let skipped = 0;
    for (const [path] of vfs.walk(dir)) {
      // The intermediate images (workflow/, hundreds of MB) stay out; their records and graphs go in.
      if (/\/workflow\/.*\.nii(\.gz)?$/i.test(path)) {
        skipped++;
        continue;
      }
      items.push({ path, name: `${base}/${path.slice(dir.length + 1)}` });
    }
    const name = base === "qsmxt" ? `${dir.split("/").slice(-3, -2)[0] ?? "qsmxt"}-qsmxt-results` : base;
    void zipDownload(downloadHost, items, name, skipped ? `, without the ${skipped} intermediate images in workflow/` : "");
  }

  const downloadHost = { vfs, note: (text: string, kind: "info" | "error" = "info") => toast(text, kind) };

  /** One run's results (of several): the same download, of its outputs and records only. */
  async function downloadRun(state: RunState, run: string): Promise<void> {
    if (page.downloadsOff) return toast(backend.refusal("download"), "info");
    // Its published outputs (the intermediate images stay out, as in "Download all").
    const outputs = state.outputs.filter((o) => o.run === run && o.published).map((o) => o.path);
    const workflow = outputs.map((p) => p.match(/^(.*\/workflow\/[^/]+(?:\/ses-[^/]+)?)\//)?.[1]).find(Boolean);
    // Its step records, in folders not listed yet: listed first.
    if (workflow) await vfs.lazy?.(workflow, true);
    const records = workflow ? [...vfs.walk(workflow)].map(([p]) => p).filter((p) => !/\.nii(\.gz)?$/i.test(p)) : [];
    if (!outputs.length) return toast(`${run} has no outputs yet.`, "info");
    const dataset = state.bidsDir.split("/").pop() || "qsmxt";
    const folder = `${dataset}-${run}`;
    const items = [...new Set([...outputs, ...records])].map((path) => ({ path, name: `${folder}/${path.slice(state.outputDir.length + 1)}` }));
    void zipDownload(downloadHost, items, folder);
  }

  /** A NIfTI file's header, gunzipped as far as needed. */
  function niftiHeader(bytes: Uint8Array): DataView | undefined {
    let raw = bytes;
    if (bytes[0] === 0x1f && bytes[1] === 0x8b) {
      const chunks: Uint8Array[] = [];
      let got = 0;
      const stream = new Gunzip((chunk) => { chunks.push(chunk); got += chunk.length; });
      for (let at = 0; at < bytes.length && got < 540; at += 16384) stream.push(bytes.subarray(at, at + 16384));
      raw = new Uint8Array(got);
      let o = 0;
      for (const c of chunks) { raw.set(c, o); o += c.length; }
    }
    return raw.length >= 348 ? new DataView(raw.buffer, raw.byteOffset, raw.length) : undefined;
  }

  const DATATYPES: Record<number, string> = { 2: "uint8", 4: "int16", 8: "int32", 16: "float32", 64: "float64", 256: "int8", 512: "uint16", 768: "uint32" };

  function showMetadata(path: string): void {
    const stored = vfs.lookup(path);
    if (stored?.kind === "file" && !isLoaded(stored)) {
      void vfs.ensure(stored).then(() => showMetadata(path), (error) => toast(`Could not read ${path}: ${errorText(error)}`));
      return;
    }
    const lines: string[] = [path, ""];
    try {
      const h = niftiHeader(vfs.readFile(path));
      if (h) {
        const le = h.getInt32(0, true) === 348;
        const i16 = (o: number) => h.getInt16(o, le);
        const f32 = (o: number) => h.getFloat32(o, le);
        const ndim = i16(40);
        const dims = Array.from({ length: ndim }, (_, i) => i16(42 + 2 * i));
        const pix = Array.from({ length: Math.min(ndim, 3) }, (_, i) => +f32(80 + 4 * i).toFixed(4));
        const descrip = decoder.decode(new Uint8Array(h.buffer, h.byteOffset + 148, 80)).replace(/\0.*$/s, "");
        lines.push("NIfTI header",
          `  dimensions   ${dims.join(" × ")}`,
          `  voxel size   ${pix.join(" × ")} mm`,
          `  data type    ${DATATYPES[i16(70)] ?? i16(70)}`,
          `  scaling      ${f32(112)} × value + ${f32(116)}`,
          `  qform/sform  ${i16(252)} / ${i16(254)}`,
          ...(descrip ? [`  description  ${descrip}`] : []), "");
      }
    } catch (error) {
      lines.push(`Could not read the header: ${errorText(error)}`, "");
    }
    const sidecar = path.replace(/\.nii(\.gz)?$/i, ".json");
    if (vfs.exists(sidecar)) {
      try {
        lines.push(`Sidecar ${sidecar}`, JSON.stringify(JSON.parse(decoder.decode(vfs.readFile(sidecar))), null, 2));
      } catch {
        lines.push(`Sidecar ${sidecar} (not valid JSON)`);
      }
    } else lines.push("No JSON sidecar beside it.");
    const pre = document.createElement("pre");
    pre.className = "view-text";
    pre.textContent = lines.join("\n");
    // A dataset's file: in its Dataset tab's File view.
    if (page.views.showInDataset(path, { label: `${path.split("/").pop()} · metadata`, tooltip: `Metadata of ${path}`, element: pre })) return;
    openView(`meta:${path}`, `${path.split("/").pop()} · metadata`, { element: pre }, `Metadata of ${path}`);
  }

  /** Picks one of `options` in a small dialog. */
  function choose(message: string, options: string[]): Promise<string | undefined> {
    return new Promise((resolve) => {
      const dialog = document.createElement("dialog");
      dialog.className = "ask choose";
      const text = document.createElement("p");
      text.textContent = message;
      const list = document.createElement("div");
      list.className = "choose-list";
      const finish = (answer?: string) => {
        dialog.close();
        dialog.remove();
        resolve(answer);
      };
      for (const option of options) list.append(button(option.replace(/^\/data\//, ""), option, () => finish(option)));
      const cancel = button("Cancel", "", () => finish());
      dialog.append(text, list, cancel);
      dialog.addEventListener("cancel", (event) => { event.preventDefault(); finish(); });
      document.body.append(dialog);
      dialog.showModal();
    });
  }


  async function overlay(path: string): Promise<void> {
    const here = path.split("/").slice(0, -1).join("/");
    const others = [...vfs.walk("/data")].map(([p]) => p).filter((p) => p !== path && /\.nii(\.gz)?$/i.test(p))
      .sort((a, b) => Number(b.startsWith(here)) - Number(a.startsWith(here)) || a.localeCompare(b)).slice(0, 40);
    if (!others.length) return toast("There is no other NIfTI file to overlay it on.", "info");
    const base = await choose(`Overlay ${path.split("/").pop()} on:`, others);
    if (!base) return;
    // Both in one dataset: its Data view, the one over the other.
    if (page.views.overlayInDataset(path, base)) return;
    const view = layeredView([
      { name: base.split("/").pop()!, bytes: await vfs.load(base), ...layerStyle(overlayKind(base), false) },
      { name: path.split("/").pop()!, bytes: await vfs.load(path), ...layerStyle(overlayKind(path) ?? "overlay", true) },
    ]);
    // One of a dataset's files: in its File view.
    if (page.views.showInDataset(path, { label: `${path.split("/").pop()} on ${base.split("/").pop()}`, tooltip: `${path} over ${base}`, element: view.element, shown: () => view.shown?.(), dispose: () => view.dispose?.() })) return;
    openView(`overlay:${path}:${base}`, `${path.split("/").pop()} on ${base.split("/").pop()}`, view, `${path} over ${base}`);
  }
  return {
    workspace, explorer, openFile, filePanel, readFirst, filesMoved, openView, refreshSoon, addFiles, fetchExample, uploadInput, folderInput,
    downloadZip, downloadRun, showMetadata, overlay,
  };
}
