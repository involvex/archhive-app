import { applyShortcutPrefs } from "./prefs";
import { registerShortcut, type ShortcutCategory } from "./registry";

let registered = false;

export interface ShortcutDef {
  id: string;
  label: string;
  keys: string;
  category: ShortcutCategory;
}

/** Catalog for Settings map + default registration. */
export const DEFAULT_SHORTCUT_DEFS: ShortcutDef[] = [
  { id: "nav-home", label: "Go to Home", keys: "Ctrl+1", category: "navigation" },
  { id: "nav-browse", label: "Go to Browse", keys: "Ctrl+2", category: "navigation" },
  { id: "nav-library", label: "Go to Library", keys: "Ctrl+3", category: "navigation" },
  { id: "nav-live", label: "Go to Live", keys: "Ctrl+4", category: "navigation" },
  { id: "nav-downloads", label: "Go to Downloads", keys: "Ctrl+5", category: "navigation" },
  { id: "nav-settings", label: "Go to Settings", keys: "Ctrl+6", category: "navigation" },
  { id: "nav-duplicates", label: "Go to Duplicates", keys: "Ctrl+7", category: "navigation" },
  { id: "cmd-palette", label: "Command Palette", keys: "Ctrl+K", category: "actions" },
  { id: "new-download", label: "Paste URL to Download", keys: "Ctrl+N", category: "actions" },
  { id: "shortcut-help", label: "Show Keyboard Shortcuts", keys: "?", category: "actions" },
];

export function registerDefaultShortcuts(navigate: (path: string) => void): void {
  if (registered) {
    // Prefs may have changed in Settings — re-apply onto existing entries.
    applyShortcutPrefs();
    return;
  }
  registered = true;

  const actions: Record<string, () => void> = {
    "nav-home": () => navigate("/"),
    "nav-browse": () => navigate("/browse"),
    "nav-library": () => navigate("/library"),
    "nav-live": () => navigate("/live"),
    "nav-downloads": () => navigate("/downloads"),
    "nav-settings": () => navigate("/settings"),
    "nav-duplicates": () => navigate("/duplicates"),
    "cmd-palette": () => {
      window.dispatchEvent(new CustomEvent("shortcut:cmd-palette"));
    },
    "new-download": () => navigate("/browse/by-url"),
    "shortcut-help": () => {
      window.dispatchEvent(new CustomEvent("shortcut:help"));
    },
  };

  for (const def of DEFAULT_SHORTCUT_DEFS) {
    const action = actions[def.id];
    if (!action) continue;
    registerShortcut({
      id: def.id,
      label: def.label,
      keys: def.keys,
      category: def.category,
      action,
    });
  }

  applyShortcutPrefs();
}

/** Test helper. */
export function __resetDefaultShortcutsForTests(): void {
  registered = false;
}
