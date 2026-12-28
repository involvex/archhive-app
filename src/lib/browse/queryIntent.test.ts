import { describe, expect, it } from "vitest";
import { browseSlugForQuery, classifyQuery, javCodeFromQuery } from "./queryIntent";
import { expandQueryTerms, synonymBrowseSlug } from "./synonyms";
import { routeAllSitesSources } from "./sourceRoute";
import { bestAllSitesMatches, rankAllSitesGroups, scoreMediaItem } from "./rank";
import type { AllSitesGroup } from "./allSites";
import type { BrowseKind, MediaItem, SiteInfo } from "@/lib/types";

function site(id: string, kinds: BrowseKind[] = ["search"]): SiteInfo {
  return {
    id,
    display_name: id,
    base_url: `https://${id}.example`,
    supported_kinds: kinds,
    requires_cookies: false,
  };
}

function item(
  partial: Partial<MediaItem> & Pick<MediaItem, "id" | "title" | "site_id">,
): MediaItem {
  return {
    url: `https://${partial.site_id}.example/${partial.id}`,
    performers: [],
    tags: [],
    ...partial,
  };
}

describe("query intent", () => {
  it("detects JAV codes and canonicalizes the browse slug", () => {
    expect(javCodeFromQuery("sone001")).toBe("SONE-001");
    expect(javCodeFromQuery("SONE-001")).toBe("SONE-001");
    expect(javCodeFromQuery("Yui Hatano")).toBeNull();
    expect(classifyQuery("SONE-001", "search")).toBe("jav");
    expect(browseSlugForQuery("sone001", "search")).toBe("SONE-001");
  });

  it("classifies live, reddit, tag, and default tube queries", () => {
    expect(classifyQuery("live blonde", "search")).toBe("live");
    expect(classifyQuery("r/gonewild", "search")).toBe("reddit");
    expect(classifyQuery("blonde", "tag")).toBe("tag");
    expect(classifyQuery("big tits", "search")).toBe("tube");
  });
});

describe("synonyms", () => {
  it("expands aliases for scoring and empty-result retry", () => {
    expect(expandQueryTerms("bj")).toEqual(expect.arrayContaining(["bj", "blowjob"]));
    expect(synonymBrowseSlug("bj")).toBe("blowjob");
    expect(synonymBrowseSlug("SONE-001")).toBeNull();
  });
});

describe("source routing", () => {
  const sites = [
    site("youtube"),
    site("reddit"),
    site("pornhub"),
    site("chaturbate"),
    site("xvideos"),
    site("tiktok", ["channel", "search"]),
  ];

  it("keeps tube sites for JAV codes and skips live/social", () => {
    const routed = routeAllSitesSources(sites, "SONE-001", "search");
    expect(routed.intent).toBe("jav");
    expect(routed.sites.map((row) => row.id)).toEqual(["pornhub", "xvideos"]);
    expect(routed.skipped.map((row) => row.id).sort()).toEqual(["chaturbate", "reddit", "youtube"]);
  });

  it("puts cam sites first for live queries and tubes first otherwise", () => {
    expect(routeAllSitesSources(sites, "live room", "search").sites.map((row) => row.id)).toEqual([
      "chaturbate",
      "pornhub",
      "xvideos",
      "youtube",
      "reddit",
    ]);
    expect(routeAllSitesSources(sites, "blonde", "search").sites.map((row) => row.id)).toEqual([
      "pornhub",
      "xvideos",
      "youtube",
      "reddit",
    ]);
  });
});

describe("title scoring", () => {
  it("ranks exact title and performer matches above weak hits", () => {
    const exact = item({
      id: "1",
      site_id: "pornhub",
      title: "SONE-001 morning",
      performers: ["Yui Hatano"],
    });
    const weak = item({ id: "2", site_id: "xvideos", title: "unrelated clip" });
    expect(scoreMediaItem(exact, "SONE-001")).toBeGreaterThan(scoreMediaItem(weak, "SONE-001"));
    expect(
      scoreMediaItem(
        item({ id: "3", site_id: "pornhub", title: "scene", performers: ["Yui Hatano"] }),
        "yui hatano",
      ),
    ).toBeGreaterThan(scoreMediaItem(weak, "yui hatano"));
  });

  it("orders site groups by best match and builds mixed best hits", () => {
    const groups: AllSitesGroup[] = [
      {
        siteId: "xvideos",
        displayName: "XVIDEOS",
        status: "ok",
        items: [item({ id: "x1", site_id: "xvideos", title: "other" })],
      },
      {
        siteId: "pornhub",
        displayName: "PornHub",
        status: "ok",
        items: [
          item({ id: "p1", site_id: "pornhub", title: "blonde amateur" }),
          item({ id: "p2", site_id: "pornhub", title: "random" }),
        ],
      },
    ];
    expect(rankAllSitesGroups(groups, "blonde").map((group) => group.siteId)).toEqual([
      "pornhub",
      "xvideos",
    ]);
    expect(bestAllSitesMatches(groups, "blonde")[0]?.title).toBe("blonde amateur");
  });
});
