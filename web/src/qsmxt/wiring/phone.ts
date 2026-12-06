/**
 * The page on a phone (a narrow window, or a short one on a touch screen): one tab at a time,
 * switched from the header; the sidebar (files, datasets, pipelines) as a drawer over the page;
 * and menus as sheets from the bottom of the screen (phone.css). Everything follows `body.phone`,
 * so the desktop layout is untouched, and the dock's own layout (its splits) is kept underneath.
 */
import { el } from "../../app/dom.ts";
import { dismissible } from "../runhead.ts";
import { $, type Page } from "./page.ts";

/** When the page is laid out for a phone: phone.css's `body.phone` rules follow this. */
export const PHONE_QUERY = "(max-width: 700px), (max-height: 500px) and (pointer: coarse)";

/** Whether the page is laid out for a phone now. */
export function isPhone(): boolean {
  return document.body.classList.contains("phone");
}

export function createPhone(page: Page, layoutItems: () => [string, () => void][]): void {
  const { dock } = page;
  const query = matchMedia(PHONE_QUERY);

  // The drawer: the sidebar, over the page, from the header's ☰.
  const toggle = $<HTMLButtonElement>("#drawer-toggle");
  const backdrop = el("div", "drawer-backdrop");
  document.body.append(backdrop);
  const drawer = (open: boolean) => {
    document.body.classList.toggle("drawer-open", open);
    toggle.setAttribute("aria-expanded", String(open));
  };
  toggle.addEventListener("click", () => drawer(!document.body.classList.contains("drawer-open")));
  backdrop.addEventListener("click", () => drawer(false));
  window.addEventListener("keydown", (event) => { if (event.key === "Escape") drawer(false); });
  // Something opened from the drawer (a file, a dataset) is shown at once.
  dock.onActive(() => drawer(false));

  // The tab switcher: the active tab's title in the header; a tap lists every open tab.
  const switcher = $<HTMLButtonElement>("#panel-switch");
  const title = switcher.querySelector<HTMLElement>(".panel-switch-title")!;
  const count = switcher.querySelector<HTMLElement>(".panel-switch-count")!;
  const update = () => {
    const panels = dock.panels();
    title.textContent = panels.find((p) => p.active)?.title ?? "No tab open";
    count.textContent = panels.length > 1 ? String(panels.length) : "";
    count.title = `${panels.length} tabs open`;
  };
  dock.onChange(update);
  update();
  switcher.addEventListener("click", () => {
    if (document.querySelector(".panel-sheet")) return;
    document.querySelector(".layout-popup")?.remove();
    const sheet = el("div", "context-menu layout-popup panel-sheet");
    sheet.role = "menu";
    const close = dismissible(sheet, switcher, () => {});
    sheet.append(el("div", "menu-header", "Open tabs"));
    for (const p of dock.panels()) {
      const row = el("div", `panel-sheet-row${p.active ? " on" : ""}`);
      const go = el("button", "panel-sheet-go", p.title + (p.dirty ? " ●" : ""));
      go.type = "button";
      go.role = "menuitem";
      go.addEventListener("click", () => {
        close();
        dock.focus(p.id);
      });
      row.append(go);
      if (p.closable) {
        const x = el("button", "panel-sheet-close", "×");
        x.type = "button";
        x.title = `Close ${p.title}`;
        x.setAttribute("aria-label", x.title);
        x.addEventListener("click", () => {
          close();
          void dock.requestClose(p.id);
        });
        row.append(x);
      }
      sheet.append(row);
    }
    sheet.append(el("hr"));
    // The Layout menu's entries, but the sidebar's (the ☰ drawer is the sidebar here).
    for (const [label, run] of layoutItems().slice(1)) {
      const item = el("button", "", label);
      item.type = "button";
      item.role = "menuitem";
      item.addEventListener("click", () => {
        close();
        run();
      });
      sheet.append(item);
    }
    document.body.append(sheet);
  });

  const apply = () => {
    document.body.classList.toggle("phone", query.matches);
    if (!query.matches) drawer(false);
    dock.setSingle(query.matches);
  };
  query.addEventListener("change", apply);
  apply();
}
