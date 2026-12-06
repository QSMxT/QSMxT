/**
 * QSMbly's splash: the front door of the in-browser page (QSMxT compiled to WebAssembly), as on
 * qsmbly's own site (its index.html landing overlay and LandingPage.js). Never with `qsmxt web`:
 * main.ts makes one only when no native back end answered.
 *
 * It shows on each plain visit; the app is at "#app", so Launch goes there and a link or reload
 * with "#app" opens the app directly. The header's logo brings the splash back. QSMxT loads
 * behind it meanwhile.
 */
import { el } from "../app/dom.ts";

const APP_HASH = "#app";

export interface SplashHost {
  /** Fetches the example dataset (the Files toolbar's sparkle). */
  example(): void;
}

const ARROW = `<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="5" y1="12" x2="19" y2="12"/><polyline points="12 5 19 12 12 19"/></svg>`;

const icon = (path: string) => `<div class="splash-card-icon"><svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${path}</svg></div>`;

// qsmbly's hero picture: a laptop running it, a susceptibility map on screen, the χ badge.
const ART = `<svg viewBox="0 0 400 310" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="A laptop running QSMbly in a browser, with a susceptibility map on screen">
<defs>
<linearGradient id="splash-g" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#60a5fa"/><stop offset="1" stop-color="#2563eb"/></linearGradient>
<linearGradient id="splash-tint" x1="0" y1="0" x2="0" y2="1"><stop stop-color="#60a5fa" stop-opacity=".18"/><stop offset="1" stop-color="#2563eb" stop-opacity=".05"/></linearGradient>
<radialGradient id="splash-glow" cx=".5" cy=".5" r=".5"><stop stop-color="#3b82f6" stop-opacity=".3"/><stop offset="1" stop-color="#3b82f6" stop-opacity="0"/></radialGradient>
<radialGradient id="splash-void" cx=".5" cy=".42" r=".55"><stop stop-color="#1c2533"/><stop offset=".7" stop-color="#0f141b"/><stop offset="1" stop-color="#0b0e14"/></radialGradient>
</defs>
<ellipse cx="200" cy="150" rx="215" ry="145" fill="url(#splash-glow)"/>
<ellipse cx="200" cy="262" rx="168" ry="12" fill="#3b82f6" fill-opacity=".08"/>
<polygon points="68,222 332,222 332,232 68,232" fill="#2563eb" fill-opacity=".35" stroke="url(#splash-g)" stroke-width="2.5" stroke-linejoin="round"/>
<polygon points="88,176 312,176 332,222 68,222" fill="url(#splash-tint)" stroke="url(#splash-g)" stroke-width="2.5" stroke-linejoin="round"/>
<line x1="100" y1="186" x2="300" y2="186" stroke="#60a5fa" stroke-opacity=".22" stroke-width="2" stroke-dasharray="6 5"/>
<line x1="96" y1="195" x2="304" y2="195" stroke="#60a5fa" stroke-opacity=".22" stroke-width="2" stroke-dasharray="6 5"/>
<line x1="92" y1="204" x2="308" y2="204" stroke="#60a5fa" stroke-opacity=".22" stroke-width="2" stroke-dasharray="6 5"/>
<rect x="176" y="209" width="48" height="8" rx="3" fill="#60a5fa" fill-opacity=".25"/>
<polygon points="96,44 304,44 312,176 88,176" fill="url(#splash-tint)" stroke="url(#splash-g)" stroke-width="3" stroke-linejoin="round"/>
<rect x="104" y="52" width="192" height="116" rx="4" fill="url(#splash-void)"/>
<rect x="104" y="52" width="192" height="20" fill="#60a5fa" fill-opacity=".10"/>
<line x1="104" y1="72" x2="296" y2="72" stroke="#60a5fa" stroke-opacity=".35" stroke-width="1.5"/>
<circle cx="120" cy="62" r="3.5" fill="#60a5fa" fill-opacity=".55"/><circle cx="133" cy="62" r="3.5" fill="#60a5fa" fill-opacity=".55"/><circle cx="146" cy="62" r="3.5" fill="#60a5fa" fill-opacity=".55"/>
<rect x="166" y="58" width="116" height="8" rx="4" fill="#60a5fa" fill-opacity=".12" stroke="#60a5fa" stroke-opacity=".4" stroke-width="1.5"/>
<rect x="174" y="61" width="8" height="6" rx="1.2" fill="#60a5fa" fill-opacity=".9"/>
<path d="M175.5 61 v-2.2 a2.5 2.5 0 0 1 5 0 v2.2" fill="none" stroke="#60a5fa" stroke-width="1.4"/>
<ellipse cx="200" cy="120" rx="49" ry="40" fill="#60a5fa" fill-opacity=".06"/>
<ellipse cx="200" cy="120" rx="49" ry="40" fill="none" stroke="#60a5fa" stroke-opacity=".5" stroke-width="2"/>
<ellipse cx="200" cy="120" rx="36" ry="29" fill="none" stroke="#60a5fa" stroke-opacity=".35" stroke-width="2"/>
<ellipse cx="200" cy="120" rx="22" ry="16" fill="none" stroke="#60a5fa" stroke-opacity=".25" stroke-width="2"/>
<line x1="200" y1="91" x2="200" y2="149" stroke="#60a5fa" stroke-opacity=".3" stroke-width="1.5"/>
<circle cx="188" cy="124" r="4" fill="#60a5fa" fill-opacity=".55"/><circle cx="213" cy="117" r="3" fill="#60a5fa" fill-opacity=".4"/>
<path d="M272 92 C 290 72, 306 56, 322 46" fill="none" stroke="#60a5fa" stroke-opacity=".6" stroke-width="2" stroke-dasharray="3 5" stroke-linecap="round"/>
<g transform="translate(318 6)"><rect width="64" height="64" rx="16" fill="url(#splash-g)"/>
<g transform="matrix(0.05572,0,0,-0.05572,19.5728,38.5758)"><path d="M265 -28 252 95 498 431H406L240 203L227 332C222 375 219 441 158 441C90 441 64 356 60 303L81 296C88 339 109 361 149 361C192 361 193 314 197 282L210 164L-52 -195H40L222 57L236 -62C241 -103 246 -205 307 -205C363 -205 398 -133 402 -73L381 -66C374 -86 370 -130 319 -130C279 -130 268 -59 265 -28Z" fill="#fff"/></g></g>
</svg>`;

const PAGE = `<div class="splash-scroll">
<nav class="splash-nav"><div class="splash-nav-inner">
<div class="splash-brand"><img src="brand/qsmbly.svg" alt="" width="26" height="26"><span>QSMbly</span></div>
<div class="splash-nav-links">
<a href="https://qsmxt.github.io/QSMxT/" target="_blank" rel="noopener noreferrer">Docs</a>
<a href="https://github.com/QSMxT/QSMxT" target="_blank" rel="noopener noreferrer">GitHub</a>
<a href="#app" class="splash-nav-launch" data-launch>Launch &rarr;</a>
</div></div></nav>
<div class="splash-inner">
<div class="splash-hero">
<div>
<h1 class="splash-title">QSMbly</h1>
<p class="splash-tagline">Quantitative Susceptibility Mapping, in your browser.</p>
<p class="splash-sub">The whole QSMxT pipeline, compiled to WebAssembly: turn DICOM or NIfTI into a BIDS dataset, run QSMxT's pipelines on it, and look through the results. Nothing to install, and your data stays on your computer.</p>
<div class="splash-cta">
<button class="splash-primary" type="button" data-launch>Launch QSMbly ${ARROW}</button>
<button class="splash-ghost" type="button" data-example>Try the example data</button>
</div>
</div>
<div class="splash-art">${ART}</div>
</div>
<section class="splash-section">
<h2>Why QSMbly?</h2>
<div class="splash-features">
<div class="splash-card">${icon('<path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/>')}<h3>Completely private</h3><p>Your data never leaves your device, so there's no need to de-identify scans first.</p></div>
<div class="splash-card">${icon('<path d="M13 2L3 14h9l-1 8 10-12h-9l1-8z"/>')}<h3>Zero installation</h3><p>No Python, MATLAB or Docker. QSMxT and its TUI run in this tab.</p></div>
<div class="splash-card">${icon('<path d="M4 6h16M4 12h16M4 18h10"/>')}<h3>The full QSMxT pipeline</h3><p>BIDS conversion, masking, phase unwrapping, background field removal and every QSM.rs dipole inversion, with QSMxT's defaults or your own pipeline.</p></div>
</div>
</section>
<section class="splash-sibling">
<p>QSMbly is QSMxT in the browser. For a whole study, with no memory limit and at full speed, install <a href="https://qsmxt.github.io/QSMxT/" target="_blank" rel="noopener noreferrer">QSMxT</a> and run <a href="https://qsmxt.github.io/QSMxT/reference/cli/#qsmxt-web" target="_blank" rel="noopener noreferrer"><code>qsmxt web</code></a>: this same page, with QSMxT running natively on your computer or a server.</p>
<button class="splash-primary" type="button" data-launch>Get started ${ARROW}</button>
</section>
<footer class="splash-footer">
<span>QSMbly · QSMxT in your browser</span>
<span><a href="https://github.com/QSMxT/QSMxT" target="_blank" rel="noopener noreferrer">QSMxT</a> · <a href="https://github.com/astewartau/QSM.rs" target="_blank" rel="noopener noreferrer">QSM.rs</a> · <a href="https://neurodesk.org/" target="_blank" rel="noopener noreferrer">Neurodesk</a></span>
</footer>
</div>
</div>`;

export class Splash {
  readonly element = el("div", "splash");

  constructor(host: SplashHost) {
    this.element.id = "splash";
    this.element.setAttribute("role", "dialog");
    this.element.setAttribute("aria-label", "QSMbly");
    this.element.innerHTML = PAGE;
    for (const b of this.element.querySelectorAll<HTMLElement>("[data-launch]")) {
      b.addEventListener("click", (e) => { e.preventDefault(); this.hide(); });
    }
    this.element.querySelector("[data-example]")?.addEventListener("click", () => { this.hide(); host.example(); });
    this.element.addEventListener("keydown", (e) => { if (e.key === "Escape") this.hide(); });
    this.element.hidden = location.hash === APP_HASH;
    document.body.append(this.element);
    if (!this.element.hidden) this.element.querySelector<HTMLElement>(".splash-primary")?.focus();
  }

  /** Back to the splash (the header's logo): drops "#app" without a history entry. */
  show(): void {
    if (location.hash === APP_HASH) history.replaceState(null, "", location.pathname + location.search);
    this.element.hidden = false;
    this.element.querySelector(".splash-scroll")?.scrollTo(0, 0);
    this.element.querySelector<HTMLElement>(".splash-primary")?.focus();
  }

  /** The app, at "#app" (no history entry, so Back leaves the page as before). */
  hide(): void {
    this.element.hidden = true;
    if (location.hash !== APP_HASH) history.replaceState(null, "", `${location.pathname}${location.search}${APP_HASH}`);
  }
}
