import { describe, expect, it } from "vitest";
import {
  formatBytesShort,
  summarizeDownloads,
  summarizeDuplicates,
  summarizeStorage,
} from "./performanceDashboard";
import type {
  DownloadJob,
  DuplicateGroup,
  LibraryStats,
  LibraryStorageStats,
  Scene,
} from "./types";

function scene(id: string, title: string): Scene {
  return { id, title, performers: [], tags: [] };
}

describe("formatBytesShort", () => {
  it("formats common sizes", () => {
    expect(formatBytesShort(512)).toBe("512 B");
    expect(formatBytesShort(2048)).toBe("2.0 KB");
    expect(formatBytesShort(3 * 1024 * 1024)).toBe("3.0 MB");
  });
});

describe("summarizeDuplicates", () => {
  it("counts groups, scenes, extras, and match kinds", () => {
    const groups: DuplicateGroup[] = [
      {
        match_type: "oshash",
        hash: "a",
        scenes: [scene("1", "one"), scene("2", "two")],
      },
      {
        match_type: "phash",
        hash: "b",
        scenes: [scene("3", "three"), scene("4", "four"), scene("5", "five")],
      },
    ];
    expect(summarizeDuplicates(groups)).toEqual({
      groups: 2,
      scenes: 5,
      extra_scenes: 3,
      oshash_groups: 1,
      phash_groups: 1,
    });
  });

  it("handles empty list", () => {
    expect(summarizeDuplicates([])).toEqual({
      groups: 0,
      scenes: 0,
      extra_scenes: 0,
      oshash_groups: 0,
      phash_groups: 0,
    });
  });
});

describe("summarizeDownloads", () => {
  it("counts by status", () => {
    const jobs: DownloadJob[] = [
      { id: "1", url: "u", adapter: "a", status: "active", progress: 0.5, created_at: "" },
      { id: "2", url: "u", adapter: "a", status: "pending", progress: 0, created_at: "" },
      { id: "3", url: "u", adapter: "a", status: "pending", progress: 0, created_at: "" },
      { id: "4", url: "u", adapter: "a", status: "failed", progress: 0, created_at: "" },
      { id: "5", url: "u", adapter: "a", status: "waiting_for_wifi", progress: 0, created_at: "" },
    ];
    const counts = summarizeDownloads(jobs);
    expect(counts.total).toBe(5);
    expect(counts.active).toBe(1);
    expect(counts.pending).toBe(2);
    expect(counts.failed).toBe(1);
    expect(counts.waiting_for_wifi).toBe(1);
    expect(counts.completed).toBe(0);
  });
});

describe("summarizeStorage", () => {
  it("combines library stats with storage scan", () => {
    const library: LibraryStats = {
      scene_count: 1,
      performer_count: 0,
      tag_count: 0,
      total_size_bytes: 10_000,
      free_space_bytes: 50_000,
    };
    const storage: LibraryStorageStats = {
      orphans: [
        { path: "a.jpg", size: 100 },
        { path: "b.jpg", size: 250 },
      ],
      thumb_cache: { file_count: 3, total_bytes: 900 },
    };
    expect(summarizeStorage(library, storage)).toEqual({
      library_bytes: 10_000,
      free_bytes: 50_000,
      thumb_bytes: 900,
      thumb_files: 3,
      orphan_bytes: 350,
      orphan_count: 2,
    });
  });

  it("tolerates missing inputs", () => {
    expect(summarizeStorage(null, null)).toEqual({
      library_bytes: null,
      free_bytes: null,
      thumb_bytes: 0,
      thumb_files: 0,
      orphan_bytes: 0,
      orphan_count: 0,
    });
  });
});
