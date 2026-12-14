import { create } from "zustand";

/** Session-only incognito flag (R45). Not persisted across restarts. */
interface IncognitoState {
  enabled: boolean;
  setEnabled: (enabled: boolean) => void;
}

export const useIncognitoStore = create<IncognitoState>((set) => ({
  enabled: false,
  setEnabled: (enabled) => set({ enabled }),
}));
