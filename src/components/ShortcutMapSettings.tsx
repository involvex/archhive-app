import { useCallback, useState } from "react";
import * as Switch from "@radix-ui/react-switch";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ShortcutBadge } from "@/components/ui/shortcut-badge";
import { DEFAULT_SHORTCUT_DEFS } from "@/lib/shortcuts/defaults";
import {
  applyShortcutPrefs,
  loadShortcutPrefs,
  resetShortcutPrefs,
  updateShortcutPref,
} from "@/lib/shortcuts/prefs";
import {
  getRegisteredShortcuts,
  setShortcutEnabled,
  setShortcutKeys,
} from "@/lib/shortcuts/registry";

const PROTECTED_IDS = new Set(["cmd-palette"]);

export function ShortcutMapSettings() {
  const [, setTick] = useState(0);
  const refresh = useCallback(() => setTick((n) => n + 1), []);

  const prefs = loadShortcutPrefs();
  const registered = getRegisteredShortcuts();
  const byId = new Map(registered.map((s) => [s.id, s]));

  function handleToggle(id: string, enabled: boolean) {
    if (PROTECTED_IDS.has(id) && !enabled) return;
    setShortcutEnabled(id, enabled);
    updateShortcutPref(id, { enabled });
    refresh();
  }

  function handleKeysBlur(id: string, value: string, defaultKeys: string) {
    const trimmed = value.trim() || defaultKeys;
    setShortcutKeys(id, trimmed);
    updateShortcutPref(id, { keys: trimmed }, { keys: defaultKeys });
    refresh();
  }

  function handleReset() {
    resetShortcutPrefs();
    for (const def of DEFAULT_SHORTCUT_DEFS) {
      setShortcutKeys(def.id, def.keys);
      setShortcutEnabled(def.id, true);
    }
    applyShortcutPrefs({});
    refresh();
  }

  return (
    <div className="space-y-3">
      <p className="text-xs text-[var(--color-muted-foreground)]">
        Enable, disable, or rebind in-app shortcuts. Changes save in this browser profile (no sync).
        Command Palette (Ctrl+K) cannot be disabled.
      </p>
      <div className="space-y-2">
        {DEFAULT_SHORTCUT_DEFS.map((def) => {
          const live = byId.get(def.id);
          const enabled = live ? live.enabled !== false : prefs[def.id]?.enabled !== false;
          const keys = live?.keys ?? prefs[def.id]?.keys ?? def.keys;
          const protectedId = PROTECTED_IDS.has(def.id);
          return (
            <div
              key={def.id}
              className="flex flex-wrap items-center gap-2 rounded-md border border-[var(--color-border)] p-2"
            >
              <div className="min-w-[8rem] flex-1">
                <p className="text-sm font-medium">{def.label}</p>
                <p className="text-[10px] text-[var(--color-muted-foreground)]">{def.category}</p>
              </div>
              <ShortcutBadge keys={keys} />
              <Input
                value={keys}
                onChange={(e) => {
                  setShortcutKeys(def.id, e.target.value);
                  refresh();
                }}
                onBlur={(e) => handleKeysBlur(def.id, e.target.value, def.keys)}
                className="h-8 w-28 font-mono text-xs"
                aria-label={`Keys for ${def.label}`}
                disabled={!enabled}
              />
              <Switch.Root
                checked={enabled}
                onCheckedChange={(checked) => handleToggle(def.id, checked)}
                disabled={protectedId}
                className="h-5 w-9 shrink-0 rounded-full bg-[var(--color-secondary)] data-[state=checked]:bg-[var(--color-primary)] disabled:opacity-50"
                aria-label={`Enable ${def.label}`}
              >
                <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition data-[state=checked]:translate-x-[18px]" />
              </Switch.Root>
            </div>
          );
        })}
      </div>
      <Button type="button" size="sm" variant="outline" onClick={handleReset}>
        Reset shortcuts
      </Button>
    </div>
  );
}
