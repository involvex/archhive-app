/** Coarse last-failure class for browse / search (R48). Never holds cookie values. */
export type SiteErrorClass = "auth" | "network" | "other";

const AUTH_RE =
  /\b(auth|unauthorized|forbidden|401|403|login|log[\s-]?in|sign[\s-]?in|cookie|cookies|logged[\s-]?out|session)\b/i;
const NETWORK_RE =
  /\b(network|timeout|timed[\s-]?out|fetch failed|failed to fetch|econnrefused|enotfound|dns|offline|unreachable|connection refused|temporarily unavailable|502|503|504)\b/i;

/** Map a browse/search error string to a badge class. */
export function classifySiteError(message: string): SiteErrorClass {
  const msg = message.trim();
  if (!msg) return "other";
  if (AUTH_RE.test(msg)) return "auth";
  if (NETWORK_RE.test(msg)) return "network";
  return "other";
}

export function siteErrorClassLabel(cls: SiteErrorClass): string {
  switch (cls) {
    case "auth":
      return "Auth";
    case "network":
      return "Network";
    case "other":
      return "Error";
    default: {
      const _exhaustive: never = cls;
      return _exhaustive;
    }
  }
}
