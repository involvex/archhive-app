import { normalizeQuery } from "./queryIntent";

/** Compact local alias map. Keys and values are lowercase. */
const SYNONYMS: Record<string, string[]> = {
  bj: ["blowjob"],
  blowjob: ["bj"],
  hj: ["handjob"],
  handjob: ["hj"],
  "3some": ["threesome"],
  threesome: ["3some"],
  milf: ["mature"],
  mature: ["milf"],
  tits: ["boobs", "breasts"],
  boobs: ["tits", "breasts"],
  breasts: ["tits", "boobs"],
  "big tits": ["big boobs", "bigtits"],
  "big boobs": ["big tits", "bigtits"],
  redhead: ["ginger"],
  ginger: ["redhead"],
  lesbian: ["lez"],
  lez: ["lesbian"],
  amateur: ["homemade"],
  homemade: ["amateur"],
  creampie: ["cream pie"],
  "cream pie": ["creampie"],
  jav: ["japanese", "japan"],
  japanese: ["jav"],
  asian: ["japanese"],
  pov: ["point of view"],
};

function unique(values: string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const value of values) {
    const key = value.trim().toLowerCase();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(key);
  }
  return out;
}

/** Query tokens plus local synonyms, used for scoring and empty-result retry. */
export function expandQueryTerms(query: string): string[] {
  const text = normalizeQuery(query).toLowerCase();
  if (!text) return [];
  const terms = [text, ...text.split(" ")];
  const phrase = SYNONYMS[text] ?? [];
  const tokens = text.split(" ").flatMap((token) => [token, ...(SYNONYMS[token] ?? [])]);
  return unique([...terms, ...phrase, ...tokens]);
}

/**
 * Alternate slug for a second search wave when the original query finds nothing.
 * Returns null when there is no distinct expansion.
 */
export function synonymBrowseSlug(query: string): string | null {
  const text = normalizeQuery(query).toLowerCase();
  if (!text) return null;
  const phrase = SYNONYMS[text]?.[0];
  if (phrase && phrase !== text) return phrase;
  const parts = text.split(" ");
  let changed = false;
  const next = parts.map((part) => {
    const alias = SYNONYMS[part]?.[0];
    if (alias && alias !== part) {
      changed = true;
      return alias;
    }
    return part;
  });
  if (!changed) return null;
  const slug = next.join(" ");
  return slug === text ? null : slug;
}
