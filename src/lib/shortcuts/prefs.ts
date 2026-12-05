/**
 * Persist in-app shortcut enable/disable + key rebinds in localStorage
 * (same pattern as amoled.ts — no AppSettings migration).
 */

import { getRegisteredShortcuts, setShortcutEnabled, setShortcutKeys } from "./registry";

const STORAGE_KEY = "archhive_shortcut_prefs";

export interface ShortcutPref {
  enabled?: boolean;
  keys?: string;
}

export type ShortcutPrefs = Record<string, ShortcutPref>;

export function loadShortcutPrefs(): ShortcutPrefs {
  if (typeof window === "undefined" || typeof localStorage === "undefined") {
    return {};
  }
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as unknown;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    return parsed as ShortcutPrefs;
  } catch {
    return {};
  }
}

export function saveShortcutPrefs(prefs: ShortcutPrefs): void {
  if (typeof window === "undefined" || typeof localStorage === "undefined") return;
  try {
    const cleaned: ShortcutPrefs = {};
    for (const [id, pref] of Object.entries(prefs)) {
      if (!pref || typeof pref !== "object") continue;
      const entry: ShortcutPref = {};
      if (typeof pref.enabled === "boolean") entry.enabled = pref.enabled;
      if (typeof pref.keys === "string" && pref.keys.trim()) entry.keys = pref.keys.trim();
      if (entry.enabled !== undefined || entry.keys !== undefined) {
        cleaned[id] = entry;
      }
    }
    if (Object.keys(cleaned).length === 0) {
      localStorage.removeItem(STORAGE_KEY);
    } else {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(cleaned));
    }
  } catch {
    /* storage unavailable */
  }
}

/** Apply persisted prefs onto currently registered shortcuts. */
export function applyShortcutPrefs(prefs: ShortcutPrefs = loadShortcutPrefs()): void {
  for (const [id, pref] of Object.entries(prefs)) {
    if (!pref) continue;
    if (typeof pref.enabled === "boolean") {
      setShortcutEnabled(id, pref.enabled);
    }
    if (typeof pref.keys === "string" && pref.keys.trim()) {
      setShortcutKeys(id, pref.keys.trim());
    }
  }
}

export function updateShortcutPref(
  id: string,
  patch: ShortcutPref,
  defaults?: { keys: string },
): ShortcutPrefs {
  const prefs = loadShortcutPrefs();
  const next: ShortcutPref = { ...prefs[id], ...patch };
  // Drop keys if they match the default so prefs stay small.
  if (defaults?.keys && next.keys && next.keys.trim() === defaults.keys.trim()) {
    delete next.keys;
  }
  if (next.enabled === true) {
    delete next.enabled;
  }
  if (next.enabled === undefined && next.keys === undefined) {
    delete prefs[id];
  } else {
    prefs[id] = next;
  }
  saveShortcutPrefs(prefs);
  applyShortcutPrefs(prefs);
  return prefs;
}

export function resetShortcutPrefs(): ShortcutPrefs {
  saveShortcutPrefs({});
  // Re-apply empty prefs does not restore default keys — callers should
  // re-register defaults or set keys from DEFAULT_SHORTCUT_DEFS.
  for (const s of getRegisteredShortcuts()) {
    setShortcutEnabled(s.id, true);
  }
  return {};
}
