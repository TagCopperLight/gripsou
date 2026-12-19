import { describe, it, expect, vi } from "vitest";
import { render, screen, fireEvent, cleanup } from "@testing-library/react";

import { TransactionRow } from "../../../../src/features/budget/transactions/TransactionRow";
import type { Transaction } from "../../../../src/api/wire";

function tx(over: Partial<Transaction>): Transaction {
  return {
    id: "t1", t: Date.UTC(2026, 8, 12, 12), type: "withdrawal", description: "ALDI SARL 1234",
    amount: "-12.40", amountReporting: "-12.40", currency: "EUR", accountId: "a", accountName: "Current",
    accountColor: "#5b9bf0", source: "cash", ticker: null, logo: null, quantity: null, unitPrice: null,
    fee: null, categoryId: null, categoryName: null, categoryDefaultKey: null,
    categoryColor: null, categoryIcon: null, categoryKind: null, categorySource: null,
    categoryConfidence: null, needsReview: false, checked: false, isTransfer: false,
    isOrphanTransfer: false,
    tags: [], ...over,
  };
}

function renderRow(over: Partial<Transaction> = {}, props: Record<string, unknown> = {}) {
  const handlers = {
    onToggleSelect: vi.fn(),
    onOpenCategory: vi.fn(),
    onOpenTags: vi.fn(),
    onToggleChecked: vi.fn(),
  };
  render(
    <table>
      <tbody>
        <TransactionRow
          tx={tx(over)}
          showChecked={false}
          phone={false}
          selected={false}
          {...handlers}
          {...props}
        />
      </tbody>
    </table>,
  );
  return handlers;
}

describe("TransactionRow", () => {
  it("shows the uncategorised chip and opens the chooser when it is clicked", () => {
    const h = renderRow();
    const chip = screen.getByTestId("category-chip");
    expect(chip).toHaveTextContent("Uncategorised");
    fireEvent.click(chip);
    expect(h.onOpenCategory).toHaveBeenCalled();
  });

  it("renders a lot row with its instrument line and no budget affordances", () => {
    renderRow({
      source: "lot", type: "buy", description: null, ticker: "CW8",
      quantity: "3", unitPrice: "512.30", amount: "-1536.90",
    });
    expect(screen.getByTestId("tx-lot-line")).toHaveTextContent(/Buy · 3 × 512,30/);
    expect(screen.queryByTestId("category-chip")).toBeNull();
    expect(screen.queryByTestId("tx-add-tag")).toBeNull();
  });

  it("exposes no selection checkbox and no checked checkbox on a lot row", () => {
    renderRow(
      {
        source: "lot", type: "buy", description: null, ticker: "CW8",
        quantity: "3", unitPrice: "512.30", amount: "-1536.90",
      },
      { showChecked: true },
    );
    expect(screen.queryByTestId("tx-select")).toBeNull();
    expect(screen.queryByTestId("tx-checked")).toBeNull();
    expect(screen.getByTestId("tx-avatar")).toBeVisible();
  });

  it("swaps the avatar for a checkbox once anything is selected", () => {
    const h = renderRow({}, { selected: true });
    const box = screen.getByTestId("tx-select");
    expect(box).toBeChecked();
    expect(box.parentElement?.className).toContain("group-data-[selecting]/ledger:opacity-100");
    expect(screen.getByTestId("tx-avatar").parentElement?.className).toContain("group-data-[selecting]/ledger:opacity-0");
    fireEvent.click(box);
    expect(h.onToggleSelect).toHaveBeenCalledWith("t1");
  });

  it("renders the ✓ column only when the preference is on", () => {
    renderRow();
    expect(screen.queryByTestId("tx-checked")).toBeNull();
    const h = renderRow({ checked: true }, { showChecked: true });
    const box = screen.getByTestId("tx-checked");
    expect(box).toBeChecked();
    fireEvent.click(box);
    expect(h.onToggleChecked).toHaveBeenCalled();
  });

  it("keeps the selection checkbox reachable by keyboard even before anything is selected", () => {
    // jsdom ignores Tailwind: this proves the checkbox is in the DOM, not `hidden`, and clickable without hover.
    const h = renderRow({}, { selected: false });
    const box = screen.getByRole("checkbox", { name: "Select this transaction: ALDI SARL 1234" });
    expect(box).toBe(screen.getByTestId("tx-select"));
    expect(box.className).not.toMatch(/(^|\s)hidden(\s|$)/);
    fireEvent.click(box);
    expect(h.onToggleSelect).toHaveBeenCalledWith("t1");
  });

  it("keeps the add-tag button reachable by keyboard, and still absent on a lot row", () => {
    // Same guard for the add-tag button.
    const h = renderRow({ tags: [{ id: "g1", name: "holiday", color: "#f0b952" }] });
    const addTag = screen.getByRole("button", { name: "Add tags: ALDI SARL 1234" });
    expect(addTag).toBe(screen.getByTestId("tx-add-tag"));
    expect(addTag.className).not.toMatch(/(^|\s)hidden(\s|$)/);
    fireEvent.click(addTag);
    expect(h.onOpenTags).toHaveBeenCalled();
    cleanup();

    renderRow({
      source: "lot", type: "buy", description: null, ticker: "CW8",
      quantity: "3", unitPrice: "512.30", amount: "-1536.90",
    });
    expect(screen.queryByTestId("tx-add-tag")).toBeNull();
    expect(screen.queryByRole("button", { name: /^Add tags/ })).toBeNull();
  });

  it("names each control after its own row, so a screen reader can tell them apart", () => {
    renderRow({}, { showChecked: true });
    expect(screen.getByRole("checkbox", { name: "Select this transaction: ALDI SARL 1234" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Set a category: ALDI SARL 1234" })).toHaveAttribute(
      "aria-haspopup",
      "dialog",
    );
    expect(screen.getByRole("button", { name: "Add tags: ALDI SARL 1234" })).toHaveAttribute(
      "aria-haspopup",
      "dialog",
    );
    expect(screen.getByRole("checkbox", { name: "Checked: ALDI SARL 1234" })).toBeInTheDocument();
  });

  it("warns that an orphaned transfer no longer nets out", () => {
    renderRow({
      isOrphanTransfer: true, categoryId: "c1", categoryName: "Internal transfer",
      categoryColor: "#9bb06b", categorySource: "pair",
    });
    expect(screen.getByTestId("tx-orphan-note")).toBeVisible();
    expect(screen.queryByTestId("tx-transfer-note")).not.toBeInTheDocument();
  });
});
