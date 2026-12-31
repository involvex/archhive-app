import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  dataSaverLocalThumbPath,
  sceneMediaUrl,
  sceneStoryboardUrl,
  sceneThumbUrl,
  storyboardPathBeside,
  wantsDataSaverThumbs,
  withoutLowQuality,
} from "@/lib/mediaUrl";
import { useSettingsStore } from "@/lib/stores/settings";
import type { Scene } from "@/lib/types";

vi.mock("./runtime", () => ({
  getAppRuntime: () => "desktop-tauri",
  hasLocalBackend: () => true,
  shouldUseRemoteApi: () => false,
}));

vi.mock("@tauri-apps/api/core", () => ({
  convertFileSrc: (path: string) => `asset://localhost/${encodeURIComponent(path)}`,
}));

function scene(partial: Partial<Scene> = {}): Scene {
  return {
    id: "s1",
    title: "Clip",
    path: "C:\\lib\\clip.mp4",
    thumb: "C:\\lib\\clip.jpg",
    ...partial,
  } as Scene;
}

describe("data-saver thumbs (R09)", () => {
  beforeEach(() => {
    useSettingsStore.setState({
      settings: {
        ...useSettingsStore.getState().settings,
        data_saver: "off",
        lan_enabled: false,
        lan_port: 8787,
        lan_token: "tok",
      },
    });
  });

  it("wantsDataSaverThumbs is false when data_saver is off", () => {
    expect(wantsDataSaverThumbs()).toBe(false);
  });

  it("wantsDataSaverThumbs is true when data_saver is always", () => {
    useSettingsStore.setState({
      settings: {
        ...useSettingsStore.getState().settings,
        data_saver: "always",
      },
    });
    expect(wantsDataSaverThumbs()).toBe(true);
  });

  it("rewrites local thumb path to .lq.jpg when data-saver is always", () => {
    useSettingsStore.setState({
      settings: {
        ...useSettingsStore.getState().settings,
        data_saver: "always",
      },
    });
    expect(dataSaverLocalThumbPath("C:\\lib\\clip.jpg")).toBe("C:\\lib\\clip.lq.jpg");
    expect(dataSaverLocalThumbPath("C:\\lib\\clip.lq.jpg")).toBe("C:\\lib\\clip.lq.jpg");
  });

  it("sceneThumbUrl appends quality=low on LAN thumb URL when data-saver is always", () => {
    useSettingsStore.setState({
      settings: {
        ...useSettingsStore.getState().settings,
        data_saver: "always",
        lan_enabled: true,
        lan_port: 8787,
        lan_token: "tok",
      },
    });
    const url = sceneThumbUrl(scene());
    expect(url).toContain("/api/scenes/s1/thumb");
    expect(url).toContain("quality=low");
    expect(url).toContain("token=tok");
  });

  it("sceneMediaUrl appends quality=low on LAN media URL when data-saver is always", () => {
    useSettingsStore.setState({
      settings: {
        ...useSettingsStore.getState().settings,
        data_saver: "always",
        lan_enabled: true,
        lan_port: 8787,
        lan_token: "tok",
      },
    });
    const url = sceneMediaUrl(scene());
    expect(url).toContain("/api/scenes/s1/media");
    expect(url).toContain("quality=low");
  });

  it("withoutLowQuality drops quality=low so playback can use the original stream", () => {
    expect(
      withoutLowQuality("http://127.0.0.1:8787/api/scenes/s1/media?token=tok&quality=low"),
    ).toBe("http://127.0.0.1:8787/api/scenes/s1/media?token=tok");
  });

  it("sceneThumbUrl uses convertFileSrc of .lq.jpg when LAN is off and data-saver is always", () => {
    useSettingsStore.setState({
      settings: {
        ...useSettingsStore.getState().settings,
        data_saver: "always",
        lan_enabled: false,
      },
    });
    const url = sceneThumbUrl(scene());
    expect(url).toContain(encodeURIComponent("C:\\lib\\clip.lq.jpg"));
  });
});

describe("storyboard thumbs (R15)", () => {
  beforeEach(() => {
    useSettingsStore.setState({
      settings: {
        ...useSettingsStore.getState().settings,
        lan_enabled: false,
        lan_port: 8787,
        lan_token: "tok",
      },
    });
  });

  it("storyboardPathBeside maps video/thumb/lq paths to .storyboard.jpg", () => {
    expect(storyboardPathBeside("C:\\lib\\clip.mp4")).toBe("C:\\lib\\clip.storyboard.jpg");
    expect(storyboardPathBeside("C:\\lib\\clip.jpg")).toBe("C:\\lib\\clip.storyboard.jpg");
    expect(storyboardPathBeside("C:\\lib\\clip.lq.jpg")).toBe("C:\\lib\\clip.storyboard.jpg");
  });

  it("sceneStoryboardUrl uses LAN storyboard route when lan_enabled", () => {
    useSettingsStore.setState({
      settings: {
        ...useSettingsStore.getState().settings,
        lan_enabled: true,
        lan_port: 8787,
        lan_token: "tok",
      },
    });
    const url = sceneStoryboardUrl(scene());
    expect(url).toContain("/api/scenes/s1/storyboard");
    expect(url).toContain("token=tok");
  });

  it("sceneStoryboardUrl uses convertFileSrc of local storyboard when LAN is off", () => {
    const url = sceneStoryboardUrl(scene());
    expect(url).toContain(encodeURIComponent("C:\\lib\\clip.storyboard.jpg"));
  });
});
