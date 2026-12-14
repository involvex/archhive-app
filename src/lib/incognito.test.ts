// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { incognitoBlocks } from "./incognito";
import { useIncognitoStore } from "./stores/incognito";

afterEach(() => {
  useIncognitoStore.getState().setEnabled(false);
  localStorage.clear();
});

describe("incognitoBlocks (R45)", () => {
  it("allows every kind when the session is off", () => {
    expect(incognitoBlocks("watch-progress")).toBe(false);
    expect(incognitoBlocks("browse-recent")).toBe(false);
    expect(incognitoBlocks("recently-viewed")).toBe(false);
    expect(incognitoBlocks("queue")).toBe(false);
    expect(incognitoBlocks("favorite")).toBe(false);
  });

  it("blocks history writes but keeps queue and favorite", () => {
    useIncognitoStore.getState().setEnabled(true);
    expect(incognitoBlocks("watch-progress")).toBe(true);
    expect(incognitoBlocks("browse-recent")).toBe(true);
    expect(incognitoBlocks("recently-viewed")).toBe(true);
    expect(incognitoBlocks("queue")).toBe(false);
    expect(incognitoBlocks("favorite")).toBe(false);
  });

  it("does not persist the flag to localStorage", () => {
    useIncognitoStore.getState().setEnabled(true);
    expect(localStorage.getItem("archhive-incognito")).toBeNull();
    expect(Object.keys(localStorage).every((k) => !k.toLowerCase().includes("incognito"))).toBe(
      true,
    );
  });
});
