import { describe, expect, it } from "vitest";
import {
  isFindClipName,
  isFindImageName,
  murmurFindUrl,
  murmurHomeUrl,
  saucematchUrl,
  whosHomeUrl,
  whosTextSearchUrl,
} from "./links";

describe("find-tools links", () => {
  it("encodes the Murmur Find URL and keeps the homepage for keyword search", () => {
    expect(murmurHomeUrl()).toBe("https://askmurmur.ai/");
    expect(murmurFindUrl("big tit japanese")).toBe(
      "https://askmurmur.ai/find/new?q=big%20tit%20japanese",
    );
    expect(murmurFindUrl("a&b=c")).toBe("https://askmurmur.ai/find/new?q=a%26b%3Dc");
  });

  it("returns SauceMatch and whos.tv homepages", () => {
    expect(saucematchUrl()).toBe("https://saucematch.com/");
    expect(whosHomeUrl()).toBe("https://whos.tv/en");
  });

  it("builds a whos.tv text search URL with the live search param", () => {
    expect(whosTextSearchUrl("SONE-001")).toBe("https://whos.tv/en/result?search=SONE-001");
    expect(whosTextSearchUrl("Yui Hatano")).toBe("https://whos.tv/en/result?search=Yui%20Hatano");
  });

  it("guards empty queries", () => {
    expect(murmurFindUrl("")).toBeNull();
    expect(murmurFindUrl("   ")).toBeNull();
    expect(whosTextSearchUrl("")).toBeNull();
    expect(whosTextSearchUrl("\n")).toBeNull();
  });

  it("classifies image and clip filenames", () => {
    expect(isFindImageName("shot.PNG")).toBe(true);
    expect(isFindImageName("clip.mp4")).toBe(false);
    expect(isFindImageName("blob", "image/webp")).toBe(true);
    expect(isFindClipName("clip.webm")).toBe(true);
    expect(isFindClipName("shot.jpg")).toBe(false);
  });
});
