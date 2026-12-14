/** Max blocked tags persisted in AppSettings (R44). */
export const BLOCKED_TAGS_CAP = 100;

/** Trim, drop blanks, case-insensitive dedupe, cap at {@link BLOCKED_TAGS_CAP}. */
export function normalizeBlockedTags(tags: readonly string[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const raw of tags) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const key = trimmed.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(trimmed);
    if (out.length >= BLOCKED_TAGS_CAP) break;
  }
  return out;
}

/**
 * Returns the first blocked tag that matches an item tag (exact, case-insensitive
 * after trim). Blocking `ass` does not match `class`.
 */
export function matchingBlockedTag(
  tags: readonly string[] | undefined | null,
  blockedTags: readonly string[] | undefined | null,
): string | null {
  if (!tags?.length || !blockedTags?.length) return null;
  const blocked = new Set(blockedTags.map((t) => t.trim().toLowerCase()).filter(Boolean));
  if (blocked.size === 0) return null;
  for (const tag of tags) {
    const key = tag.trim().toLowerCase();
    if (key && blocked.has(key)) return tag.trim();
  }
  return null;
}

export function tagBlockRevealKey(item: { id: string; site_id?: string }): string {
  if (typeof item.site_id === "string" && item.site_id) {
    return `browse:${item.site_id}:${item.id}`;
  }
  return `scene:${item.id}`;
}
