/**
 * The runs chosen in the Data view: one list, shared by its table (rows marked), tiles (marked,
 * and which show), viewer (one run, or several side by side) and its "Clear". Chosen runs are
 * always among those shown (the table's filtered rows), in their order.
 */
export type ChooseMode = "only" | "toggle" | "range";

/** What the Data view's top panel shows for a selection: every run's tiles, one run's viewer,
 * or several runs' viewers side by side. One at a time. */
export type ViewMode = "grid" | "single" | "multi";

export function viewMode(chosen: readonly string[]): ViewMode {
  return chosen.length === 0 ? "grid" : chosen.length === 1 ? "single" : "multi";
}

export class Selection {
  private chosen = new Set<string>();
  private anchor: string | undefined;
  private shown: string[] = [];

  /** The runs chosen, in the order shown. */
  get list(): string[] {
    return this.shown.filter((r) => this.chosen.has(r));
  }

  has(run: string): boolean {
    return this.chosen.has(run);
  }

  /** The runs shown now (filtered, sorted): chosen ones no longer shown are let go. */
  setShown(runs: string[]): void {
    this.shown = [...runs];
    for (const r of [...this.chosen]) if (!this.shown.includes(r)) this.chosen.delete(r);
  }

  /**
   * Run `run` clicked: alone ("only"; clicked again when alone: none), added or taken away
   * ("toggle", Ctrl), or every run from the last clicked to it ("range", Shift).
   */
  choose(run: string, mode: ChooseMode = "only"): void {
    if (mode === "only" && this.chosen.size === 1 && this.chosen.has(run)) return this.clear();
    if (mode === "toggle") {
      if (this.chosen.has(run)) this.chosen.delete(run);
      else this.chosen.add(run);
    } else if (mode === "range" && this.anchor && this.shown.includes(this.anchor) && this.shown.includes(run)) {
      const [i, j] = [this.shown.indexOf(this.anchor), this.shown.indexOf(run)].sort((a, b) => a - b);
      for (const r of this.shown.slice(i, j + 1)) this.chosen.add(r);
    } else this.chosen = new Set([run]);
    if (mode !== "range") this.anchor = run;
  }

  /** Run `run` alone, as it is shown (no toggling off). */
  set(run: string): void {
    this.chosen = new Set([run]);
    this.anchor = run;
  }

  /** None chosen. */
  clear(): void {
    this.chosen.clear();
  }
}
