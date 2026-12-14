// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { bootstrapLanBrowser } from "./lanBootstrap";
import { useSettingsStore } from "./stores/settings";

vi.mock("./tauri", () => ({
  isTauri: () => false,
}));

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
  useSettingsStore.setState({
    settings: {
      ...useSettingsStore.getState().settings,
      remote_host: undefined,
      remote_token: undefined,
      engine_mode: "local",
    },
    hydrated: false,
  });
});

beforeEach(() => {
  Object.defineProperty(window, "location", {
    configurable: true,
    value: {
      origin: "http://localhost:8788",
      pathname: "/",
      search: "",
      hash: "",
    },
  });
});

describe("bootstrapLanBrowser", () => {
  it("wires remote_host to same origin, not health.lan_url", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => ({
        ok: true,
        json: async () => ({
          status: "ok",
          auth_required: false,
          lan_url: "http://172.23.0.2:8787",
        }),
      })),
    );

    await bootstrapLanBrowser();

    const { settings, hydrated } = useSettingsStore.getState();
    expect(settings.remote_host).toBe("http://localhost:8788");
    expect(settings.engine_mode).toBe("remote_lan");
    expect(hydrated).toBe(true);
  });

  it("rewrites a persisted Docker bridge remote_host", async () => {
    useSettingsStore.getState().updateSettings({
      remote_host: "http://172.23.0.2:8787",
      engine_mode: "remote_lan",
    });
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => ({
        ok: true,
        json: async () => ({ status: "ok", auth_required: true }),
      })),
    );

    await bootstrapLanBrowser();

    expect(useSettingsStore.getState().settings.remote_host).toBe("http://localhost:8788");
  });
});
