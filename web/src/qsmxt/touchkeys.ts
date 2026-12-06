/**
 * Keys a touch screen's keyboard does not have, for a terminal (the TUI's Esc, Tab, arrows, F5):
 * a row of buttons under it, shown only on a touch screen (phone.css). A key goes in as if typed
 * (xterm's `input`), so the TUI and the shell get it as they get any other. The buttons never take
 * the focus, so the on-screen keyboard stays as it was; ⌨ shows or hides it.
 */
import type { Terminal } from "@xterm/xterm";
import { el } from "../app/dom.ts";

/** Label, what it sends, its tooltip. The TUI's keys: crates/qsmxt-tui (Esc back, F5 run or save). */
const KEYS: [string, string, string][] = [
  ["Esc", "\x1b", "Escape: back, cancel"],
  ["Tab", "\t", "Tab: the next tab or field"],
  ["⇧Tab", "\x1b[Z", "Shift+Tab: the previous tab or field"],
  ["←", "\x1b[D", "Left"],
  ["↑", "\x1b[A", "Up"],
  ["↓", "\x1b[B", "Down"],
  ["→", "\x1b[C", "Right"],
  ["↵", "\r", "Enter"],
  ["Space", " ", "Space: toggle"],
  ["PgUp", "\x1b[5~", "Page up"],
  ["PgDn", "\x1b[6~", "Page down"],
  ["F5", "\x1b[15~", "F5: run, or save and exit"],
  ["q", "q", "q: quit the TUI"],
];

/** The key row for `term`, to put right after the element the terminal opened in. */
export function touchKeys(term: Terminal): HTMLElement {
  const bar = el("div", "touch-keys");
  bar.role = "toolbar";
  bar.setAttribute("aria-label", "Terminal keys");
  const key = (label: string, title: string, press: () => void) => {
    const b = el("button", "", label);
    b.type = "button";
    b.title = title;
    b.tabIndex = -1;
    // Not focused: the terminal keeps the keyboard (and the on-screen keyboard stays put).
    b.addEventListener("pointerdown", (event) => event.preventDefault());
    b.addEventListener("click", press);
    bar.append(b);
    return b;
  };
  const keyboard = key("⌨", "Show or hide the keyboard", () => {
    const typing = term.textarea && document.activeElement === term.textarea;
    if (typing) term.blur();
    else term.focus();
  });
  keyboard.classList.add("touch-keys-keyboard");
  for (const [label, data, title] of KEYS) key(label, title, () => term.input(data, true));
  return bar;
}
