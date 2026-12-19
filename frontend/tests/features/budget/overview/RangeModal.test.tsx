import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { render, screen, fireEvent } from "@testing-library/react";

import { RangeModal } from "../../../../src/features/budget/overview/RangeModal";

function renderModal() {
  const onApply = vi.fn();
  const onClose = vi.fn();
  render(<RangeModal onApply={onApply} onClose={onClose} />);
  return { onApply, onClose };
}

describe("RangeModal", () => {
  beforeEach(() => {
    // Only `Date` is faked: the dialog's timers must keep running.
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 8, 21, 12));
  });
  afterEach(() => vi.useRealTimers());

  it("resolves 'Last 12 months' to the rolling window ending today", () => {
    const { onApply } = renderModal();
    fireEvent.click(screen.getByText("Last 12 months"));
    expect(onApply).toHaveBeenCalledWith({ from: "2025-09-21", to: "2026-09-21" });
  });

  it("stops 'This year' at today rather than 31 December", () => {
    const { onApply } = renderModal();
    fireEvent.click(screen.getByText("This year"));
    expect(onApply).toHaveBeenCalledWith({ from: "2026-01-01", to: "2026-09-21" });
  });

  it("resolves 'Last year' to the whole previous calendar year", () => {
    const { onApply } = renderModal();
    fireEvent.click(screen.getByText("Last year"));
    expect(onApply).toHaveBeenCalledWith({ from: "2025-01-01", to: "2025-12-31" });
  });

  it("applies typed dates only once both are set and in order", () => {
    const { onApply } = renderModal();
    const apply = screen.getByRole("button", { name: "Apply" });
    expect(apply).toBeDisabled();

    const [from, to] = screen.getAllByPlaceholderText("DD/MM/YYYY");
    fireEvent.change(from, { target: { value: "10/03/2026" } });
    fireEvent.change(to, { target: { value: "01/03/2026" } });
    expect(apply).toBeDisabled();

    fireEvent.change(to, { target: { value: "31/02/2026" } });
    expect(apply).toBeDisabled();
    expect(to).toHaveValue("31/02/2026");

    fireEvent.change(to, { target: { value: "02/04/2026" } });
    expect(apply).toBeEnabled();
    fireEvent.click(apply);
    expect(onApply).toHaveBeenCalledWith({ from: "2026-03-10", to: "2026-04-02" });
  });
});
