import { describe, expect, it } from "vitest";
import { applyLocalFilters, EMPTY_LOCAL_FILTERS, localFiltersActive } from "./BrowseFilterBar";
import { browseFiltersKey } from "@/lib/api/client";

const items = [
  { title: "Amateur couple at home", duration: 200, tags: ["homemade"] },
  { title: "Long amateur compilation", duration: 3600, channel: "Studio X" },
  { title: "Unknown length clip", duration: undefined },
  { title: "Ten minute clip", duration: 600 },
  { title: "Twenty minute clip", duration: 1200 },
  { title: "Private members clip", duration: 800, locked: true },
];

describe("applyLocalFilters", () => {
  it("passes everything through when empty", () => {
    expect(applyLocalFilters(items, EMPTY_LOCAL_FILTERS)).toHaveLength(6);
  });

  it("matches all words and honours -exclusions across title/channel/tags", () => {
    const hit = applyLocalFilters(items, {
      ...EMPTY_LOCAL_FILTERS,
      text: "amateur -compilation",
    });
    expect(hit.map((i) => i.title)).toEqual(["Amateur couple at home"]);
    expect(applyLocalFilters(items, { ...EMPTY_LOCAL_FILTERS, text: "studio" })).toHaveLength(1);
    expect(applyLocalFilters(items, { ...EMPTY_LOCAL_FILTERS, text: "homemade" })).toHaveLength(1);
  });

  it("filters by duration bucket but keeps items without a duration", () => {
    const long = applyLocalFilters(items, { ...EMPTY_LOCAL_FILTERS, duration: "long" });
    expect(long.map((i) => i.title)).toEqual([
      "Long amateur compilation",
      "Unknown length clip",
      "Twenty minute clip",
    ]);
  });

  it("filters an inclusive min/max minutes range and drops unknown duration", () => {
    const ranged = applyLocalFilters(items, {
      ...EMPTY_LOCAL_FILTERS,
      minMinutes: 10,
      maxMinutes: 20,
    });
    expect(ranged.map((i) => i.title)).toEqual([
      "Ten minute clip",
      "Twenty minute clip",
      "Private members clip",
    ]);
  });

  it("keeps loaded items when the minutes range is invalid", () => {
    const invalid = applyLocalFilters(items, {
      ...EMPTY_LOCAL_FILTERS,
      minMinutes: 20,
      maxMinutes: 10,
    });
    expect(invalid).toHaveLength(items.length);
  });

  it("hides locked listing items when playable only is on", () => {
    const playable = applyLocalFilters(items, { ...EMPTY_LOCAL_FILTERS, playableOnly: true });
    expect(playable.map((i) => i.title)).not.toContain("Private members clip");
    expect(playable).toHaveLength(5);
  });
});

describe("localFiltersActive", () => {
  it("is false for the empty filter set", () => {
    expect(localFiltersActive(EMPTY_LOCAL_FILTERS)).toBe(false);
  });

  it("is true when advanced filters are set", () => {
    expect(localFiltersActive({ ...EMPTY_LOCAL_FILTERS, minMinutes: 5 })).toBe(true);
    expect(localFiltersActive({ ...EMPTY_LOCAL_FILTERS, playableOnly: true })).toBe(true);
  });
});

describe("browseFiltersKey", () => {
  it("mirrors the Rust cache key", () => {
    expect(browseFiltersKey({})).toBe("");
    expect(browseFiltersKey({ sort: "mv", quality: "hd" })).toBe("|s=mv|p=|d=|q=hd");
    expect(browseFiltersKey({ include: "milf", exclude: "anal" })).toBe(
      "|s=|p=|d=|q=|i=milf|x=anal",
    );
    expect(browseFiltersKey({ tag: "anal" })).toBe("|s=|p=|d=|q=|t=anal");
    expect(browseFiltersKey({ country: "de" })).toBe("|s=|p=|d=|q=|c=de");
  });
});
