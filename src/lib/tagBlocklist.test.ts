import { describe, expect, it } from "vitest";
import {
  BLOCKED_TAGS_CAP,
  matchingBlockedTag,
  normalizeBlockedTags,
  tagBlockRevealKey,
} from "./tagBlocklist";

describe("normalizeBlockedTags", () => {
  it("trims, drops blanks, and case-insensitive dedupes", () => {
    expect(normalizeBlockedTags(["  Comp ", "comp", "", "  ", "Solo"])).toEqual(["Comp", "Solo"]);
  });

  it("caps at BLOCKED_TAGS_CAP", () => {
    const many = Array.from({ length: BLOCKED_TAGS_CAP + 20 }, (_, i) => `tag${i}`);
    expect(normalizeBlockedTags(many)).toHaveLength(BLOCKED_TAGS_CAP);
  });
});

describe("matchingBlockedTag", () => {
  it("returns null for empty lists", () => {
    expect(matchingBlockedTag([], ["a"])).toBeNull();
    expect(matchingBlockedTag(["a"], [])).toBeNull();
    expect(matchingBlockedTag(null, ["a"])).toBeNull();
  });

  it("matches exact tags case-insensitively after trim", () => {
    expect(matchingBlockedTag(["Compilation"], ["  compilation  "])).toBe("Compilation");
  });

  it("does not substring-match (ass vs class)", () => {
    expect(matchingBlockedTag(["class"], ["ass"])).toBeNull();
    expect(matchingBlockedTag(["ass"], ["ass"])).toBe("ass");
  });
});

describe("tagBlockRevealKey", () => {
  it("uses browse keys for media items and scene keys otherwise", () => {
    expect(tagBlockRevealKey({ id: "1", site_id: "pornhub" })).toBe("browse:pornhub:1");
    expect(tagBlockRevealKey({ id: "scene-9" })).toBe("scene:scene-9");
  });
});
