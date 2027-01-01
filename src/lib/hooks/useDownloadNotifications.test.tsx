import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { renderHook, waitFor } from "@testing-library/react";
import type { AppSettings } from "@/lib/types";

type DownloadJobLike = {
  id: string;
  title: string;
  url: string;
  status: string;
};

const subscribeDownloadProgress = vi.fn();
const listDownloads = vi.fn();
const getAppRuntime = vi.fn();
const shouldUseRemoteApi = vi.fn();
const shouldNotify = vi.fn();
const getSettingsState = vi.fn();

vi.mock("@/lib/api/client", () => ({
  api: {
    subscribeDownloadProgress: (...args: unknown[]) => subscribeDownloadProgress(...args),
    listDownloads: (...args: unknown[]) => listDownloads(...args),
  },
}));

vi.mock("@/lib/runtime", () => ({
  getAppRuntime: () => getAppRuntime(),
  shouldUseRemoteApi: () => shouldUseRemoteApi(),
}));

vi.mock("@/lib/shouldNotify", () => ({
  shouldNotify: (...args: unknown[]) => shouldNotify(...args),
}));

vi.mock("@/lib/stores/settings", () => ({
  useSettingsStore: {
    getState: () => getSettingsState(),
  },
}));

function job(id: string, status: string, title = `Title ${id}`): DownloadJobLike {
  return {
    id,
    title,
    url: `https://example.test/${id}`,
    status,
  };
}

const toastSettings = {
  notify_download_complete: true,
  notify_download_failed: true,
} as AppSettings;

describe("useDownloadNotifications", () => {
  let progressHandler: ((job: DownloadJobLike) => void) | undefined;
  const createElementStub = document.createElement;

  beforeAll(() => {
    // vitest.setup stubs createElement as a download-anchor; renderHook needs a real node.
    document.createElement = Document.prototype.createElement.bind(document);
  });

  afterAll(() => {
    document.createElement = createElementStub;
  });

  beforeEach(() => {
    vi.resetModules();
    progressHandler = undefined;
    subscribeDownloadProgress.mockReset();
    listDownloads.mockReset();
    getAppRuntime.mockReset();
    shouldUseRemoteApi.mockReset();
    shouldNotify.mockReset();
    getSettingsState.mockReset();

    getAppRuntime.mockReturnValue("mobile-tauri");
    shouldUseRemoteApi.mockReturnValue(false);
    shouldNotify.mockReturnValue(true);
    getSettingsState.mockReturnValue({ settings: toastSettings });
    subscribeDownloadProgress.mockImplementation(async (cb: (job: DownloadJobLike) => void) => {
      progressHandler = cb;
      return () => {
        progressHandler = undefined;
      };
    });
    listDownloads.mockResolvedValue([]);
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  async function loadHook() {
    const { useDownloadNotifications } = await import("./useDownloadNotifications");
    return useDownloadNotifications;
  }

  it("toasts completed and failed jobs once per status transition", async () => {
    const useDownloadNotifications = await loadHook();
    const toastFn = vi.fn();
    renderHook(() => useDownloadNotifications(toastFn));

    await waitFor(() => {
      expect(progressHandler).toBeTypeOf("function");
    });

    progressHandler?.(job("a", "pending"));
    expect(toastFn).not.toHaveBeenCalled();

    progressHandler?.(job("a", "completed"));
    expect(toastFn).toHaveBeenCalledTimes(1);
    expect(toastFn.mock.calls[0]?.[0]).toContain("download complete");

    // Same status again must not re-toast (module-scoped seenStatus).
    progressHandler?.(job("a", "completed"));
    expect(toastFn).toHaveBeenCalledTimes(1);

    progressHandler?.(job("b", "downloading"));
    progressHandler?.(job("b", "failed"));
    expect(toastFn).toHaveBeenCalledTimes(2);
    expect(toastFn.mock.calls[1]?.[0]).toContain("download failed");
  });

  it("does not toast when shouldNotify is false", async () => {
    shouldNotify.mockReturnValue(false);
    const useDownloadNotifications = await loadHook();
    const toastFn = vi.fn();
    renderHook(() => useDownloadNotifications(toastFn));

    await waitFor(() => {
      expect(progressHandler).toBeTypeOf("function");
    });

    progressHandler?.(job("c", "pending"));
    progressHandler?.(job("c", "completed"));
    progressHandler?.(job("d", "failed"));
    expect(toastFn).not.toHaveBeenCalled();
    expect(shouldNotify).toHaveBeenCalled();
  });

  it("does not toast without a toastFn", async () => {
    const useDownloadNotifications = await loadHook();
    renderHook(() => useDownloadNotifications());

    await waitFor(() => {
      expect(progressHandler).toBeTypeOf("function");
    });

    progressHandler?.(job("e", "pending"));
    progressHandler?.(job("e", "completed"));
    expect(shouldNotify).not.toHaveBeenCalled();
  });

  it("tracks statuses on mobile remote without toasting", async () => {
    shouldUseRemoteApi.mockReturnValue(true);
    vi.useFakeTimers();
    listDownloads
      .mockResolvedValueOnce([job("f", "downloading")])
      .mockResolvedValueOnce([job("f", "completed")]);

    const useDownloadNotifications = await loadHook();
    const toastFn = vi.fn();
    const remote = renderHook(() => useDownloadNotifications(toastFn));

    await vi.waitFor(() => {
      expect(listDownloads).toHaveBeenCalledTimes(1);
    });

    await vi.advanceTimersByTimeAsync(5000);
    await vi.waitFor(() => {
      expect(listDownloads).toHaveBeenCalledTimes(2);
    });

    expect(subscribeDownloadProgress).not.toHaveBeenCalled();
    expect(toastFn).not.toHaveBeenCalled();

    // A later local subscribe of the same completed status must not toast:
    // the remote poll already recorded it in the module-scoped seen map.
    remote.unmount();
    vi.useRealTimers();
    shouldUseRemoteApi.mockReturnValue(false);
    renderHook(() => useDownloadNotifications(toastFn));
    await waitFor(() => {
      expect(progressHandler).toBeTypeOf("function");
    });
    progressHandler?.(job("f", "completed"));
    expect(toastFn).not.toHaveBeenCalled();
  });
});
