/** Tiny client-side fuzzy score — no new dependency. Higher is better; 0 = no match. */

export function normalizeFuzzy(text: string): string {
  return text.trim().toLowerCase();
}

export function fuzzyScore(query: string, text: string): number {
  const q = normalizeFuzzy(query);
  if (!q) return 1;
  const t = normalizeFuzzy(text);
  if (!t) return 0;
  if (t === q) return 100;
  if (t.startsWith(q)) return 80 + Math.min(19, q.length);
  const idx = t.indexOf(q);
  if (idx >= 0) return 50 + Math.max(0, 20 - idx);

  // Subsequence: all query chars in order.
  let qi = 0;
  let first = -1;
  let last = -1;
  for (let i = 0; i < t.length && qi < q.length; i++) {
    if (t[i] === q[qi]) {
      if (first < 0) first = i;
      last = i;
      qi++;
    }
  }
  if (qi < q.length) return 0;
  const span = last - first + 1;
  return Math.max(1, 30 - (span - q.length));
}

export function fuzzyFilter<T>(
  items: T[],
  query: string,
  getText: (item: T) => string,
  limit = 20,
): T[] {
  const q = normalizeFuzzy(query);
  if (!q) return items.slice(0, limit);
  return items
    .map((item) => ({ item, score: fuzzyScore(q, getText(item)) }))
    .filter((x) => x.score > 0)
    .sort((a, b) => b.score - a.score || getText(a.item).localeCompare(getText(b.item)))
    .slice(0, limit)
    .map((x) => x.item);
}
