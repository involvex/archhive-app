import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { PlaybackSpeedControl, PLAYBACK_SPEEDS } from "./PlaybackSpeedControl";

// vitest.setup stubs document.createElement for download helpers; restore real DOM
// creation so buttons mount correctly in this suite.
const createElementStub = document.createElement;

beforeAll(() => {
  document.createElement = Document.prototype.createElement.bind(document);
});

afterAll(() => {
  document.createElement = createElementStub as typeof document.createElement;
});

describe("PlaybackSpeedControl", () => {
  it("renders all five rates and marks the active one pressed", () => {
    render(<PlaybackSpeedControl value={1} onChange={() => {}} />);

    for (const rate of PLAYBACK_SPEEDS) {
      const label = rate === 1 ? "1×" : `${rate}×`;
      const button = screen.getByRole("button", { name: label });
      expect(button.getAttribute("aria-pressed")).toBe(rate === 1 ? "true" : "false");
    }
  });

  it("calls onChange with 1.5 when that speed is clicked", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<PlaybackSpeedControl value={1} onChange={onChange} />);

    await user.click(screen.getByRole("button", { name: "1.5×" }));
    expect(onChange).toHaveBeenCalledWith(1.5);
  });
});
