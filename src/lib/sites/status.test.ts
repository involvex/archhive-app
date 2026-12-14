// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { classifySiteError, siteErrorClassLabel } from "./status";

describe("classifySiteError", () => {
  it("detects auth / cookie failures", () => {
    expect(classifySiteError("site error: login required")).toBe("auth");
    expect(classifySiteError("401 Unauthorized")).toBe("auth");
    expect(classifySiteError("Missing cookies for pornhub")).toBe("auth");
  });

  it("detects network failures", () => {
    expect(classifySiteError("Failed to fetch")).toBe("network");
    expect(classifySiteError("request timed out")).toBe("network");
    expect(classifySiteError("connection refused")).toBe("network");
  });

  it("falls back to other", () => {
    expect(classifySiteError("unexpected parse error")).toBe("other");
    expect(classifySiteError("")).toBe("other");
  });
});

describe("siteErrorClassLabel", () => {
  it("labels each class", () => {
    expect(siteErrorClassLabel("auth")).toBe("Auth");
    expect(siteErrorClassLabel("network")).toBe("Network");
    expect(siteErrorClassLabel("other")).toBe("Error");
  });
});
