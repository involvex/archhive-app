import { describe, expect, it, vi } from "vitest";
import {
  ALL_SITES_CONCURRENCY,
  browseKindForAllSites,
  isStaleRequest,
  runAllSitesSearch,
  searchableSites,
  statusFromBrowseError,
  statusFromBrowseResult,
} from "./allSites";
import type { BrowseKind, MediaItem, SiteInfo } from "@/lib/types";

function site(
  id: string,
  kinds: BrowseKind[] = ["search"],
  extra: Partial<SiteInfo> = {},
): SiteInfo {
  return {
    id,
    display_name: id,
    base_url: `https://${id}.example`,
    supported_kinds: kinds,
    requires_cookies: false,
    ...extra,
  };
}

function item(siteId: string, n: number): MediaItem {
  return {
    id: `${siteId}-${n}`,
    title: `${siteId} ${n}`,
    url: `https://${siteId}.example/${n}`,
    site_id: siteId,
    performers: [],
    tags: [],
  };
}

function page(items: MediaItem[]) {
  return { items, has_more: false, page: 1 };
}

describe("searchableSites", () => {
  it("keeps search-capable sites and skips TikTok, Instagram, Twitter, custom", () => {
    const sites = [
      site("pornhub", ["search", "tag"]),
      site("tiktok", ["channel", "search", "video"]),
      site("instagram", ["channel", "video"]),
      site("twitter", ["channel", "video"]),
      site("custom", ["video"]),
      site("generic_ytdlp", ["search"]),
      site("youtube", ["search", "channel"]),
    ];
    expect(searchableSites(sites).map((s) => s.id)).toEqual(["pornhub", "youtube"]);
  });
});

describe("browseKindForAllSites", () => {
  it("uses tag when requested and supported, otherwise search", () => {
    expect(browseKindForAllSites(site("pornhub", ["search", "tag"]), "tag")).toBe("tag");
    expect(browseKindForAllSites(site("reddit", ["search", "channel"]), "tag")).toBe("search");
    expect(browseKindForAllSites(site("pornhub", ["search", "tag"]), "search")).toBe("search");
  });
});

describe("status helpers", () => {
  it("maps hits, empty pages, and auth vs other errors", () => {
    expect(statusFromBrowseResult([item("pornhub", 1)])).toBe("ok");
    expect(statusFromBrowseResult([])).toBe("empty");
    expect(statusFromBrowseError("site error: login required")).toBe("needs login");
    expect(statusFromBrowseError("Missing cookies for pornhub")).toBe("needs login");
    expect(statusFromBrowseError("network timeout")).toBe("failed");
  });
});

describe("runAllSitesSearch", () => {
  it("groups page-1 results by site", async () => {
    const browse = vi.fn(async (siteId: string) => {
      if (siteId === "pornhub") return page([item("pornhub", 1), item("pornhub", 2)]);
      return page([item("xvideos", 1)]);
    });
    const result = await runAllSitesSearch({
      sites: [site("pornhub"), site("xvideos")],
      slug: "demo",
      kind: "search",
      browse,
    });
    expect(result.stale).toBe(false);
    expect(result.groups.map((g) => [g.siteId, g.status, g.items.length])).toEqual([
      ["pornhub", "ok", 2],
      ["xvideos", "ok", 1],
    ]);
    expect(browse).toHaveBeenCalledTimes(2);
    expect(browse).toHaveBeenCalledWith("pornhub", "search", "demo", 1);
  });

  it("marks empty sites without hiding other sites' hits", async () => {
    const browse = vi.fn(async (siteId: string) => {
      if (siteId === "xvideos") return page([]);
      return page([item("pornhub", 1)]);
    });
    const result = await runAllSitesSearch({
      sites: [site("pornhub"), site("xvideos")],
      slug: "demo",
      kind: "search",
      browse,
    });
    expect(result.groups.find((g) => g.siteId === "pornhub")?.status).toBe("ok");
    expect(result.groups.find((g) => g.siteId === "xvideos")?.status).toBe("empty");
  });

  it("keeps other sites when one fails, and classifies login failures", async () => {
    const browse = vi.fn(async (siteId: string) => {
      if (siteId === "pornhub") throw new Error("site error: login required");
      if (siteId === "xvideos") throw new Error("network timeout");
      return page([item("youtube", 1)]);
    });
    const result = await runAllSitesSearch({
      sites: [site("pornhub"), site("xvideos"), site("youtube")],
      slug: "demo",
      kind: "search",
      browse,
    });
    expect(result.groups.find((g) => g.siteId === "pornhub")?.status).toBe("needs login");
    expect(result.groups.find((g) => g.siteId === "xvideos")?.status).toBe("failed");
    expect(result.groups.find((g) => g.siteId === "youtube")).toMatchObject({
      status: "ok",
      items: [item("youtube", 1)],
    });
  });

  it("uses tag kind when the site supports it", async () => {
    const browse = vi.fn(async () => page([item("pornhub", 1)]));
    await runAllSitesSearch({
      sites: [site("pornhub", ["search", "tag"]), site("reddit", ["search", "channel"])],
      slug: "blonde",
      kind: "tag",
      browse,
    });
    expect(browse).toHaveBeenCalledWith("pornhub", "tag", "blonde", 1);
    expect(browse).toHaveBeenCalledWith("reddit", "search", "blonde", 1);
  });

  it("caps in-flight searches at the trending concurrency", async () => {
    let inflight = 0;
    let maxInflight = 0;
    const browse = vi.fn(async (siteId: string) => {
      inflight += 1;
      maxInflight = Math.max(maxInflight, inflight);
      await new Promise((resolve) => setTimeout(resolve, 20));
      inflight -= 1;
      return page([item(siteId, 1)]);
    });
    const sites = ["a", "b", "c", "d", "e"].map((id) => site(id));
    await runAllSitesSearch({
      sites,
      slug: "demo",
      kind: "search",
      browse,
    });
    expect(maxInflight).toBeLessThanOrEqual(ALL_SITES_CONCURRENCY);
    expect(browse).toHaveBeenCalledTimes(5);
  });

  it("marks the run stale so a newer search can drop late responses", async () => {
    let current = true;
    const browse = vi.fn(async (siteId: string) => {
      current = false;
      return page([item(siteId, 1)]);
    });
    const onGroup = vi.fn();
    const result = await runAllSitesSearch({
      sites: [site("pornhub"), site("xvideos")],
      slug: "demo",
      kind: "search",
      browse,
      concurrency: 1,
      isCurrent: () => current,
      onGroup,
    });
    expect(result.stale).toBe(true);
    expect(onGroup).not.toHaveBeenCalled();
    expect(isStaleRequest(1, 2)).toBe(true);
    expect(isStaleRequest(2, 2)).toBe(false);
  });

  it("routes JAV codes to tube sites and canonicalizes the slug", async () => {
    const browse = vi.fn(async (siteId: string) => page([item(siteId, 1)]));
    const result = await runAllSitesSearch({
      sites: [site("pornhub"), site("chaturbate"), site("youtube"), site("xvideos")],
      slug: "sone001",
      kind: "search",
      browse,
    });
    expect(result.groups.map((group) => group.siteId)).toEqual(["pornhub", "xvideos"]);
    expect(browse).toHaveBeenCalledWith("pornhub", "search", "SONE-001", 1);
    expect(browse).not.toHaveBeenCalledWith("chaturbate", "search", "SONE-001", 1);
  });

  it("retries an empty keyword search with a local synonym", async () => {
    const browse = vi.fn(async (_siteId: string, _kind: string, slug: string) => {
      if (slug === "blowjob") return page([item("pornhub", 1)]);
      return page([]);
    });
    const result = await runAllSitesSearch({
      sites: [site("pornhub")],
      slug: "bj",
      kind: "search",
      browse,
    });
    expect(browse).toHaveBeenCalledWith("pornhub", "search", "bj", 1);
    expect(browse).toHaveBeenCalledWith("pornhub", "search", "blowjob", 1);
    expect(result.groups[0]?.items).toHaveLength(1);
  });
});
