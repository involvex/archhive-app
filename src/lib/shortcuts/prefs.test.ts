import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { __resetShortcutsForTests, getRegisteredShortcuts, registerShortcut } from "./registry";
import {
  applyShortcutPrefs,
  loadShortcutPrefs,
  saveShortcutPrefs,
  updateShortcutPref,
} from "./prefs";

beforeEach(() => {
  localStorage.clear();
  __resetShortcutsForTests();
  registerShortcut({
    id: "nav-home",
    label: "Home",
    keys: "Ctrl+1",
    category: "navigation",
    action: () => undefined,
  });
});

afterEach(() => {
  localStorage.clear();
  __resetShortcutsForTests();
});

describe("shortcut prefs", () => {
  it("round-trips disable via localStorage", () => {
    saveShortcutPrefs({ "nav-home": { enabled: false } });
    applyShortcutPrefs();
    expect(getRegisteredShortcuts()[0]?.enabled).toBe(false);
    expect(loadShortcutPrefs()["nav-home"]?.enabled).toBe(false);
  });

  it("persists key rebind and clears when matching default", () => {
    updateShortcutPref("nav-home", { keys: "Ctrl+8" }, { keys: "Ctrl+1" });
    expect(loadShortcutPrefs()["nav-home"]?.keys).toBe("Ctrl+8");
    updateShortcutPref("nav-home", { keys: "Ctrl+1" }, { keys: "Ctrl+1" });
    expect(loadShortcutPrefs()["nav-home"]?.keys).toBeUndefined();
  });
});
