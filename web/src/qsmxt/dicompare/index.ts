/**
 * dicompare reports for DICOM → BIDS conversions (page only): the option offered when a
 * conversion starts, making the report (dicompare-web's embed, Pyodide in this browser, loaded only
 * then), saving it into the new dataset (`derivatives/dicompare/`), and its card on the Dataset
 * tab's Overview. Natively the DICOM headers are read from the server (ranged reads); in the
 * browser from the Vfs. See ~/work/handovers/2026-12-04-qsmxt-web-dicompare-design.md.
 */
import { el } from "../../app/dom.ts";
import { toast } from "../../app/ui.ts";
import type { Page } from "../wiring/page.ts";
import { readHeaders } from "./dicomfiles.ts";
import { runCheck, reportHtml } from "./engine.ts";
import { htmlPath, qsmAcquisitions, readHtml, readReport, reportDir, savedReport, writeReport, type SavedReport } from "./report.ts";
import { convertDialog } from "./ui.ts";
import "./dicompare.css";

export type Dicompare = ReturnType<typeof createDicompare>;

const shown = (p: string) => p.replace(/^\/data\/?/, "") || "/data";

export function createDicompare(page: Page) {
  const { vfs, backend } = page;
  /** Conversions started from this page: the dataset, and the DICOM folders it came from. */
  const sources = new Map<string, string[]>();
  /** Reports asked for, waiting for their dataset to appear (a TUI conversion). */
  const waiting = new Map<string, string[]>();
  /** Reports being made: the dataset, and what it is doing. */
  const making = new Map<string, string>();
  /** The last failure, by dataset. */
  const failed = new Map<string, string>();
  /** Overview cards on screen, redrawn when a report's state changes. */
  const cards = new Set<{ bids: string; draw: () => void }>();
  const canWrite = () => !page.uploadsOff;

  function redraw(bids: string): void {
    for (const c of [...cards]) if (c.bids === bids) c.draw();
  }

  /** The DICOM folders a dataset came from, if they are still here. */
  function sourcesOf(bids: string, report?: SavedReport): string[] | undefined {
    const there = (dirs: string[] | undefined) => dirs?.length && dirs.every((d) => vfs.lookup(d)?.kind === "dir") ? dirs : undefined;
    const named = /^(.*)-bids(-\d+)?$/.exec(bids)?.[1];
    return there(report?.source.dicom) ?? there(sources.get(bids))
      ?? (named && page.recogniser.found.get(named)?.kind === "dicom" ? [named] : undefined);
  }

  /** Makes the report of `bids` from the DICOMs in `dirs`, and saves it in the dataset. */
  async function make(bids: string, dirs: string[]): Promise<void> {
    if (making.has(bids)) return;
    failed.delete(bids);
    const step = (text: string) => {
      making.set(bids, text);
      redraw(bids);
    };
    step("Reading the DICOM headers…");
    try {
      const files = await readHeaders(vfs, dirs, backend.filesOnServer, (done, total) => step(`Reading the DICOM headers… ${done}/${total}`));
      if (!files.length) throw new Error(`No DICOM files in ${dirs.map(shown).join(", ")}.`);
      const reports = dirs.map((d) => { const f = page.recogniser.found.get(d); return f?.kind === "dicom" ? f.report : undefined; });
      const choose = qsmAcquisitions(reports);
      const out = await runCheck(files, choose.keep, (p) => step(`${p.currentOperation} (${p.percentage}%)`));
      const report = savedReport(out, dirs, files.length, choose.how(), choose.skipped(out.acquisitions), page.nativeLink?.hello.version);
      const html = await reportHtml({ acquisitions: out.complianceResults.map((c) => out.acquisitions.find((a) => a.protocolName === c.acquisitionName) ?? {}), complianceResults: out.complianceResults, schema: out.schema });
      writeReport(vfs, bids, report, html);
      making.delete(bids);
      const s = report.summary;
      toast(`dicompare report saved in ${shown(reportDir(bids))}: ${s.pass} passed, ${s.fail} failed, ${s.warning} warning${s.warning === 1 ? "" : "s"}.`, "info",
        { label: "Open dataset", run: () => page.views.viewDataset(bids) });
    } catch (error) {
      making.delete(bids);
      const text = error instanceof Error ? error.message : String(error);
      failed.set(bids, text);
      toast(`The dicompare report for ${shown(bids)} was not made: ${text}`);
    }
    // The card reads the new files (natively, once their writes are on the server).
    setTimeout(() => redraw(bids), 50);
  }

  // A TUI conversion with a report asked for: made once its dataset is recognised.
  page.recogniser.onUpdate(() => {
    for (const [bids, dirs] of waiting) {
      const f = page.recogniser.found.get(bids);
      if (f?.kind !== "bids" || (f.status !== "done" && f.status !== "failed")) continue;
      waiting.delete(bids);
      void make(bids, dirs);
    }
  });

  /**
   * "Create BIDS dataset…" from DICOM (the TUI's conversion): the option asked first, then the TUI
   * as before. Without writes (the server's policy) there is no option to offer.
   */
  async function createBids(inputs: string[], target: string, go: () => void): Promise<void> {
    if (!canWrite()) return go();
    const answer = await convertDialog(inputs.map(shown), shown(target), true);
    if (!answer) return;
    sources.set(target, inputs);
    if (answer.report) waiting.set(target, inputs);
    go();
  }

  /** "Convert to BIDS (as QSMxT classifies it)": the option, the conversion, then the report. */
  async function convert(dir: string, target: string, run: () => Promise<number | undefined>): Promise<void> {
    const answer = canWrite() ? await convertDialog([shown(dir)], shown(target), false) : { report: false };
    if (!answer) return;
    sources.set(target, [dir]);
    const code = await run();
    if (answer.report && code === 0) void make(target, [dir]);
  }

  /** The Overview's card: the saved report, the offer to make one, or nothing. */
  function section(bids: string, writable = canWrite()): HTMLElement {
    const card = el("section", "overview-card dicompare-card");
    card.hidden = true;
    let frame: HTMLIFrameElement | undefined;
    const entry = { bids, draw: () => void draw() };
    cards.add(entry);
    const button = (label: string, title: string, run: () => void, primary = false) => {
      const b = el("button", primary ? "run-head-button primary" : "run-head-button", label);
      b.type = "button";
      b.title = title;
      b.addEventListener("click", run);
      return b;
    };
    async function draw(): Promise<void> {
      if (!card.isConnected && card.dataset.drawn) return void cards.delete(entry);
      card.dataset.drawn = "1";
      const head = el("h3", "overview-h", "Acquisition check · dicompare");
      const doing = making.get(bids);
      if (doing) {
        card.hidden = false;
        card.replaceChildren(head, el("p", "dicompare-busy", doing), el("p", "muted", "Checking against the QSM Consensus Guidelines in this browser (dicompare, Python via Pyodide)."));
        return;
      }
      const report = await readReport(vfs, bids);
      const dirs = sourcesOf(bids, report);
      const parts: HTMLElement[] = [head];
      const error = failed.get(bids);
      if (error) parts.push(el("p", "bad", `Not made: ${error}`));
      if (report) {
        const s = report.summary;
        const when = new Date(report.made);
        const top = el("p", "dicompare-summary");
        top.append(el("span", "dicompare-pass", `${s.pass} passed`), " · ", el("span", s.fail ? "dicompare-fail" : "", `${s.fail} failed`), " · ",
          el("span", s.warning ? "dicompare-warn" : "", `${s.warning} warning${s.warning === 1 ? "" : "s"}`));
        parts.push(top, el("p", "muted", `${report.schema.name ?? "QSM Consensus Guidelines"}${report.schema.version ? ` v${report.schema.version}` : ""} · dicompare ${report.made_by.dicompare ?? ""} · ${when.toLocaleString()} · ${report.source.files} DICOM files from ${report.source.dicom.map(shown).join(", ")}`));
        const list = el("ul", "dicompare-list");
        for (const a of s.acquisitions) {
          const li = el("li", "");
          li.append(el("strong", "", a.name), ` ${a.pass} passed · ${a.fail} failed · ${a.warning} warning${a.warning === 1 ? "" : "s"}`);
          if (a.error) li.append(el("div", "bad", a.error));
          for (const f of a.failed) li.append(el("div", "dicompare-fail", `✗ ${f}`));
          for (const w of a.warnings) li.append(el("div", "dicompare-warn", `! ${w}`));
          list.append(li);
        }
        for (const n of report.not_checked) list.append(el("li", "muted", `${n.name}: not checked (${n.reason})`));
        parts.push(list);
        const actions = el("div", "overview-actions");
        const view = button(frame ? "Hide full report" : "View full report", "dicompare's report, as saved in the dataset", () => void toggle(view));
        actions.append(view, button("Open in a new tab", `${shown(htmlPath(bids))}`, () => void openTab()));
        if (dirs && writable) actions.append(button("Make again", `Check ${dirs.map(shown).join(", ")} again`, () => void make(bids, dirs)));
        parts.push(actions);
        if (frame) parts.push(frame);
      } else if (dirs && writable) {
        parts.push(el("p", "muted", `No dicompare report yet. The DICOMs this dataset came from (${dirs.map(shown).join(", ")}) can be checked against the QSM Consensus Guidelines; the report is saved in ${shown(reportDir(bids))}.`));
        const actions = el("div", "overview-actions");
        actions.append(button("Make a dicompare report", "Reads the DICOM headers and checks them in this browser (downloads Python the first time)", () => void make(bids, dirs), true));
        parts.push(actions);
      } else if (!error) {
        card.hidden = true;
        card.replaceChildren();
        return;
      }
      card.hidden = false;
      card.replaceChildren(...parts);
    }
    async function toggle(b: HTMLButtonElement): Promise<void> {
      if (frame) {
        frame.remove();
        frame = undefined;
        b.textContent = "View full report";
        return;
      }
      const html = await readHtml(vfs, bids);
      if (!html) return toast("The report's HTML could not be read.");
      frame = el("iframe", "dicompare-frame");
      frame.setAttribute("sandbox", "");
      frame.title = "dicompare report";
      frame.srcdoc = html;
      card.append(frame);
      b.textContent = "Hide full report";
    }
    async function openTab(): Promise<void> {
      const html = await readHtml(vfs, bids);
      if (!html) return toast("The report's HTML could not be read.");
      const url = URL.createObjectURL(new Blob([html], { type: "text/html" }));
      window.open(url, "_blank", "noopener");
      setTimeout(() => URL.revokeObjectURL(url), 60000);
    }
    void draw();
    // A report written while the card shows (by another page, or natively once it lands).
    const off = vfs.onChange((path) => {
      if (!card.isConnected && card.dataset.drawn) return off();
      if (path.startsWith(reportDir(bids)) && !making.has(bids)) void draw();
    });
    return card;
  }

  return { createBids, convert, section, make };
}
