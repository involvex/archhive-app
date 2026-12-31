// @vitest-environment jsdom
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { SceneBulkEditBar } from "./SceneBulkEditBar";
import { api } from "@/lib/api/client";

// goober (used by react-hot-toast) injects <style> tags via document.createElement,
// which vitest.setup replaces with a download-anchor stub for other suites.
vi.mock("react-hot-toast", () => ({
  toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }),
}));

const createElementStub = document.createElement;
beforeAll(() => {
  document.createElement = Document.prototype.createElement.bind(document);
});
afterAll(() => {
  document.createElement = createElementStub as typeof document.createElement;
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("SceneBulkEditBar — suggest tags (R03)", () => {
  it("unions suggestions across the selection into one batch update", async () => {
    const suggest = vi
      .spyOn(api, "suggestSceneTags")
      .mockImplementation(async (id) =>
        id === "s1"
          ? { performers: ["Alice"], tags: ["Tag A"] }
          : { performers: ["Bob"], tags: ["tag a", "Tag B"] },
      );
    const batch = vi.spyOn(api, "batchUpdateScenes").mockResolvedValue({ updated: 2 });
    const onApplied = vi.fn();
    const onClear = vi.fn();

    render(<SceneBulkEditBar selectedIds={["s1", "s2"]} onClear={onClear} onApplied={onApplied} />);
    fireEvent.click(screen.getByRole("button", { name: /suggest tags/i }));

    await waitFor(() => expect(batch).toHaveBeenCalledTimes(1));
    expect(suggest).toHaveBeenCalledTimes(2);
    expect(batch.mock.calls[0][0]).toMatchObject({
      scene_ids: ["s1", "s2"],
      tags_add: ["Tag A", "Tag B"],
      performers_add: ["Alice", "Bob"],
    });
    expect(onApplied).toHaveBeenCalledTimes(1);
    expect(onClear).toHaveBeenCalledTimes(1);
  });

  it("does not call the batch API when no suggestions are found", async () => {
    vi.spyOn(api, "suggestSceneTags").mockResolvedValue({ performers: [], tags: [] });
    const batch = vi.spyOn(api, "batchUpdateScenes").mockResolvedValue({ updated: 0 });

    render(<SceneBulkEditBar selectedIds={["s1"]} onClear={vi.fn()} onApplied={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: /suggest tags/i }));

    await waitFor(() => expect(batch).not.toHaveBeenCalled());
  });
});

describe("SceneBulkEditBar — Optimize (R25)", () => {
  it("calls onOptimize when Optimize is clicked", () => {
    const onOptimize = vi.fn();
    render(
      <SceneBulkEditBar
        selectedIds={["s1", "s2"]}
        onClear={vi.fn()}
        onApplied={vi.fn()}
        onOptimize={onOptimize}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: /optimize/i }));
    expect(onOptimize).toHaveBeenCalledTimes(1);
  });
});

describe("SceneBulkEditBar — apply tags (R24)", () => {
  it("sends tags_add on Apply in add mode", async () => {
    const batch = vi.spyOn(api, "batchUpdateScenes").mockResolvedValue({ updated: 2 });
    const onApplied = vi.fn();
    const onClear = vi.fn();

    render(<SceneBulkEditBar selectedIds={["s1", "s2"]} onClear={onClear} onApplied={onApplied} />);
    fireEvent.change(screen.getByPlaceholderText(/add tags/i), {
      target: { value: "Solo, Outdoor" },
    });
    fireEvent.click(screen.getByRole("button", { name: /apply to selected/i }));

    await waitFor(() => expect(batch).toHaveBeenCalledTimes(1));
    expect(batch.mock.calls[0][0]).toMatchObject({
      scene_ids: ["s1", "s2"],
      tags_add: ["Solo", "Outdoor"],
    });
    expect(onApplied).toHaveBeenCalledTimes(1);
    expect(onClear).toHaveBeenCalledTimes(1);
  });

  it("sends tags_remove on Apply in remove mode", async () => {
    const batch = vi.spyOn(api, "batchUpdateScenes").mockResolvedValue({ updated: 1 });

    render(<SceneBulkEditBar selectedIds={["s1"]} onClear={vi.fn()} onApplied={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: /^remove$/i }));
    fireEvent.change(screen.getByPlaceholderText(/remove tags/i), {
      target: { value: "Solo" },
    });
    fireEvent.click(screen.getByRole("button", { name: /apply to selected/i }));

    await waitFor(() => expect(batch).toHaveBeenCalledTimes(1));
    expect(batch.mock.calls[0][0]).toMatchObject({
      scene_ids: ["s1"],
      tags_remove: ["Solo"],
    });
  });
});

describe("SceneBulkEditBar — trash (R39)", () => {
  it("offers Move selected to trash when onDelete is provided", () => {
    const onDelete = vi.fn();
    render(
      <SceneBulkEditBar
        selectedIds={["s1", "s2"]}
        onClear={vi.fn()}
        onApplied={vi.fn()}
        onDelete={onDelete}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: /move selected to trash/i }));
    expect(onDelete).toHaveBeenCalledTimes(1);
  });
});
