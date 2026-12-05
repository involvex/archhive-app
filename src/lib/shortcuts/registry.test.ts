import { afterEach, describe, expect, it } from "vitest";
import {
  __resetShortcutsForTests,
  getAllShortcuts,
  getRegisteredShortcuts,
  matchShortcut,
  registerShortcut,
  setShortcutEnabled,
  setShortcutKeys,
} from "./registry";

afterEach(() => {
  __resetShortcutsForTests();
});

describe("shortcut registry", () => {
  it("excludes disabled shortcuts from matching", () => {
    registerShortcut({
      id: "nav-home",
      label: "Home",
      keys: "Ctrl+1",
      category: "navigation",
      action: () => undefined,
    });
    expect(getAllShortcuts()).toHaveLength(1);
    setShortcutEnabled("nav-home", false);
    expect(getAllShortcuts()).toHaveLength(0);
    expect(getRegisteredShortcuts()).toHaveLength(1);

    const event = new KeyboardEvent("keydown", { key: "1", ctrlKey: true });
    expect(matchShortcut(event)).toBeNull();
  });

  it("rebinds keys", () => {
    registerShortcut({
      id: "nav-home",
      label: "Home",
      keys: "Ctrl+1",
      category: "navigation",
      action: () => undefined,
    });
    expect(setShortcutKeys("nav-home", "Ctrl+9")).toBe(true);
    expect(getRegisteredShortcuts()[0]?.keys).toBe("Ctrl+9");
  });
});
