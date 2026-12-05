import { describe, expect, it } from "vitest";
import { fuzzyFilter, fuzzyScore } from "./fuzzy";

describe("fuzzyScore", () => {
  it("ranks exact and prefix higher than substring", () => {
    expect(fuzzyScore("jane", "Jane")).toBeGreaterThan(fuzzyScore("jane", "A Jane Doe"));
    expect(fuzzyScore("jane", "Jane Doe")).toBeGreaterThan(fuzzyScore("jane", "x jane"));
  });

  it("matches subsequence", () => {
    expect(fuzzyScore("jd", "Jane Doe")).toBeGreaterThan(0);
    expect(fuzzyScore("xyz", "Jane Doe")).toBe(0);
  });
});

describe("fuzzyFilter", () => {
  it("orders by score and respects limit", () => {
    const items = [{ name: "Alpha" }, { name: "Alpine Trail" }, { name: "Beta" }, { name: "Al" }];
    const out = fuzzyFilter(items, "al", (i) => i.name, 2);
    expect(out.map((i) => i.name)).toEqual(["Al", "Alpha"]);
  });
});
