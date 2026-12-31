// @vitest-environment jsdom
import "@testing-library/jest-dom";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { ReadonlyCommentsSettings } from "./ReadonlyCommentsSettings";

// vitest.setup stubs document.createElement for download helpers; restore
// real DOM creation so components mount correctly (SceneCard pattern).
const createElementStub = document.createElement;
beforeAll(() => {
  document.createElement = Document.prototype.createElement.bind(document);
});
afterAll(() => {
  document.createElement = createElementStub as typeof document.createElement;
});

describe("ReadonlyCommentsSettings (R49)", () => {
  it("toggling the master switch reports the new state with current sites", () => {
    const onChange = vi.fn();
    render(<ReadonlyCommentsSettings enabled={false} sites={["pornhub"]} onChange={onChange} />);
    fireEvent.click(screen.getByRole("switch", { name: /Show read-only comments/i }));
    expect(onChange).toHaveBeenCalledWith(true, ["pornhub"]);
  });

  it("parses the site textarea on blur (trim, lowercase, dedupe)", () => {
    const onChange = vi.fn();
    render(<ReadonlyCommentsSettings enabled={true} sites={[]} onChange={onChange} />);
    const box = screen.getByLabelText("Read-only comment sites");
    fireEvent.change(box, {
      target: { value: " Pornhub \n\nYOUTUBE\npornhub\n xvideos " },
    });
    fireEvent.blur(box);
    expect(onChange).toHaveBeenCalledWith(true, ["pornhub", "youtube", "xvideos"]);
  });
});
