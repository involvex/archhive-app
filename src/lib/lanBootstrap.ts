import { useSettingsStore } from "./stores/settings";
import { isTauri } from "./tauri";

/** When the SPA is opened from the desktop LAN server, wire API to same origin. */
export async function bootstrapLanBrowser(): Promise<void> {
  if (isTauri()) return;

  const origin = window.location.origin;
  const params = new URLSearchParams(window.location.search);
  const urlToken = params.get("token")?.trim();

  if (urlToken) {
    useSettingsStore.getState().setRemoteToken(urlToken);
    params.delete("token");
    const next = `${window.location.pathname}${params.toString() ? `?${params}` : ""}${window.location.hash}`;
    window.history.replaceState({}, "", next);
  }

  try {
    const res = await fetch(`${origin}/api/health`);
    if (!res.ok) return;
    const health = (await res.json()) as {
      auth_required?: boolean;
    };

    const { settings, updateSettings } = useSettingsStore.getState();
    // Same-origin API only. Never adopt health.lan_url — in Docker that is the
    // bridge IP (e.g. 172.23.0.2:8787), which the host browser cannot reach.
    // Also rewrite a previously persisted Docker/mDNS URL after a rebuild.
    if (settings.remote_host !== origin || settings.engine_mode !== "remote_lan") {
      updateSettings({ remote_host: origin, engine_mode: "remote_lan" });
    }

    if (health.auth_required === false) {
      updateSettings({ remote_token: undefined });
    }

    useSettingsStore.getState().setHydrated(true);
  } catch {
    // Not served from ArcHive LAN — user may be on Vite dev port 1420.
  }
}
