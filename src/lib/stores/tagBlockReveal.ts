import { create } from "zustand";

/** Session-only reveals for blocked-tag placeholders (R44). Not persisted. */
interface TagBlockRevealState {
  revealed: Record<string, true>;
  reveal: (key: string) => void;
  isRevealed: (key: string) => boolean;
  clear: () => void;
}

export const useTagBlockRevealStore = create<TagBlockRevealState>((set, get) => ({
  revealed: {},
  reveal: (key) =>
    set((s) => {
      if (s.revealed[key]) return s;
      return { revealed: { ...s.revealed, [key]: true } };
    }),
  isRevealed: (key) => Boolean(get().revealed[key]),
  clear: () => set({ revealed: {} }),
}));
