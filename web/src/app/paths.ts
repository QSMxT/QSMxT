/**
 * Paths as the person sees them. With qsmxt web, the page works in /data (the folder it serves,
 * mapped on the server) but shows that folder's real path, as the TUI and the server's own
 * messages do; in the browser, /data is the real thing.
 */
let realRoot: string | undefined;

/** With qsmxt web: the real folder /data stands for. */
export function setRealRoot(root: string | undefined): void {
  realRoot = root?.replace(/\/+$/, "") || undefined;
}

/** `text` with each /data path in it as its real path (unchanged in the browser). */
export function shownPaths(text: string): string {
  if (!realRoot) return text;
  return text.replace(/(^|[\s'"`(=:,])\/data(?=\/|$|[\s'"`),:.;])/g, (_, before: string) => `${before}${realRoot}`);
}

/** The real folder /data stands for (qsmxt web), or undefined in the browser. */
export function realRootOf(): string | undefined {
  return realRoot;
}
