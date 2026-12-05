/** The `qsmxt run` arguments of a results set built on others (compose.ts), apart for its tests. */
import type { Offer } from "../protocol/index.ts";

/**
 * The `qsmxt run` arguments for an offer with these choices: every need's choice given (its sets,
 * or `compute`), so the run records what was shown.
 */
export function composeArgs(bids: string, offer: Offer, name: string, method: string | undefined, chosen: Map<string, string[]>, runs: string[]): string[] {
  const args = ["run", bids, "--pipeline", offer.pipeline, "--variant", name];
  if (offer.method_flag && method) args.push(offer.method_flag, method);
  for (const need of offer.needs) {
    const slugs = chosen.get(need.need) ?? [];
    if (slugs.length) args.push("--from", `${need.need}=${slugs.join(",")}`);
  }
  if (runs.length) args.push("--include", ...runs);
  return args;
}
