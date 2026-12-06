/**
 * The main terminal (xterm.js): a dock panel that re-fits to every change of its size, and the
 * links in any terminal's text (files, folders, web addresses).
 */
import { FitAddon } from "@xterm/addon-fit";
import { Terminal, type ILink } from "@xterm/xterm";
import { stopAndClose } from "../jobs.ts";
import { fitWhole, terminalOptions, useWebgl, whenFontReady } from "../termstyle.ts";
import { touchKeys } from "../touchkeys.ts";
import { resolvePath } from "../vfs.ts";
import { welcomeOnStart } from "../welcome.ts";
import { $, dataPath, type Page } from "./page.ts";

export type TerminalWiring = ReturnType<typeof createTerminal>;

export function createTerminal(page: Page) {
  const { vfs, dock } = page;
  const terminal = new Terminal(terminalOptions());
  const fit = new FitAddon();
  terminal.loadAddon(fit);
  // The main terminal is a dock panel; closing it while something runs there asks first, and the
  // Welcome tab, the Layout menu and the TUI button bring it back.
  // Every change of its size (a split dragged, the panel moved to another group) re-fits xterm,
  // and the resize reaches QSMxT: the TUI as a `CSI 8` report, the CLI through `terminal_size`.
  const terminalElement = $("#terminal");
  function refit(): void {
    // A hidden panel measures 0 × 0: fitting it would shrink the TUI to 2 columns.
    if (terminalElement.offsetWidth < 40 || terminalElement.offsetHeight < 20) return;
    fitWhole(terminal, fit);
  }
  dock.define({
    id: "terminal", title: "Terminal", tooltip: "Terminal: the qsmxt CLI and TUI", persistent: true,
    view: { element: $("#terminal-box"), shown: refit, focus: () => terminal.focus() },
    // Closing it stops what runs there at once (a QSM run says so, with Re-run).
    confirmClose: async () => {
      if (!page.shell.busy) return true;
      return stopAndClose("the Terminal", page.shell.current, () => page.shell.stop(), (line) => void page.commands.command(line));
    },
  });
  // No saved layout: Welcome alone (main.ts), the Terminal on demand; with Welcome turned off, the Terminal.
  dock.restore(() => { if (!welcomeOnStart()) dock.reopen("terminal"); });
  // The terminal's box sits in the page (qsmxt.html) until the dock shows it: not laid out yet, it
  // waits out of sight (the TUI may start in it), and the dock moves it into its panel on demand.
  if (!dock.has("terminal")) {
    const parked = document.createElement("div");
    parked.className = "terminal-parked";
    parked.hidden = true;
    document.body.append(parked);
    parked.append($("#terminal-box"));
  }
  terminal.open(terminalElement);
  terminalElement.after(touchKeys(terminal));
  const webgl = useWebgl(terminal, refit);
  terminalElement.dataset.renderer = webgl ? "webgl" : "dom";
  whenFontReady(terminal, refit);
  refit();
  new ResizeObserver(refit).observe(terminalElement);


  // File paths printed in a terminal open on click.
  const PATH = /(?:\/[\w.+@=-]+)+|[\w.+@=-]+(?:\/[\w.+@=-]+)*\.(?:nii(?:\.gz)?|json|svg|png|tsv|csv|txt|html|log|toml|md)\b/g;
  const URL_TEXT = /https?:\/\/[^\s"'<>│]+/g;
  /**
   * Links in a terminal's text, the TUI's included: a file opens in the page (NiiVue, the editor),
   * a folder under /data is shown in the file list, and a web address opens in a new browser tab.
   */
  function linkPaths(term: Terminal, cwd: () => string): void {
   term.registerLinkProvider({
    provideLinks(y, callback) {
      const line = term.buffer.active.getLine(y - 1)?.translateToString(true) ?? "";
      const links: ILink[] = [];
      const add = (index: number, text: string, activate: () => void) => {
        const start = index + 1;
        links.push({
          range: { start: { x: start, y }, end: { x: start + text.length - 1, y } },
          text,
          decorations: { pointerCursor: true, underline: true },
          activate: (event) => { event.preventDefault(); activate(); },
        });
      };
      const urls: [number, number][] = [];
      for (const match of line.matchAll(URL_TEXT)) {
        const text = match[0].replace(/[.,:;)\]]+$/, "");
        urls.push([match.index!, match.index! + text.length]);
        add(match.index!, text, () => window.open(text, "_blank", "noopener"));
      }
      for (const match of line.matchAll(PATH)) {
        if (urls.some(([a, b]) => match.index! >= a && match.index! < b)) continue;
        const text = match[0].replace(/[.,:;)]+$/, "");
        const abs = resolvePath(cwd(), text);
        const node = vfs.lookup(abs);
        if (node?.kind === "file") add(match.index!, text, () => page.files.openFile(abs));
        else if (node?.kind === "dir" && dataPath(abs) !== undefined) {
          add(match.index!, text, () => {
            const rel = dataPath(abs)!;
            if (rel) page.files.explorer.expand(rel);
            page.files.explorer.select(rel || undefined);
            void page.files.explorer.refresh();
          });
        }
      }
      callback(links.length ? links : undefined);
    },
   });
  }
  linkPaths(terminal, () => page.shell.cwd);
  return { terminal, element: terminalElement, refit, linkPaths };
}
