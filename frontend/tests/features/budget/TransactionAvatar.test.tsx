import { describe, it, expect } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";

import { TransactionAvatar } from "../../../src/features/budget/TransactionAvatar";
import type { Transaction } from "../../../src/api/wire";

function tx(over: Partial<Transaction> = {}): Transaction {
  return {
    id: "t1", t: 0, type: "withdrawal", description: "ALDI", amount: "-12.00",
    amountReporting: "-12.00",
    currency: "EUR", accountId: "a", accountName: "Current", accountColor: "#4dd0b1",
    source: "cash", ticker: null, logo: null, quantity: null, unitPrice: null, fee: null,
    categoryId: null, categoryName: null, categoryDefaultKey: null, categoryColor: null,
    categoryIcon: null, categoryKind: null, categorySource: null, categoryConfidence: null,
    needsReview: false, checked: false, isTransfer: false, isOrphanTransfer: false,
    tags: [], ...over,
  };
}

describe("TransactionAvatar", () => {
  it("ignores an unsafe colour rather than putting it in a style attribute", () => {
    render(
      <TransactionAvatar
        tx={tx({ categoryId: "c1", categoryIcon: "wallet", categoryColor: "javascript:boom" })}
      />,
    );
    expect(screen.getByTestId("tx-avatar").style.color).toBe("rgb(174, 170, 167)");
  });

  it("draws a category without an icon as its coloured dot, not the uncategorised glyph", () => {
    render(<TransactionAvatar tx={tx({ categoryId: "c1", categoryIcon: null, categoryColor: "#9bb06b" })} />);
    expect(screen.getByTestId("tx-avatar").style.color).toBe("rgb(155, 176, 107)");
  });

  it("draws a lot as its instrument's logo", () => {
    render(
      <TransactionAvatar
        tx={tx({ source: "lot", ticker: "SPCX", logo: "https://cdn.brandfetch.io/isin/US84615Q1031" })}
      />,
    );
    expect(screen.getByTestId("tx-avatar").querySelector("img")?.src).toContain("US84615Q1031");
  });

  it("keeps the generic lot glyph when the instrument has no logo", () => {
    render(<TransactionAvatar tx={tx({ source: "lot", ticker: "SPCX", logo: null })} />);
    const el = screen.getByTestId("tx-avatar");
    expect(el.querySelector("img")).toBeNull();
    expect(el.querySelector("svg")).not.toBeNull();
  });

  it("falls back to the generic lot glyph when the logo fails to load", () => {
    render(<TransactionAvatar tx={tx({ source: "lot", ticker: "SPCX", logo: "https://cdn.example/missing" })} />);
    fireEvent.error(screen.getByTestId("tx-avatar").querySelector("img")!);
    const el = screen.getByTestId("tx-avatar");
    expect(el.querySelector("img")).toBeNull();
    expect(el.querySelector("svg")).not.toBeNull();
  });
});
