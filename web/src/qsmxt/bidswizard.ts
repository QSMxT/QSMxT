/**
 * The BIDS builder: loose magnitude and phase NIfTI images, with or without sidecars, turned
 * into a BIDS dataset step by step. Every decision is QSMxT's: the page shows the mapping
 * `qsmxt nifti-convert --dry-run --json` proposes, lets the user change it and fill in what is
 * missing (asking QSMxT again after each change), and then runs `qsmxt nifti-convert --mapping`
 * and `qsmxt validate` in the terminal, where they can be seen and copied.
 */
import type { Conversions, NiftiMapping } from "./wiring/convert.ts";
import type { View } from "../app/viewers.ts";
import { formatSize } from "../app/files.ts";
import { quote } from "./guide.ts";
import { bidsSummary, type Issue, type MappedFile, type NiftiReport, type Source, type ValidateReport } from "./recognise.ts";
import type { Vfs } from "./vfs.ts";
import { layeredView, type LayeredView } from "./volumes.ts";

export interface WizardHost {
  vfs: Vfs;
  /** What QSMxT says of the images, the mapping and the dataset (protocol v1). */
  ask: Conversions;
  /** Runs `line` in the terminal; its exit code, or undefined when it did not run. */
  command(line: string): Promise<number | undefined>;
  runQsm(dir: string): void;
  tui(dir: string): void;
  reveal(dir: string): void;
}

const STEPS = ["Files", "Mapping", "Details", "Convert", "Next"];
const ROLES: [MappedFile["role"], string][] = [["magnitude", "Magnitude"], ["phase", "Phase"], ["other", "Leave out"]];
const FROM: Record<string, string> = {
  sidecar: "from its JSON sidecar", "bids-name": "from its BIDS name", name: "from its file name", folder: "from its folder",
  header: "from its header", values: "from its values", order: "from the order of the files", partner: "from the matching magnitude/phase image",
  default: "default", user: "set by you",
};

function el<K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]> & { className?: string } = {}, ...children: (Node | string)[]): HTMLElementTagNameMap[K] {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...children);
  return e;
}

function btn(label: string, onClick: () => void, className = "", title = ""): HTMLButtonElement {
  const b = el("button", { type: "button", textContent: label, className, title });
  b.addEventListener("click", onClick);
  return b;
}

const rel = (path: string) => path.replace(/^\/data\/?/, "") || "/data";
const ms = (t: number) => `${+t.toFixed(3)}`;

function sourceTag(source: Source | undefined): HTMLElement | string {
  if (!source) return "";
  const weak = source.confidence === "low";
  return el("span", { className: `bw-source${weak ? " weak" : ""}`, textContent: weak ? `${source.from} ⚠` : source.from, title: `${FROM[source.from] ?? source.from}${weak ? ": a guess, check it" : ""}` });
}

export class BidsWizard implements View {
  readonly element = el("div", { className: "bids-wizard" });
  private step = 0;
  private files: string[];
  private target: string;
  private report: NiftiReport | undefined;
  /** Each file's sources from the first proposal, with the user's edits marked. */
  private sources: Record<string, Source>[] = [];
  private validation: ValidateReport | undefined;
  private busy = "";
  private error = "";
  private recheckTimer: ReturnType<typeof setTimeout> | undefined;
  /** The magnitude/phase previews, kept across renders (each holds a WebGL context), by file. */
  private previews = new Map<string, LayeredView>();
  /** Bumped by restart: an answer for an earlier set of files is dropped. */
  private generation = 0;
  private previewEcho: number | undefined;
  /** Echo times typed or found, by acquisition (subject, session, run) and then by echo. */
  private details = { tes: new Map<string, Map<number, string>>(), field: "", b0: "" as "" | "custom", b0xyz: "0, 0, 1" };

  constructor(private readonly host: WizardHost, files: string[], target: string) {
    this.files = files;
    this.target = target;
    this.render();
  }

  /** Starts again on other files (a new "Build BIDS from these…"). */
  restart(files: string[], target: string): void {
    this.generation++;
    this.clearPreviews();
    Object.assign(this, { files, target, step: 0, report: undefined, validation: undefined, error: "", busy: "", sources: [] });
    this.details = { tes: new Map(), field: "", b0: "", b0xyz: "0, 0, 1" };
    this.render();
  }

  shown(): void {
    for (const p of this.previews.values()) p.shown?.();
  }

  dispose(): void {
    this.generation++;
    this.clearPreviews();
  }

  private clearPreviews(keep: string[] = []): void {
    for (const [path, view] of this.previews) {
      if (keep.includes(path)) continue;
      view.dispose?.();
      this.previews.delete(path);
    }
  }

  private get mappingPath(): string {
    return `${this.target}.mapping.json`;
  }

  private go(step: number): void {
    this.step = step;
    this.error = "";
    this.render();
  }

  private render(): void {
    const head = el("ol", { className: "bw-steps" }, ...STEPS.map((s, i) => el("li", { className: i === this.step ? "current" : i < this.step ? "done" : "", textContent: `${i + 1} ${s}` })));
    const body = [this.renderFiles, this.renderMapping, this.renderDetails, this.renderConvert, this.renderNext][this.step].call(this);
    const status = this.busy ? el("p", { className: "bw-busy", textContent: this.busy }) : this.error ? el("p", { className: "bw-error", textContent: this.error }) : "";
    this.element.replaceChildren(head, status, body);
    if (this.step === 1) this.mountPreview();
  }

  // Step 1: the files.

  private renderFiles(): HTMLElement {
    const list = el("ul", { className: "bw-files" });
    for (const path of this.files) {
      const node = this.host.vfs.lookup(path);
      const sidecar = this.host.vfs.exists(path.replace(/\.nii(\.gz)?$/i, ".json"));
      list.append(el("li", {},
        el("code", { textContent: rel(path) }),
        el("span", { className: "muted", textContent: `${node?.kind === "file" ? formatSize(node.size) : ""}${sidecar ? " · sidecar" : " · no sidecar"}` }),
        btn("×", () => { this.files = this.files.filter((f) => f !== path); this.render(); }, "bw-remove", "Leave this file out")));
    }
    const target = el("input", { type: "text", value: this.target, spellcheck: false });
    target.addEventListener("change", () => { this.target = target.value.trim().replace(/\/+$/, ""); });
    return el("div", { className: "bw-body" },
      el("p", { textContent: `QSMxT will sort these ${this.files.length} NIfTI images into a BIDS dataset. It reads their JSON sidecars where there are any, then their names, folders, headers and values. You can check and change everything it guesses.` }),
      list,
      el("div", { className: "bw-row" }, btn("Add images…", () => void this.addImages())),
      el("label", { className: "bw-field" }, el("span", { textContent: "Write the dataset to" }), target),
      el("div", { className: "bw-actions" }, btn("Propose a mapping", () => void this.propose(), "primary")));
  }

  private async addImages(): Promise<void> {
    const others = [...this.host.vfs.walk("/data")].map(([p]) => p)
      .filter((p) => /\.nii(\.gz)?$/i.test(p) && !this.files.includes(p) && !p.includes("/derivatives/")).sort();
    if (!others.length) return void (this.error = "There are no other NIfTI images in /data.", this.render());
    const picked = await pickMany("Add these images:", others);
    this.files = [...this.files, ...picked].sort();
    this.render();
  }

  private async propose(): Promise<void> {
    if (!this.files.length) return void (this.error = "Choose at least one image.", this.render());
    if (!this.target.startsWith("/data/")) return void (this.error = "Write the dataset somewhere in /data.", this.render());
    this.busy = "QSMxT is looking at the images…";
    this.render();
    const generation = this.generation;
    let report: NiftiReport;
    try {
      report = await this.host.ask.nifti(this.files, this.target);
    } catch (error) {
      if (generation !== this.generation) return;
      this.busy = "";
      this.error = (error as Error).message;
      return this.render();
    }
    if (generation !== this.generation) return;
    this.busy = "";
    this.report = report;
    this.sources = this.report.files.map((f) => ({ ...f.sources }));
    const r = this.report;
    this.details.tes = new Map();
    for (const f of r.files) {
      if (f.role === "other" || f.echo === null || f.echo_time_ms === null) continue;
      const tes = this.tesOf(f);
      if (!tes.has(f.echo)) tes.set(f.echo, ms(f.echo_time_ms));
    }
    this.details.field = r.field_strength_t?.toString() ?? "";
    this.details.b0 = r.b0_dir ? "custom" : "";
    if (r.b0_dir) this.details.b0xyz = r.b0_dir.join(", ");
    this.go(1);
  }

  // Step 2: the mapping.

  private included(): MappedFile[] {
    return this.report?.files.filter((f) => f.role !== "other") ?? [];
  }

  private renderMapping(): HTMLElement {
    const r = this.report!;
    const maxEcho = Math.max(r.files.length, ...r.files.map((f) => f.echo ?? 0));
    const rows = r.files.map((f, i) => {
      const s = this.sources[i] ?? {};
      const edit = (key: keyof MappedFile, value: unknown) => {
        (f as unknown as Record<string, unknown>)[key] = value;
        s[key === "role" ? "role" : key] = { from: "user", confidence: "high" };
        this.recheck();
      };
      const role = el("select", {}, ...ROLES.map(([value, label]) => el("option", { value, textContent: label, selected: f.role === value })));
      role.addEventListener("change", () => edit("role", role.value));
      const text = (key: "sub" | "ses" | "run", placeholder: string) => {
        const input = el("input", { type: "text", value: f[key] ?? "", placeholder, className: "bw-short", spellcheck: false });
        input.addEventListener("change", () => edit(key, input.value.trim() || (key === "sub" ? "01" : null)));
        return input;
      };
      const echo = el("select", {}, el("option", { value: "", textContent: "?" }), ...Array.from({ length: maxEcho }, (_, k) => el("option", { value: String(k + 1), textContent: String(k + 1), selected: f.echo === k + 1 })));
      echo.addEventListener("change", () => edit("echo", echo.value ? Number(echo.value) : null));
      const name = f.path.split("/").pop()! + (f.volume !== undefined ? ` [${f.volume + 1}]` : "");
      const look = btn("👁", () => { this.previewEcho = f.echo ?? undefined; this.showPreview(f); }, "bw-look", "Look at this echo's magnitude and phase");
      return el("tr", { className: f.role === "other" ? "left-out" : "" },
        el("td", { title: f.path }, el("code", { textContent: name }), f.sidecar ? "" : el("span", { className: "muted", textContent: " no sidecar" })),
        el("td", {}, role, sourceTag(s.role)),
        el("td", {}, text("sub", "01")), el("td", {}, text("ses", "–")), el("td", {}, text("run", "–")),
        el("td", {}, echo, sourceTag(s.echo)),
        el("td", {}, f.echo_time_ms !== null ? `${ms(f.echo_time_ms)} ms ` : el("span", { className: "muted", textContent: "missing" }), f.echo_time_ms !== null ? sourceTag(s.echo_time_ms) : ""),
        el("td", {}, el("code", { className: "bw-target", textContent: f.target ?? "–" })),
        el("td", {}, f.role === "other" ? "" : look));
    });
    const table = el("table", { className: "bw-table" },
      el("thead", {}, el("tr", {}, ...["Image", "Part", "Subject", "Session", "Run", "Echo", "Echo time", `Becomes (in ${rel(this.target)})`, ""].map((h) => el("th", { textContent: h })))),
      el("tbody", {}, ...rows));
    const notMissing = r.problems;
    // Several subjects whose images are all marked as one: each file's subject from its folder
    // (when the images are in several) or its name's prefix (before the first _ or -).
    const bySubject = this.subjectsFromNames();
    const bulk = bySubject ? el("div", { className: "bw-row" },
      btn(`Subjects from ${bySubject.from} (${bySubject.count})`, () => {
        r.files.forEach((f, i) => {
          const sub = bySubject.subjects[i];
          if (!sub || f.sub === sub) return;
          f.sub = sub;
          (this.sources[i] ??= {}).sub = { from: "user", confidence: "high" };
        });
        this.recheck();
      }, "", `Set each image's subject from its ${bySubject.from === "folders" ? "folder's name" : "file name's prefix"}`)) : "";
    return el("div", { className: "bw-body" },
      el("p", { textContent: "This is where QSMxT would put each image. Change anything that is wrong; QSMxT checks the mapping again after each change. Guesses marked ⚠ rest on little evidence." }),
      bulk,
      el("div", { className: "bw-table-box" }, table),
      issueList("To fix", notMissing, "bad"),
      issueList("Check", r.ambiguous, "warn"),
      r.missing.length ? el("p", { className: "muted", textContent: `Still missing: ${r.missing.map((m) => m.what.replace("_", " ")).join(", ")}. The next step asks for it.` }) : "",
      el("div", { className: "bw-previews" }),
      el("div", { className: "bw-actions" }, btn("Back", () => this.go(0)), btn("Next: details", () => this.go(2), "primary")));
  }

  /**
   * Each image's subject from its folder (when the images are in two or more) or its file name's
   * prefix (when there are two or more), as BIDS labels; undefined when that gives one subject, or
   * the mapping already has as many.
   */
  private subjectsFromNames(): { from: "folders" | "file names"; count: number; subjects: string[] } | undefined {
    const files = this.report?.files ?? [];
    const label = (s: string) => s.replace(/^sub-/i, "").replace(/[^A-Za-z0-9]/g, "");
    const folders = files.map((f) => label(f.path.split("/").slice(-2, -1)[0] ?? ""));
    const prefixes = files.map((f) => label(f.path.split("/").pop()!.split(/[_-]/)[0] ?? ""));
    const have = new Set(files.map((f) => f.sub)).size;
    for (const [from, subjects] of [["folders", folders], ["file names", prefixes]] as const) {
      const count = new Set(subjects.filter(Boolean)).size;
      if (count > 1 && count > have && subjects.every(Boolean)) return { from, count, subjects };
    }
    return undefined;
  }

  /** Writes the mapping as the user left it, and has QSMxT check it again (targets, problems). */
  private recheck(): void {
    clearTimeout(this.recheckTimer);
    this.recheckTimer = setTimeout(() => void this.recheckNow(), 300);
  }

  /** The mapping as the user left it. */
  private mapping(): NiftiMapping {
    const r = this.report!;
    const files = r.files.map((f) => ({
      path: f.path, ...(f.volume !== undefined ? { volume: f.volume } : {}), role: f.role, sub: f.sub, ses: f.ses, acq: f.acq, run: f.run,
      echo: f.echo, echo_time_ms: f.echo_time_ms, field_strength_t: f.field_strength_t, b0_dir: f.b0_dir,
    }));
    return { field_strength_t: r.field_strength_t, b0_dir: r.b0_dir, files };
  }

  private async recheckNow(): Promise<boolean> {
    const generation = this.generation;
    const mapping = this.mapping();
    let next: NiftiReport | undefined;
    let failed = "";
    try {
      // QSMxT saves it (with its own paths) and checks it again.
      await this.host.ask.saveMapping(this.target, mapping);
      next = await this.host.ask.nifti([], this.target, mapping);
    } catch (error) {
      failed = (error as Error).message;
    }
    if (generation !== this.generation) return false;
    if (next) {
      // The proposal's own judgements (which files are uncertain) stay as they were.
      next.ambiguous = this.report!.ambiguous;
      next.files.forEach((f, i) => { const old = this.report!.files[i]; f.sidecar = old?.sidecar; f.phase_units = old?.phase_units; f.value_range = old?.value_range; });
      this.report = next;
      this.error = "";
    } else this.error = failed;
    this.render();
    return !this.error;
  }

  private mountPreview(): void {
    const box = this.element.querySelector<HTMLElement>(".bw-previews");
    if (!box) return;
    const pick = this.included().find((f) => f.echo === this.previewEcho) ?? this.included()[0];
    if (pick) requestAnimationFrame(() => this.showPreview(pick));
  }

  /** The echo's magnitude beside its phase, to check that they are what the mapping says. */
  private showPreview(f: MappedFile): void {
    const box = this.element.querySelector<HTMLElement>(".bw-previews");
    if (!box) return;
    box.replaceChildren();
    const same = this.included().filter((g) => g.echo === f.echo && g.sub === f.sub && g.ses === f.ses && g.run === f.run);
    const pair = [same.find((g) => g.role === "magnitude"), same.find((g) => g.role === "phase")];
    // Only this pair's views are kept (re-used as the page re-renders); the rest let go of theirs.
    this.clearPreviews(pair.filter((g): g is MappedFile => !!g).map((g) => g.path));
    for (const [i, g] of pair.entries()) {
      const label = `${i ? "Phase" : "Magnitude"}${f.echo ? `, echo ${f.echo}` : ""}`;
      const cell = el("figure", { className: "bw-preview" }, el("figcaption", { textContent: g ? `${label}: ${g.path.split("/").pop()}` : `${label}: none` }));
      box.append(cell);
      if (!g) continue;
      let view = this.previews.get(g.path);
      if (!view) {
        view = layeredView([]);
        const v = view;
        const name = g.path.split("/").pop()!;
        void this.host.vfs.load(g.path).then((bytes) => v.set([{ name, bytes, colormap: "gray" }]), () => undefined);
        this.previews.set(g.path, view);
      }
      cell.append(view.element);
      view.shown?.();
    }
  }

  // Step 3: echo times, field strength and B0 direction.

  /** The acquisition a file is of: subject, session and run (each echo time belongs to one). */
  private static group(f: MappedFile): string {
    return `${f.sub}|${f.ses ?? ""}|${f.run ?? ""}`;
  }

  /** The echo times of `f`'s acquisition (made empty when it has none yet). */
  private tesOf(f: MappedFile): Map<number, string> {
    const key = BidsWizard.group(f);
    let tes = this.details.tes.get(key);
    if (!tes) this.details.tes.set(key, (tes = new Map()));
    return tes;
  }

  /** Each acquisition of the included files, with its echoes, in order. */
  private acquisitions(): { key: string; label: string; echoes: number[] }[] {
    const groups = new Map<string, Set<number>>();
    for (const f of this.included()) {
      if (f.echo === null) continue;
      const key = BidsWizard.group(f);
      if (!groups.has(key)) groups.set(key, new Set());
      groups.get(key)!.add(f.echo);
      this.tesOf(f);
    }
    return [...groups].sort(([a], [b]) => a.localeCompare(b)).map(([key, echoes]) => {
      const [sub, ses, run] = key.split("|");
      return { key, label: [`sub-${sub}`, ses && `ses-${ses}`, run && `run-${run}`].filter(Boolean).join(" · "), echoes: [...echoes].sort((a, b) => a - b) };
    });
  }

  /** Whether every acquisition has the same echo times (then one set of fields stands for all). */
  private sharedTes(): boolean {
    const sets = this.acquisitions().map((a) => JSON.stringify(a.echoes.map((e) => this.details.tes.get(a.key)?.get(e) ?? "")));
    return new Set(sets).size <= 1;
  }

  private renderDetails(): HTMLElement {
    const r = this.report!;
    const files = this.included();
    const noSidecar = files.filter((f) => !f.sidecar).length;
    const noTe = files.filter((f) => f.echo_time_ms === null).length;
    // One set of echo-time fields when every acquisition's are the same (typing sets them all),
    // else one per acquisition.
    const acquisitions = this.acquisitions();
    const shared = this.sharedTes();
    const teBox = el("div", { className: "bw-tes-groups" });
    const groups = shared && acquisitions.length ? [{ ...acquisitions[0], label: "", keys: acquisitions.map((a) => a.key) }] : acquisitions.map((a) => ({ ...a, keys: [a.key] }));
    for (const group of groups) {
      const box = el("div", { className: "bw-tes" });
      if (group.label) box.append(el("strong", { className: "bw-tes-label", textContent: group.label }));
      for (const echo of group.echoes) {
        const input = el("input", { type: "number", step: "any", min: "0", value: this.details.tes.get(group.key)?.get(echo) ?? "", placeholder: "ms", className: "bw-short" });
        input.dataset.echo = String(echo);
        input.addEventListener("input", () => {
          for (const key of group.keys) this.details.tes.get(key)?.set(echo, input.value);
          this.validateDetails();
        });
        box.append(el("label", {}, el("span", { textContent: `Echo ${echo}` }), input, el("span", { className: "muted", textContent: "ms" })));
      }
      teBox.append(box);
    }
    const field = el("input", { type: "number", step: "any", min: "0", value: this.details.field, placeholder: "T", className: "bw-short bw-field-strength" });
    field.addEventListener("input", () => { this.details.field = field.value; this.validateDetails(); });
    const presets = [1.5, 3, 7].map((b) => btn(`${b} T`, () => { field.value = String(b); this.details.field = String(b); this.validateDetails(); }));
    const orientation = el("input", { type: "radio", name: "bw-b0", checked: this.details.b0 === "" });
    const custom = el("input", { type: "radio", name: "bw-b0", checked: this.details.b0 === "custom" });
    const xyz = el("input", { type: "text", value: this.details.b0xyz, className: "bw-short", spellcheck: false });
    orientation.addEventListener("change", () => { this.details.b0 = ""; });
    custom.addEventListener("change", () => { this.details.b0 = "custom"; });
    xyz.addEventListener("input", () => { this.details.b0xyz = xyz.value; this.details.b0 = "custom"; custom.checked = true; });
    const phases = files.filter((f) => f.role === "phase" && f.phase_units);
    const units = phases[0]?.phase_units;
    const range = phases[0]?.value_range;
    const phaseNote = units === "scaled"
      ? `Phase is stored as scaled numbers (${range ? `${+range[0].toFixed(1)} to ${+range[1].toFixed(1)}` : "not radians"}), as scanners write it. That is fine: QSMxT scales phase to radians when it runs.`
      : units === "radians-positive" ? "Phase is in radians from 0 to 2π. QSMxT wraps it to −π…π when it runs."
        : units === "radians" ? "Phase is in radians (−π…π)." : "";
    const teQuestion = noTe
      ? `${noSidecar ? `No JSON sidecar was found for ${noSidecar} of these ${files.length} files. ` : ""}What were the echo times?`
      : "The echo times, from the sidecars. Check them:";
    return el("div", { className: "bw-body" },
      el("h3", { textContent: teQuestion }),
      el("p", { className: "muted", textContent: "In milliseconds, one per echo; they must rise from echo to echo. Your scanner's protocol or the DICOM header (Echo Time) has them." }),
      teBox,
      el("h3", { textContent: r.field_strength_t === null ? "No sidecar gives the field strength. What was it?" : "Field strength" }),
      el("div", { className: "bw-row" }, field, el("span", { className: "muted", textContent: "T" }), ...presets),
      el("h3", { textContent: "B0 direction" }),
      el("label", { className: "bw-radio" }, orientation, " From each image's orientation (usual: the scanner's z axis)"),
      el("label", { className: "bw-radio" }, custom, " This direction in the image's voxel axes: ", xyz),
      phaseNote ? el("p", { className: "bw-note", textContent: phaseNote }) : "",
      el("p", { className: "bw-error bw-details-error" }),
      el("div", { className: "bw-actions" }, btn("Back", () => this.go(1)), btn("Next: check and convert", () => void this.applyDetails(), "primary bw-apply")));
  }

  /** The page's own check of what was typed, before QSMxT's: numbers, rising echo times. */
  private detailsProblem(): string {
    for (const a of this.acquisitions()) {
      const where = this.acquisitions().length > 1 && !this.sharedTes() ? ` (${a.label})` : "";
      const typed = a.echoes.map((e) => this.details.tes.get(a.key)?.get(e) ?? "");
      const values = typed.map(Number);
      if (typed.some((v) => v.trim() === "")) return `Give an echo time for every echo${where}.`;
      if (values.some((v) => !(v > 0 && v < 1000))) return `Echo times are in milliseconds, between 0 and 1000${where}.`;
      if (values.some((v, i) => i && v <= values[i - 1])) return `Echo times must rise from echo to echo${where}.`;
      if (values.length && values[0] > 0 && values[values.length - 1] < 0.2) return `These look like seconds: give the echo times in milliseconds${where}.`;
    }
    const b = Number(this.details.field);
    if (!(b > 0 && b <= 30)) return "Give the field strength in tesla (for example 3).";
    if (this.details.b0 === "custom" && this.b0() === undefined) return "Give the B0 direction as three numbers, x, y, z.";
    return "";
  }

  private b0(): number[] | undefined {
    const v = this.details.b0xyz.split(/[,\s]+/).filter(Boolean).map(Number);
    return v.length === 3 && v.every(Number.isFinite) && v.some((x) => x !== 0) ? v : undefined;
  }

  private validateDetails(): void {
    const problem = this.detailsProblem();
    const box = this.element.querySelector(".bw-details-error");
    if (box) box.textContent = problem;
  }

  private async applyDetails(): Promise<void> {
    const problem = this.detailsProblem();
    if (problem) return this.validateDetails();
    const r = this.report!;
    r.files.forEach((f, i) => {
      if (f.role === "other" || f.echo === null) return;
      const te = Number(this.tesOf(f).get(f.echo));
      if (f.echo_time_ms !== te) this.sources[i].echo_time_ms = { from: "user", confidence: "high" };
      f.echo_time_ms = te;
      f.field_strength_t = null;
      f.b0_dir = null;
    });
    r.field_strength_t = Number(this.details.field);
    r.b0_dir = this.details.b0 === "custom" ? this.b0()! : null;
    this.step = 3;
    this.busy = "QSMxT is checking the mapping…";
    this.render();
    this.busy = "";
    const ok = await this.recheckNow();
    if (ok && !this.report!.ready) {
      this.error = "QSMxT found problems with the mapping: see below, or go back to change it.";
      this.render();
    }
  }

  // Step 4: the command, run in a job tab (jobs.ts).

  private command(): string {
    return ["qsmxt", "nifti-convert", quote(this.target), "--mapping", quote(this.mappingPath)].join(" ");
  }

  private renderConvert(): HTMLElement {
    const r = this.report!;
    const files = this.included();
    const subjects = new Set(files.map((f) => f.sub)).size;
    const echoes = new Set(files.map((f) => f.echo)).size;
    const issues = [...r.missing, ...r.problems];
    return el("div", { className: "bw-body" },
      el("p", { textContent: `${files.length} images (${subjects} subject${subjects === 1 ? "" : "s"}, ${echoes} echo${echoes === 1 ? "" : "es"}, ${r.field_strength_t ?? "?"} T) go into ${rel(this.target)}. The mapping is saved as ${rel(this.mappingPath)}; this command writes the dataset, in a terminal tab of its own:` }),
      el("pre", { className: "bw-command", textContent: this.command() }),
      issueList("To fix first", issues, "bad"),
      el("div", { className: "bw-actions" }, btn("Back", () => this.go(2)), btn("Convert", () => void this.convert(), "primary bw-convert", issues.length ? "Fix the problems first" : "")));
  }

  private async convert(): Promise<void> {
    if (!this.report?.ready) return;
    try {
      await this.host.ask.saveMapping(this.target, this.mapping());
    } catch (error) {
      this.error = (error as Error).message;
      return this.render();
    }
    this.busy = "Converting (see its tab)…";
    this.render();
    const code = await this.host.command(this.command());
    if (code !== 0) {
      this.busy = "";
      this.error = code === undefined ? "The command did not start: see its tab." : `qsmxt nifti-convert stopped (exit code ${code}): see its tab.`;
      return this.render();
    }
    this.busy = "Checking the dataset with qsmxt validate…";
    this.render();
    await this.host.command(`qsmxt validate ${quote(this.target)}`);
    this.busy = "";
    try {
      this.validation = await this.host.ask.inspect(this.target);
    } catch {
      this.validation = undefined;
      this.error = "qsmxt validate did not report: see its tab.";
    }
    this.host.reveal(this.target);
    this.go(4);
  }

  // Step 5: what next.

  private renderNext(): HTMLElement {
    const v = this.validation;
    if (!v) return el("div", { className: "bw-body" }, el("p", { textContent: "The dataset was written; see the terminal for qsmxt validate's report." }));
    if (!v.qsm_ready) {
      return el("div", { className: "bw-body" },
        el("p", { className: "bw-error", textContent: `${rel(this.target)} was written, but qsmxt validate says it is not ready for QSM:` }),
        el("ul", {}, ...v.problems.map((p) => el("li", { textContent: p }))),
        el("div", { className: "bw-actions" }, btn("Back to the mapping", () => this.go(1))));
    }
    return el("div", { className: "bw-body bw-ready" },
      el("p", { className: "bw-ok", textContent: `BIDS ready: ${rel(this.target)} (${bidsSummary(v)}), QSM-ready ✓. Run QSM?` }),
      el("div", { className: "bw-actions" },
        btn("Run QSM (fast · RTS)", () => this.host.runQsm(this.target), "primary"),
        btn("Choose settings in the TUI", () => this.host.tui(this.target)),
        btn("Build another", () => this.restart([], this.target))));
  }
}

function issueList(title: string, issues: Issue[], tone: string): HTMLElement | string {
  if (!issues.length) return "";
  return el("div", { className: `bw-issues ${tone}` }, el("strong", { textContent: `${title}:` }), el("ul", {}, ...issues.map((i) => el("li", { textContent: i.message }))));
}

/** Picks any of `options` in a small dialog. */
function pickMany(message: string, options: string[]): Promise<string[]> {
  return new Promise((resolve) => {
    const dialog = el("dialog", { className: "ask choose" });
    const boxes = options.map((o) => el("input", { type: "checkbox", value: o }));
    const list = el("div", { className: "choose-list" }, ...options.map((o, i) => el("label", { className: "bw-pick" }, boxes[i], ` ${rel(o)}`)));
    const finish = (answer: string[]) => { dialog.close(); dialog.remove(); resolve(answer); };
    dialog.append(el("p", { textContent: message }), list,
      el("div", { className: "ask-buttons" }, btn("Cancel", () => finish([])), btn("Add", () => finish(boxes.filter((b) => b.checked).map((b) => b.value)), "primary")));
    dialog.addEventListener("cancel", (event) => { event.preventDefault(); finish([]); });
    document.body.append(dialog);
    dialog.showModal();
  });
}
