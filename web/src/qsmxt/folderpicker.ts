/**
 * qsmxt web's folder picker: moving the page's root to another folder on the server (under its
 * `--browse` base). A breadcrumb, the folders here (datasets marked), recent folders, and Open
 * this folder. An in-page dialog, as the page's other questions. A folder the server warns about
 * (the home folder, network drives: everything under it is watched and scanned) asks first.
 */
import { ApiFailure } from "../backend/api.ts";
import type { NativeLink } from "./native.ts";
import { el } from "../app/dom.ts";


/** Shows the picker; `stopAll` stops what runs (for "Stop and switch"). */
export function pickFolder(link: NativeLink, stopAll: () => Promise<void>, note: (text: string, kind?: "info" | "error") => void): void {
  const hello = link.hello;
  const base = hello.browse;
  if (!base) return;
  const home = hello.home ?? "";
  const short = (p: string) => (home && (p === home || p.startsWith(`${home}/`)) ? `~${p.slice(home.length)}` : p);
  const dialog = el("dialog", "ask folder-picker");
  const crumbs = el("div", "folder-crumbs");
  const list = el("div", "folder-list");
  const recent = el("div", "folder-recent");
  const status = el("p", "folder-status");
  const buttons = el("div", "ask-buttons");
  const cancel = el("button", "", "Cancel");
  cancel.type = "button";
  const open = el("button", "primary", "Open this folder");
  open.type = "button";
  buttons.append(cancel, open);
  dialog.append(el("strong", "", `A folder on ${hello.host}`), crumbs, list, recent, status, buttons);
  document.body.append(dialog);
  let here = hello.root.startsWith(base) ? hello.root : base;
  /** The server's warning about `here`, if any. */
  let warn = "";
  const close = () => {
    dialog.close();
    dialog.remove();
  };
  cancel.addEventListener("click", close);
  dialog.addEventListener("cancel", (e) => { e.preventDefault(); close(); });

  const show = async (path: string) => {
    status.textContent = "";
    warn = "";
    list.replaceChildren(el("p", "muted", "Reading…"));
    try {
      const r = await link.call("root.list_dirs", { path }) as Record<string, unknown>;
      here = String(r.path);
      warn = typeof r.warn === "string" ? r.warn : "";
      // The breadcrumb, from the base.
      crumbs.replaceChildren();
      const rel = here.slice(base.length).split("/").filter(Boolean);
      const parts: [string, string][] = [[short(base), base]];
      rel.forEach((name, i) => parts.push([name, `${base}/${rel.slice(0, i + 1).join("/")}`]));
      parts.forEach(([label, target], i) => {
        if (i) crumbs.append(el("span", "folder-sep", "/"));
        const b = el("button", "folder-crumb", label);
        b.type = "button";
        b.addEventListener("click", () => void show(target));
        crumbs.append(b);
      });
      const dirs = r.dirs as { name: string; bids: boolean }[];
      list.replaceChildren(...(dirs.length ? dirs.map((d) => {
        const b = el("button", "folder-item");
        b.type = "button";
        b.append(el("span", "folder-name", d.name));
        if (d.bids) b.append(el("span", "badge ok", "BIDS"));
        b.addEventListener("click", () => void show(`${here}/${d.name}`));
        return b;
      }) : [el("p", "muted", "No folders here.")]));
      open.textContent = `Open ${short(here)}`;
    } catch (error) {
      list.replaceChildren(el("p", "run-error", (error as Error).message));
    }
  };

  const recentRoots = (hello.recent ?? []).filter((r) => r !== hello.root && r.startsWith(base)).slice(0, 5);
  if (recentRoots.length) {
    recent.append(el("span", "muted", "Recent: "));
    for (const r of recentRoots) {
      const b = el("button", "folder-crumb", short(r));
      b.type = "button";
      b.addEventListener("click", () => void show(r));
      recent.append(b);
    }
  }

  open.addEventListener("click", async () => {
    if (here === hello.root) return close();
    const go = async (): Promise<void> => {
      try {
        await link.call("root.set", { path: here });
        status.textContent = "Opening…";
        // The server tells every page; this one reloads on it (native.ts onRoot).
      } catch (error) {
        const message = (error as Error).message;
        // Work goes on in the root (it says what): the server says so by its code.
        if (!(error instanceof ApiFailure && error.code === "busy")) return void (status.textContent = message);
        status.replaceChildren(el("span", "", `${message.replace(/^busy: /, "")}. `));
        const stop = el("button", "danger", "Stop and switch");
        stop.type = "button";
        stop.addEventListener("click", async () => {
          stop.disabled = true;
          await stopAll();
          await go();
        });
        status.append(stop);
      }
    };
    if (!warn) return void (await go());
    // Asked in the dialog: Open anyway, or stay to choose another folder.
    status.replaceChildren(el("span", "", `${warn} `));
    const other = el("button", "", "Choose another");
    other.type = "button";
    other.addEventListener("click", () => void (status.textContent = ""));
    const anyway = el("button", "danger", "Open anyway");
    anyway.type = "button";
    anyway.addEventListener("click", () => {
      status.textContent = "";
      void go();
    });
    status.append(other, " ", anyway);
  });
  dialog.showModal();
  void show(here);
  void note;
}
