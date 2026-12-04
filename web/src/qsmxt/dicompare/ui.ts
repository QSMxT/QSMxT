/**
 * The option offered when a DICOM → BIDS conversion starts: a small in-page dialog (the page's
 * `dialog.ask` style) with the dicompare report as a checkbox, off unless chosen last time.
 */
import { el } from "../../app/dom.ts";

const KEY = "qsmxt.dicompare.onConvert";

function remembered(): boolean {
  try {
    return localStorage.getItem(KEY) === "1";
  } catch {
    return false;
  }
}

function remember(on: boolean): void {
  try {
    if (on) localStorage.setItem(KEY, "1");
    else localStorage.removeItem(KEY);
  } catch {}
}

/**
 * Asks how to convert `inputs` into `target`. `tui`: the conversion goes on in the TUI (the
 * output can still be changed there). Undefined when cancelled.
 */
export function convertDialog(inputs: string[], target: string, tui: boolean): Promise<{ report: boolean } | undefined> {
  return new Promise((resolve) => {
    const dialog = el("dialog", "ask dicompare-ask");
    const title = el("p", "dicompare-ask-title", `Create a BIDS dataset from ${inputs.length === 1 ? inputs[0] : `${inputs.length} DICOM folders`}`);
    const where = el("p", "muted", tui ? `Into ${target} (the TUI opens on the conversion: check the series there, then convert).` : `Into ${target}, as QSMxT classifies the series.`);
    const label = el("label", "dicompare-ask-option");
    const box = el("input");
    box.type = "checkbox";
    box.checked = remembered();
    label.append(box, el("span", "", "Check against the QSM Consensus Guidelines (dicompare report)"));
    const help = el("p", "muted dicompare-ask-help", "dicompare reads the DICOM headers in this browser and saves a compliance report in the new dataset (derivatives/dicompare). The first report downloads Python (about 30 MB).");
    const buttons = el("div", "ask-buttons");
    const cancel = el("button", "", "Cancel");
    cancel.type = "button";
    const ok = el("button", "primary", tui ? "Continue in the TUI" : "Convert");
    ok.type = "button";
    buttons.append(cancel, ok);
    dialog.append(title, where, label, help, buttons);
    document.body.append(dialog);
    const finish = (answer: { report: boolean } | undefined) => {
      if (answer) remember(answer.report);
      dialog.close();
      dialog.remove();
      resolve(answer);
    };
    ok.addEventListener("click", () => finish({ report: box.checked }));
    cancel.addEventListener("click", () => finish(undefined));
    dialog.addEventListener("cancel", (event) => { event.preventDefault(); finish(undefined); });
    dialog.addEventListener("click", (event) => { if (event.target === dialog) finish(undefined); });
    dialog.showModal();
    ok.focus();
  });
}
