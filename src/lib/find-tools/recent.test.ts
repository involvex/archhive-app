import { describe, expect, it } from "vitest";
import { appendFindRecent, type FindRecentEntry } from "./recent";

describe("appendFindRecent", () => {
  it("prepends unique queries and caps the list", () => {
    const store = new Map<string, string>();
    const storage = {
      setItem: (key: string, value: string) => {
        store.set(key, value);
      },
    };
    let list: FindRecentEntry[] = [];
    list = appendFindRecent(list, { query: "one", at: "t1" }, storage);
    list = appendFindRecent(list, { query: "two", at: "t2" }, storage);
    list = appendFindRecent(list, { query: "one", at: "t3" }, storage);
    expect(list.map((row) => row.query)).toEqual(["one", "two"]);
    expect(store.get("findtools:recent")).toContain("one");
  });

  it("ignores empty queries", () => {
    const next = appendFindRecent([], { query: "  ", at: "t1" }, { setItem: () => undefined });
    expect(next).toEqual([]);
  });
});
