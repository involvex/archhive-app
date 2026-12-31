// @vitest-environment jsdom
import "@testing-library/jest-dom";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { ReadonlyComments } from "./ReadonlyComments";
import { useIncognitoStore } from "@/lib/stores/incognito";
import { api } from "@/lib/api/client";

// vitest.setup stubs document.createElement for download helpers; restore
// real DOM creation so components mount correctly (SceneCard pattern).
const createElementStub = document.createElement;
beforeAll(() => {
  document.createElement = Document.prototype.createElement.bind(document);
});
afterAll(() => {
  document.createElement = createElementStub as typeof document.createElement;
});
afterEach(() => {
  useIncognitoStore.getState().setEnabled(false);
});

vi.mock("@/lib/api/client", () => ({
  api: {
    resolveMediaComments: vi.fn(),
  },
}));

const resolveMock = vi.mocked(api.resolveMediaComments);
const URL_UNDER_TEST = "https://www.pornhub.com/view_video.php?viewkey=123";

describe("ReadonlyComments (R49)", () => {
  it("renders nothing and fetches nothing when disabled", () => {
    resolveMock.mockResolvedValue({ supported: true, comments: [] });
    const { container } = render(<ReadonlyComments url={URL_UNDER_TEST} enabled={false} />);
    expect(container.firstChild).toBeNull();
    expect(resolveMock).not.toHaveBeenCalled();
  });

  it("renders nothing without a URL", () => {
    render(<ReadonlyComments url={null} enabled={true} />);
    expect(screen.queryByText(/Comments/)).toBeNull();
    expect(resolveMock).not.toHaveBeenCalled();
  });

  it("shows the loading state, then comments as plain text (XSS-safe)", async () => {
    resolveMock.mockResolvedValue({
      supported: true,
      comments: [
        {
          author: "Alice",
          text: "<script>alert(1)</script>nice & safe",
          posted_at: "2026-01-02T03:04:05Z",
          likes: 12,
        },
      ],
    });
    render(<ReadonlyComments url={URL_UNDER_TEST} enabled={true} />);

    expect(screen.getByText("Loading comments…")).toBeTruthy();

    expect(await screen.findByText("Alice")).toBeTruthy();
    // The payload arrives as data and must stay inert text: no script/img
    // element is created from it, and the literal text is visible.
    expect(document.querySelector("script")).toBeNull();
    expect(document.querySelector("img")).toBeNull();
    expect(screen.getByText(/nice & safe/)).toBeTruthy();
    expect(screen.getByText(/12/)).toBeTruthy();
    expect(resolveMock).toHaveBeenCalledWith(URL_UNDER_TEST);
  });

  it("shows an empty state for a supported site without comments", async () => {
    resolveMock.mockResolvedValue({ supported: true, comments: [] });
    render(<ReadonlyComments url={URL_UNDER_TEST} enabled={true} />);
    expect(await screen.findByText("No comments yet.")).toBeTruthy();
  });

  it("shows an opt-in note when the site is unsupported", async () => {
    resolveMock.mockResolvedValue({ supported: false, comments: [] });
    render(<ReadonlyComments url={URL_UNDER_TEST} enabled={true} />);
    expect(await screen.findByText(/aren’t enabled for this site/)).toBeTruthy();
  });

  it("shows an error and retries on demand", async () => {
    resolveMock
      .mockRejectedValueOnce(new Error("HTTP 403 for https://www.pornhub.com/…"))
      .mockResolvedValueOnce({ supported: true, comments: [] });

    render(<ReadonlyComments url={URL_UNDER_TEST} enabled={true} />);
    expect(await screen.findByText(/HTTP 403/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("No comments yet.")).toBeTruthy();
    expect(resolveMock).toHaveBeenCalledTimes(2);
  });

  it("still reads during incognito without writing storage", async () => {
    useIncognitoStore.getState().setEnabled(true);
    const storageBefore = { ...localStorage };
    resolveMock.mockResolvedValue({
      supported: true,
      comments: [{ author: "Bob", text: "hidden gem" }],
    });

    render(<ReadonlyComments url={URL_UNDER_TEST} enabled={true} />);
    expect(await screen.findByText("hidden gem")).toBeTruthy();
    await waitFor(() => expect(resolveMock).toHaveBeenCalledTimes(1));
    expect({ ...localStorage }).toEqual(storageBefore);
    expect(useIncognitoStore.getState().enabled).toBe(true);
  });
});
