/**
 * The page inside a Neurodesk web-app catalogue (neurodesk/webapps, e.g.
 * webapps.neurodesk.org/qsmbly/). The catalogue's build marks the page `<html data-neurodesk-app>`
 * and adds its shell (app-shell.js), which puts the catalogue's bar into the page's `<header>`:
 * the app's name and version, About, Cite, Privacy and Standalone from the catalogue's registry,
 * its theme and links. The bar replaces the header; the shell keeps the header's
 * `data-neurodesk-utility` controls (index.html: what runs, the layout menu, the phone toggles)
 * in a row under it (style.css, `body.neurodesk`). The page opens without its splash and leaves
 * cross-origin isolation to the catalogue's service worker (startup.ts). Elsewhere nothing
 * changes.
 */
export function neurodeskHosted(root: Pick<Element, "hasAttribute"> = document.documentElement): boolean {
  return root.hasAttribute("data-neurodesk-app");
}
