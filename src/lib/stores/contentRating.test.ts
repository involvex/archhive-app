import { beforeEach, describe, expect, it } from "vitest";
import { useAppLockStore } from "./appLock";
import { useContentRatingStore } from "./contentRating";
import { useSettingsStore } from "./settings";

describe("content rating session gate", () => {
  beforeEach(() => {
    useContentRatingStore.setState({ sessionMax: null });
    useAppLockStore.setState({ locked: false });
    useSettingsStore.setState((s) => ({
      settings: {
        ...s.settings,
        app_lock_enabled: true,
        default_max_content_rating: "nsfw",
      },
    }));
  });

  it("refuses Explicit while App Lock is engaged", () => {
    useAppLockStore.setState({ locked: true });
    expect(useContentRatingStore.getState().setSessionMax("explicit")).toBe(false);
    expect(useContentRatingStore.getState().effectiveMax()).toBe("nsfw");
  });

  it("allows Explicit after unlock", () => {
    useAppLockStore.setState({ locked: false });
    expect(useContentRatingStore.getState().setSessionMax("explicit")).toBe(true);
    expect(useContentRatingStore.getState().sessionMax).toBe("explicit");
  });
});
