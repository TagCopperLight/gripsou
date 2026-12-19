import { describe, it, expect } from "vitest";
import { screen } from "@testing-library/react";

import { FiguresSurface } from "../../../../src/features/budget/overview/FiguresSurface";
import type { BudgetSummary } from "../../../../src/api/wire";
import { DEFAULT_PREFS, type UserPrefs } from "../../../../src/api/wire";
import { renderWithApp } from "../../../kit";

function summary(over: Partial<BudgetSummary["figures"]> = {}): BudgetSummary {
  return {
    txnCount: 412,
    fxMissing: false,
    figures: {
      income: { amount: "3200.00", prevMonth: "2980.00", avg12: "3050.00" },
      expenses: { amount: "1940.00", prevMonth: "2010.00", avg12: "1870.00" },
      net: { amount: "1260.00", prevMonth: "970.00", avg12: "1179.00" },
      ...over,
    },
    sankey: { sources: [], destinations: [] },
    breakdown: [],
  };
}

// The figures' privacy mask reads `useAuth()`.
function renderSurface(sum: BudgetSummary, prefs: UserPrefs = DEFAULT_PREFS) {
  return renderWithApp(<FiguresSurface summary={sum} />, { prefs });
}

describe("FiguresSurface", () => {
  it("renders income's comparison as a percentage", () => {
    renderSurface(summary());
    expect(screen.getByTestId("figure-income")).toHaveTextContent("%");
  });

  it("renders net's comparison as an absolute amount, never a percentage", () => {
    renderSurface(summary());
    expect(screen.getByTestId("figure-net")).not.toHaveTextContent("%");
  });

  it("hides both comparisons when the server sends no baseline", () => {
    // A date range or too little history: the server omits both keys.
    renderSurface(
      summary({
        income: { amount: "3200.00" },
        expenses: { amount: "1940.00" },
        net: { amount: "1260.00" },
      }),
    );
    expect(screen.queryByTestId("cmp-income-prevMonth")).toBeNull();
    expect(screen.queryByTestId("cmp-income-avg12")).toBeNull();
  });

  it("falls back to an absolute delta when a percentage baseline is zero", () => {
    renderSurface(summary({ income: { amount: "3200.00", prevMonth: "0.00", avg12: "3050.00" } }));
    expect(screen.getByTestId("cmp-income-prevMonth")).not.toHaveTextContent("%");
    expect(screen.getByTestId("cmp-income-avg12")).toHaveTextContent("%");
  });
});
