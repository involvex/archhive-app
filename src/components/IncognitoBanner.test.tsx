// @vitest-environment jsdom
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { IncognitoBanner } from "./IncognitoBanner";
import { useIncognitoStore } from "@/lib/stores/incognito";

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

describe("IncognitoBanner (R45)", () => {
  it("is hidden when the session is off", () => {
    render(<IncognitoBanner />);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("shows status text and Exit turns the session off", () => {
    useIncognitoStore.getState().setEnabled(true);
    render(<IncognitoBanner />);

    expect(screen.getByRole("status").textContent).toMatch(/Incognito session/i);
    fireEvent.click(screen.getByRole("button", { name: /Exit/i }));
    expect(useIncognitoStore.getState().enabled).toBe(false);
  });
});
