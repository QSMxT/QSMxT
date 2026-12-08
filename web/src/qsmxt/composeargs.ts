/** The `qsmxt run` arguments of a results set built on others (compose.ts), apart for its tests. */
import type { NeedChoice, Offer } from "../protocol/index.ts";

/** The needs with this method (each χ-separation method reads its own maps), else the offer's. */
export function needsOf(offer: Offer, method: string | undefined): NeedChoice[] {
  const own = offer.methods.find((m) => m.id === method)?.needs;
  return own?.length ? own : offer.needs;
}

/**
 * The `qsmxt run` arguments for an offer with these choices: every need's choice given (its sets,
 * or `compute`), so the run records what was shown.
 */
export function composeArgs(bids: string, offer: Offer, name: string, method: string | undefined, chosen: Map<string, string[]>, runs: string[]): string[] {
  const args = ["run", bids, "--pipeline", offer.pipeline, "--variant", name];
  if (offer.method_flag && method) args.push(offer.method_flag, method);
  for (const need of needsOf(offer, method)) {
    const slugs = chosen.get(need.need) ?? [];
    if (slugs.length) args.push("--from", `${need.need}=${slugs.join(",")}`);
  }
  if (runs.length) args.push("--include", ...runs);
  return args;
}

/**
 * What a run also computes in the new set, as a sentence ("Also computes χ with the default QSM
 * settings and a segmentation with the default segmentation settings."); empty when nothing is.
 */
export function alsoComputes(needs: NeedChoice[], chosen: Map<string, string[]>): string {
  const what = needs.filter((n) => n.computes && (chosen.get(n.need) ?? []).includes("compute")).map((n) => n.computes as string);
  if (!what.length) return "";
  const list = what.length === 1 ? what[0] : `${what.slice(0, -1).join(", ")} and ${what[what.length - 1]}`;
  return `Also computes ${list}.`;
}
