/** In-page replacements for the browser's alert() and confirm(). */

import { shownPaths } from "./paths.ts";

let toasts: HTMLElement | undefined;

/** A short message in the corner that fades on its own. */
export function toast(message: string, kind: "error" | "info" = "error", action?: { label: string; run: () => void }): void {
  message = shownPaths(message);
  if (!toasts) {
    toasts = document.createElement("div");
    toasts.className = "toasts";
    toasts.setAttribute("aria-live", "polite");
    document.body.append(toasts);
  }
  const item = document.createElement("div");
  item.className = `toast ${kind}`;
  item.textContent = message;
  item.addEventListener("click", () => item.remove());
  if (action) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = action.label;
    button.addEventListener("click", () => action.run());
    item.append(button);
  }
  toasts.append(item);
  setTimeout(() => item.remove(), action ? 15000 : kind === "error" ? 8000 : 4000);
}

/**
 * A toast that asks: its buttons, one per choice, and a close button. Resolves with the choice,
 * or undefined when it is closed or times out. Inline, not a modal: the page stays usable.
 */
export function toastChoice<T extends string>(message: string, choices: { label: string; value: T }[], timeoutMs = 20000): Promise<T | undefined> {
  message = shownPaths(message);
  if (!toasts) {
    toasts = document.createElement("div");
    toasts.className = "toasts";
    toasts.setAttribute("aria-live", "polite");
    document.body.append(toasts);
  }
  return new Promise((resolve) => {
    const item = document.createElement("div");
    item.className = "toast info toast-choice";
    const text = document.createElement("p");
    text.textContent = message;
    const buttons = document.createElement("div");
    buttons.className = "toast-buttons";
    let timer = 0;
    const finish = (answer: T | undefined) => {
      clearTimeout(timer);
      item.remove();
      resolve(answer);
    };
    for (const { label, value } of choices) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = label;
      b.addEventListener("click", () => finish(value));
      buttons.append(b);
    }
    const close = document.createElement("button");
    close.type = "button";
    close.className = "toast-close";
    close.textContent = "×";
    close.title = "Dismiss";
    close.addEventListener("click", () => finish(undefined));
    item.append(close, text, buttons);
    toasts!.append(item);
    timer = window.setTimeout(() => finish(undefined), timeoutMs);
  });
}

export interface ConfirmOptions {
  confirm?: string;
  cancel?: string;
  danger?: boolean;
}

/** Asks a yes/no question in a small dialog. Enter confirms, Escape cancels. */
export function ask(message: string, options: ConfirmOptions = {}): Promise<boolean> {
  message = shownPaths(message);
  return new Promise((resolve) => {
    const dialog = document.createElement("dialog");
    dialog.className = "ask";
    const text = document.createElement("p");
    text.textContent = message;
    const buttons = document.createElement("div");
    buttons.className = "ask-buttons";
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.textContent = options.cancel ?? "Cancel";
    const ok = document.createElement("button");
    ok.type = "button";
    ok.className = options.danger ? "danger" : "primary";
    ok.textContent = options.confirm ?? "OK";
    buttons.append(cancel, ok);
    dialog.append(text, buttons);
    document.body.append(dialog);
    const finish = (answer: boolean) => {
      dialog.close();
      dialog.remove();
      resolve(answer);
    };
    ok.addEventListener("click", () => finish(true));
    cancel.addEventListener("click", () => finish(false));
    dialog.addEventListener("cancel", (event) => { event.preventDefault(); finish(false); });
    dialog.addEventListener("click", (event) => { if (event.target === dialog) finish(false); });
    dialog.showModal();
    ok.focus();
  });
}

/** Asks a question with several answers in a small dialog; undefined when it is cancelled (Escape). */
export function askChoice<T extends string>(message: string, choices: { label: string; value: T; danger?: boolean }[], cancel = "Cancel"): Promise<T | undefined> {
  message = shownPaths(message);
  return new Promise((resolve) => {
    const dialog = document.createElement("dialog");
    dialog.className = "ask";
    const text = document.createElement("p");
    text.textContent = message;
    const buttons = document.createElement("div");
    buttons.className = "ask-buttons";
    const finish = (answer: T | undefined) => {
      dialog.close();
      dialog.remove();
      resolve(answer);
    };
    const no = document.createElement("button");
    no.type = "button";
    no.textContent = cancel;
    no.addEventListener("click", () => finish(undefined));
    buttons.append(no);
    const made = choices.map(({ label, value, danger }, i) => {
      const choice = document.createElement("button");
      choice.type = "button";
      choice.className = danger ? "danger" : i === choices.length - 1 ? "primary" : "";
      choice.textContent = label;
      choice.addEventListener("click", () => finish(value));
      buttons.append(choice);
      return choice;
    });
    dialog.append(text, buttons);
    document.body.append(dialog);
    dialog.addEventListener("cancel", (event) => { event.preventDefault(); finish(undefined); });
    dialog.addEventListener("click", (event) => { if (event.target === dialog) finish(undefined); });
    dialog.showModal();
    made[made.length - 1]?.focus();
  });
}

/** Asks for a line of text in a small dialog; undefined when it is cancelled (Escape). */
export function askText(message: string, initial = "", confirm = "OK"): Promise<string | undefined> {
  return new Promise((resolve) => {
    const dialog = document.createElement("dialog");
    dialog.className = "ask";
    const text = document.createElement("p");
    text.textContent = message;
    const input = document.createElement("input");
    input.type = "text";
    input.className = "ask-input";
    input.value = initial;
    input.setAttribute("aria-label", message);
    const buttons = document.createElement("div");
    buttons.className = "ask-buttons";
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.textContent = "Cancel";
    const ok = document.createElement("button");
    ok.type = "button";
    ok.className = "primary";
    ok.textContent = confirm;
    buttons.append(cancel, ok);
    dialog.append(text, input, buttons);
    document.body.append(dialog);
    const finish = (answer: string | undefined) => {
      dialog.close();
      dialog.remove();
      resolve(answer);
    };
    ok.addEventListener("click", () => finish(input.value.trim() || undefined));
    cancel.addEventListener("click", () => finish(undefined));
    input.addEventListener("keydown", (event) => { if (event.key === "Enter") finish(input.value.trim() || undefined); });
    dialog.addEventListener("cancel", (event) => { event.preventDefault(); finish(undefined); });
    dialog.showModal();
    input.focus();
    input.select();
  });
}


/** Menu items that start something (run QSMxT, drive the TUI): shown in the accent colour. */
export function startsSomething(label: string): boolean {
  return /^(Run|Re-run|Open in TUI|Load in TUI|Validate|Create BIDS|Convert|Build BIDS|Tune|Preview mask|New pipeline)/.test(label);
}

/** Menu items without repeats: the first of each label is kept. */
export function uniqueLabels<T extends [string, ...unknown[]]>(items: T[]): T[] {
  const seen = new Set<string>();
  return items.filter(([label]) => !seen.has(label) && !!seen.add(label));
}
