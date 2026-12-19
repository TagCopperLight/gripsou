import { describe, it, expect, vi } from "vitest";
import { render, screen, fireEvent } from "@testing-library/react";

import { PeriodLine } from "../../../../src/features/budget/overview/PeriodLine";
import { BudgetProvider } from "../../../../src/features/budget/BudgetProvider";
import { useBudget } from "../../../../src/features/budget/budgetContext";
import type { Period } from "../../../../src/lib/period";

function Probe() {
  const { period } = useBudget();
  return <span data-testid="period">{JSON.stringify(period)}</span>;
}

function Line(props: Partial<Parameters<typeof PeriodLine>[0]>) {
  const { period } = useBudget();
  const shown: Period = period ?? { mode: "month", month: "2026-08" };
  return (
    <PeriodLine
      period={shown}
      privacy={{ enabled: false, masked: false, toggle: () => {} }}
      canStepBack
      canStepForward
      onStep={() => {}}
      {...props}
    />
  );
}

function renderLine(props: Partial<Parameters<typeof PeriodLine>[0]> = {}) {
  render(
    <BudgetProvider>
      <Probe />
      <Line {...props} />
    </BudgetProvider>,
  );
}

describe("PeriodLine", () => {
  it("steps through the caller, one month either way", () => {
    const onStep = vi.fn();
    renderLine({ onStep });
    fireEvent.click(screen.getByTestId("period-prev"));
    fireEvent.click(screen.getByTestId("period-next"));
    expect(onStep.mock.calls).toEqual([[-1], [1]]);
  });

  it("replaces the stepper with the range and a clearing cross under a range", () => {
    renderLine();
    fireEvent.click(screen.getByTestId("period-range"));
    fireEvent.click(screen.getByText("Last 3 months"));
    expect(screen.queryByTestId("period-prev")).toBeNull();
    expect(screen.getByTestId("period-clear")).toBeVisible();
    expect(screen.getByTestId("period")).toHaveTextContent('"mode":"range"');
  });

  it("returns to the default period when the range is cleared", () => {
    renderLine();
    fireEvent.click(screen.getByTestId("period-range"));
    fireEvent.click(screen.getByText("Last 3 months"));
    fireEvent.click(screen.getByTestId("period-clear"));
    expect(screen.getByTestId("period")).toHaveTextContent("null");
    expect(screen.getByTestId("period-prev")).toBeVisible();
  });
});
