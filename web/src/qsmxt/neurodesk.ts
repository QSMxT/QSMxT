/**
 * The page inside a Neurodesk web-app catalogue (neurodesk/webapps, e.g.
 * webapps.neurodesk.org/qsmbly/). The catalogue's build marks the page `<html data-neurodesk-app>`
 * and adds its shell (app-shell.js), which puts the catalogue's bar into the page's `<header>`:
 * the app's name and version, About, Cite, Privacy and Standalone from the catalogue's registry,
 * its theme and links. The page then leaves its branding to that bar (no logo or title of its
 * own, no splash) and shows the bar as the header's first row (style.css, `body.neurodesk`), and
 * leaves cross-origin isolation to the catalogue's service worker (startup.ts). Elsewhere nothing
 * changes.
 */
export function neurodeskHosted(root: Pick<Element, "hasAttribute"> = document.documentElement): boolean {
  return root.hasAttribute("data-neurodesk-app");
}
