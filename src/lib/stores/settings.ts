import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { AppSettings, EngineMode } from "../types";

interface SettingsState {
  settings: AppSettings;
  /** True once backend settings have been loaded this session (#73 wizard gate). */
  hydrated: boolean;
  setHydrated: (v: boolean) => void;
  setEngineMode: (mode: EngineMode) => void;
  setRemoteHost: (host: string) => void;
  setRemoteToken: (token: string) => void;
  setLanEnabled: (enabled: boolean) => void;
  setLanPort: (port: number) => void;
  setLibraryPath: (path: string) => void;
  updateSettings: (partial: Partial<AppSettings>) => void;
}

const defaultSettings: AppSettings = {
  engine_mode: "local",
  library_path: "",
  naming_template: "{performer}/{title}.{ext}",
  naming_template_overrides: {},
  lan_enabled: false,
  lan_port: 8787,
  remote_host: undefined,
  download_quality: "1080",
  prefer_mp4: true,
  auto_advance_next: false,
  keep_screen_on: false,
  theme_schedule_from: "19:00",
  theme_schedule_to: "07:00",
  download_on_wifi_only: true,
  pause_on_battery_saver: true,
  data_saver: "on_metered",
  thumb_quality: "original",
  auto_tag_from_ytdlp: true,
  download_max_concurrent: 2,
  download_rate_limit: null,
  notify_download_complete: true,
  notify_download_failed: true,
  notify_saved_search_matches: true,
  notify_watch_import: true,
  notify_library_scan: true,
  quiet_hours_enabled: false,
  quiet_hours_from: "22:00",
  quiet_hours_to: "08:00",
  quiet_hours_pause_auto_queue: false,
  watch_folder_enabled: false,
  watch_folder_path: null,
  watch_folder_extensions: ["mp4", "mkv", "webm", "mov", "avi", "m4v"],
  auto_organize_enabled: false,
  auto_organize_mode: "move",
  auto_organize_template: null,
  show_readonly_comments: false,
  readonly_comment_sites: [],
};

export const useSettingsStore = create<SettingsState>()(
  persist(
    (set) => ({
      settings: defaultSettings,
      hydrated: false,
      setHydrated: (v) => set({ hydrated: v }),
      setEngineMode: (mode) => set((s) => ({ settings: { ...s.settings, engine_mode: mode } })),
      setRemoteHost: (host) => set((s) => ({ settings: { ...s.settings, remote_host: host } })),
      setRemoteToken: (token) => set((s) => ({ settings: { ...s.settings, remote_token: token } })),
      setLanEnabled: (enabled) =>
        set((s) => ({ settings: { ...s.settings, lan_enabled: enabled } })),
      setLanPort: (port) => set((s) => ({ settings: { ...s.settings, lan_port: port } })),
      setLibraryPath: (path) => set((s) => ({ settings: { ...s.settings, library_path: path } })),
      updateSettings: (partial) => set((s) => ({ settings: { ...s.settings, ...partial } })),
    }),
    {
      name: "archhive-settings",
      // Never persist the session-only hydration flag.
      partialize: (s) => ({ settings: s.settings }) as SettingsState,
      onRehydrateStorage: () => (state) => {
        if (!state) return;
        if (state.settings.engine_mode === "standalone") {
          state.updateSettings({ engine_mode: "local" });
        }
        if (state.settings.remote_token?.trim() === "") {
          state.updateSettings({ remote_token: undefined });
        }
        const host = state.settings.remote_host?.trim();
        if (host !== state.settings.remote_host) {
          state.updateSettings({ remote_host: host || undefined });
        }
      },
    },
  ),
);
