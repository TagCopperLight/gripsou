import { describe, it, expect } from "vitest";
import { render, screen } from "@testing-library/react";
import { CompositionSurface } from "../../../../src/features/dashboard/holdings/CompositionSurface";
import type { Composition } from "../../../../src/api/wire";

const COMP: Composition = {
  countries: [
    { country: "US", weight: 0.62 },
    { country: "JP", weight: 0.14 },
  ],
  sectors: [{ sector: "information_technology", weight: 0.31 }],
};

describe("CompositionSurface", () => {
  it("sizes segments from weights", () => {
    const { container } = render(<CompositionSurface composition={COMP} />);
    const seg = container.querySelector('[data-testid="seg-United States"]') as HTMLElement;
    expect(seg.style.flexGrow).toBe("62");
  });

  it("adds an Other slice for the remainder up to 100%", () => {
    const { container } = render(<CompositionSurface composition={COMP} />);
    expect(screen.getAllByText("Other").length).toBe(2);
    const other = container.querySelector('[data-testid="seg-Other"]') as HTMLElement;
    expect(other.style.flexGrow).toBe("24");
  });

  it("puts the rounding leftover into Other so percents total 100", () => {
    const thirds: Composition = {
      countries: [
        { country: "FR", weight: 0.333 },
        { country: "DE", weight: 0.333 },
        { country: "IT", weight: 0.333 },
      ],
      sectors: [],
    };
    const { container } = render(<CompositionSurface composition={thirds} />);
    const other = container.querySelector('[data-testid="seg-Other"]') as HTMLElement;
    expect(other.style.flexGrow).toBe("1");
    expect(screen.getByText("Other")).toBeInTheDocument();
  });

  it("omits Other when weights already sum to ~100%", () => {
    const full: Composition = {
      countries: [{ country: "US", weight: 1 }],
      sectors: [{ sector: "information_technology", weight: 0.997 }],
    };
    render(<CompositionSurface composition={full} />);
    expect(screen.queryByText("Other")).not.toBeInTheDocument();
  });

  it("keeps a 0% slice in the legend but not in the bar", () => {
    const tiny: Composition = {
      countries: [
        { country: "US", weight: 0.9 },
        { country: "MC", weight: 0.004 },
      ],
      sectors: [],
    };
    const { container } = render(<CompositionSurface composition={tiny} />);
    expect(screen.getByText("Monaco")).toBeInTheDocument();
    expect(container.querySelector('[data-testid="seg-Monaco"]')).toBeNull();
  });
});
